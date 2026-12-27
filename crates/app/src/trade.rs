//! Trade API wire models, error type and client
//! (port of the models and `TradeClient` actor in `Services/TradeClient.swift`).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::cache::{self, CacheStore};
use crate::logger::log;

pub use poe2holder_core::StatEntry;

/// Search / data host (`www.pathofexile.com`).
const BASE_URL: &str = "https://www.pathofexile.com/api/trade2";
/// Fetch / live / website host (`pathofexile2.com`).
const WEB_BASE_URL: &str = "https://pathofexile2.com";

const MIN_REQUEST_INTERVAL: Duration = Duration::from_millis(500);
const MAX_FETCH_IDS: usize = 10;

// MARK: - Trade API Models

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeSearchResult {
    pub id: String,
    pub total: i64,
    pub result: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TradeFetchResult {
    pub result: Vec<FetchedListing>,
}

impl<'de> Deserialize<'de> for TradeFetchResult {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let obj = value
            .as_object()
            .ok_or_else(|| de::Error::custom("TradeFetchResult must be an object"))?;
        let mut result = Vec::new();
        // Match Swift's `try? decodeIfPresent(...)?.compactMap ?? []`: a non-array result is
        // empty and non-object entries (null, scalars, arrays) are skipped, never fatal.
        if let Some(entries) = obj.get("result").and_then(Value::as_array) {
            for entry in entries {
                if !entry.is_object() {
                    continue;
                }
                if let Ok(listing) = serde_json::from_value::<FetchedListing>(entry.clone()) {
                    result.push(listing);
                }
            }
        }
        Ok(TradeFetchResult { result })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FetchedListing {
    pub id: String,
    pub item: FetchedItem,
    pub listing: ListingInfo,
}

impl<'de> Deserialize<'de> for FetchedListing {
    /// Tolerant decode: missing fields fall back to empty values instead of failing the whole batch.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let obj = value
            .as_object()
            .ok_or_else(|| de::Error::custom("FetchedListing must be an object"))?;
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let item = obj
            .get("item")
            .and_then(|v| serde_json::from_value::<FetchedItem>(v.clone()).ok())
            .unwrap_or_default();
        let listing = obj
            .get("listing")
            .and_then(|v| serde_json::from_value::<ListingInfo>(v.clone()).ok())
            .unwrap_or_default();
        Ok(FetchedListing { id, item, listing })
    }
}

impl FetchedListing {
    pub fn display_price(&self) -> String {
        let Some(price) = &self.listing.price else {
            return "No price".to_string();
        };
        let (Some(amount), Some(currency)) = (price.amount, price.currency.as_deref()) else {
            return "No price".to_string();
        };
        let fmt = if amount.fract() == 0.0 {
            format!("{amount:.0}")
        } else {
            format!("{amount:.1}")
        };
        format!("{fmt} {currency}")
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FetchedItem {
    pub name: Option<String>,
    pub type_line: Option<String>,
    pub base_type: Option<String>,
    pub item_level: Option<i64>,
    pub icon: Option<String>,
    pub identified: Option<bool>,
    pub corrupted: Option<bool>,
    pub frame_type: Option<i64>,
    pub properties: Option<Vec<ItemProperty>>,
    pub requirements: Option<Vec<ItemProperty>>,
    pub explicit_mods: Option<Vec<String>>,
    pub implicit_mods: Option<Vec<String>>,
    pub enchant_mods: Option<Vec<String>>,
    pub crafted_mods: Option<Vec<String>>,
    pub fractured_mods: Option<Vec<String>>,
    pub rune_mods: Option<Vec<String>>,
    pub desecrated_mods: Option<Vec<String>>,
    pub mutated_mods: Option<Vec<String>>,
    /// Tier numbers per API mod key, aligned with the stored mod descriptions.
    pub mod_tiers: Option<BTreeMap<String, Vec<Option<i32>>>>,
    /// Trade sort hashes (`stat.<domain>.<id>`) per API mod key, aligned with the stored mods.
    pub mod_hashes: Option<BTreeMap<String, Vec<Option<String>>>>,
    pub sockets: Option<Vec<ItemSocket>>,
    pub stack_size: Option<i64>,
    pub max_stack_size: Option<i64>,
}

/// Parses an object-form mod entry's first `mods[].tier` (`"P1"`, `"S2"`, or a number).
fn entry_tier(entry: &Value) -> Option<i32> {
    let mods = entry.as_object()?.get("mods")?.as_array()?;
    mods.iter().find_map(|modifier| {
        let tier = modifier.as_object()?.get("tier")?;
        match tier {
            Value::Number(n) => n.as_i64().map(|value| value as i32),
            Value::String(s) => s
                .trim()
                .trim_start_matches(|c: char| !c.is_ascii_digit())
                .parse::<i32>()
                .ok(),
            _ => None,
        }
    })
}

/// Sort hash for an object-form mod entry when it is a non-empty `stat.*` string.
fn entry_hash(entry: &Value) -> Option<String> {
    let hash = entry.as_object()?.get("hash")?.as_str()?;
    (!hash.is_empty() && hash.starts_with("stat.")).then(|| hash.to_string())
}

/// Live fetch mod entries are objects (`{"description": "...", "mods": [...]}`); older fixtures
/// use plain strings. Returns the non-empty descriptions and their aligned tiers/hashes (only
/// when at least one entry carries a tier/hash).
fn mods_and_tiers(
    obj: &Map<String, Value>,
    key: &str,
) -> (
    Option<Vec<String>>,
    Option<Vec<Option<i32>>>,
    Option<Vec<Option<String>>>,
) {
    let Some(entries) = obj.get(key).and_then(Value::as_array) else {
        return (None, None, None);
    };
    let mut mods = Vec::new();
    let mut tiers = Vec::new();
    let mut hashes = Vec::new();
    let mut any_tier = false;
    let mut any_hash = false;
    for entry in entries {
        let text = match entry {
            Value::String(s) => s.clone(),
            Value::Object(o) => o
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            _ => String::new(),
        };
        if text.is_empty() {
            continue;
        }
        let tier = entry_tier(entry);
        any_tier |= tier.is_some();
        let hash = entry_hash(entry);
        any_hash |= hash.is_some();
        mods.push(text);
        tiers.push(tier);
        hashes.push(hash);
    }
    (
        Some(mods),
        any_tier.then_some(tiers),
        any_hash.then_some(hashes),
    )
}

fn int_value(value: &Value) -> Option<i64> {
    if let Some(i) = value.as_i64() {
        return Some(i);
    }
    value
        .as_f64()
        .filter(|f| f.is_finite() && f.fract() == 0.0)
        .map(|f| f as i64)
}

impl<'de> Deserialize<'de> for FetchedItem {
    /// Tolerant decode: the API sends `ilvl`, and any unexpected field shape is dropped instead of throwing.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let obj = value
            .as_object()
            .ok_or_else(|| de::Error::custom("FetchedItem must be an object"))?;
        let text = |key: &str| {
            obj.get(key)
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        let int = |key: &str| obj.get(key).and_then(int_value);
        let props = |key: &str| {
            obj.get(key)
                .and_then(|v| serde_json::from_value::<Vec<ItemProperty>>(v.clone()).ok())
        };
        let mut mod_tiers: BTreeMap<String, Vec<Option<i32>>> = BTreeMap::new();
        let mut mod_hashes: BTreeMap<String, Vec<Option<String>>> = BTreeMap::new();
        let mut mods = |key: &str| {
            let (texts, tiers, hashes) = mods_and_tiers(obj, key);
            if let Some(tiers) = tiers {
                mod_tiers.insert(key.to_string(), tiers);
            }
            if let Some(hashes) = hashes {
                mod_hashes.insert(key.to_string(), hashes);
            }
            texts
        };
        let explicit_mods = mods("explicitMods");
        let implicit_mods = mods("implicitMods");
        let enchant_mods = mods("enchantMods");
        let crafted_mods = mods("craftedMods");
        let fractured_mods = mods("fracturedMods");
        let rune_mods = mods("runeMods");
        let desecrated_mods = mods("desecratedMods");
        let mutated_mods = mods("mutatedMods");
        Ok(FetchedItem {
            name: text("name"),
            type_line: text("typeLine"),
            base_type: text("baseType"),
            item_level: int("ilvl").or_else(|| int("itemLevel")),
            icon: text("icon"),
            identified: obj.get("identified").and_then(Value::as_bool),
            corrupted: obj.get("corrupted").and_then(Value::as_bool),
            frame_type: int("frameType"),
            properties: props("properties"),
            requirements: props("requirements"),
            explicit_mods,
            implicit_mods,
            enchant_mods,
            crafted_mods,
            fractured_mods,
            rune_mods,
            desecrated_mods,
            mutated_mods,
            mod_tiers: (!mod_tiers.is_empty()).then_some(mod_tiers),
            mod_hashes: (!mod_hashes.is_empty()).then_some(mod_hashes),
            sockets: obj.get("sockets").and_then(|v| {
                serde_json::from_value::<Vec<ItemSocket>>(v.clone()).ok()
            }),
            stack_size: int("stackSize"),
            max_stack_size: int("maxStackSize"),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemProperty {
    pub name: String,
    pub values: Vec<Vec<String>>,
    pub display_mode: Option<i64>,
    pub r#type: Option<i64>,
}

/// Swift `String(d)` for a decoded `Double` keeps a trailing `.0` for whole numbers.
pub(crate) fn swift_double_string(d: f64) -> String {
    let s = d.to_string();
    if s.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        format!("{s}.0")
    } else {
        s
    }
}

/// Property values mix strings and numbers (e.g. `[["40%", 1]]`); coerce every element to String.
fn any_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                swift_double_string(f)
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

impl<'de> Deserialize<'de> for ItemProperty {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let obj = value
            .as_object()
            .ok_or_else(|| de::Error::custom("ItemProperty must be an object"))?;
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut values = Vec::new();
        if let Some(rows) = obj.get("values").and_then(Value::as_array) {
            let mut valid = true;
            for row in rows {
                match row.as_array() {
                    Some(cells) => values.push(cells.iter().map(any_string).collect::<Vec<String>>()),
                    None => {
                        valid = false;
                        break;
                    }
                }
            }
            if !valid {
                values.clear();
            }
        }
        Ok(ItemProperty {
            name,
            values,
            display_mode: obj.get("displayMode").and_then(int_value),
            r#type: obj.get("type").and_then(int_value),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct ItemSocket {
    #[serde(default)]
    pub group: Option<i64>,
    #[serde(default, rename = "sColour")]
    pub s_colour: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ListingInfo {
    pub indexed: Option<String>,
    pub price: Option<ListingPrice>,
    pub whisper: Option<String>,
    pub account: Option<ListingAccount>,
}

impl<'de> Deserialize<'de> for ListingInfo {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let obj = value
            .as_object()
            .ok_or_else(|| de::Error::custom("ListingInfo must be an object"))?;
        let text = |key: &str| {
            obj.get(key)
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        Ok(ListingInfo {
            indexed: text("indexed"),
            price: obj
                .get("price")
                .and_then(|v| serde_json::from_value::<ListingPrice>(v.clone()).ok()),
            whisper: text("whisper"),
            account: obj
                .get("account")
                .and_then(|v| serde_json::from_value::<ListingAccount>(v.clone()).ok()),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ListingPrice {
    pub r#type: Option<String>,
    pub amount: Option<f64>,
    pub currency: Option<String>,
}

impl<'de> Deserialize<'de> for ListingPrice {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let obj = value
            .as_object()
            .ok_or_else(|| de::Error::custom("ListingPrice must be an object"))?;
        // Amount can arrive as Int, Double or numeric string depending on the listing.
        let amount = match obj.get("amount") {
            Some(Value::Number(n)) => n.as_f64(),
            Some(Value::String(s)) => s.parse::<f64>().ok(),
            _ => None,
        };
        Ok(ListingPrice {
            r#type: obj.get("type").and_then(Value::as_str).map(str::to_string),
            amount,
            currency: obj
                .get("currency")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ListingAccount {
    pub name: Option<String>,
    pub last_character_name: Option<String>,
}

impl<'de> Deserialize<'de> for ListingAccount {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let obj = value
            .as_object()
            .ok_or_else(|| de::Error::custom("ListingAccount must be an object"))?;
        Ok(ListingAccount {
            name: obj.get("name").and_then(Value::as_str).map(str::to_string),
            last_character_name: obj
                .get("lastCharacterName")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LeagueData {
    pub result: Vec<LeagueInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeagueInfo {
    pub id: String,
    pub realm: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StatData {
    pub result: Vec<StatGroup>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StatGroup {
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
    pub entries: Vec<StatEntry>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ItemTypeData {
    pub result: Vec<ItemTypeGroup>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemTypeGroup {
    pub id: String,
    pub label: String,
    pub entries: Vec<ItemTypeEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemTypeEntry {
    #[serde(default, rename = "type")]
    pub r#type: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

// MARK: - Trade Filter Definitions (/data/filters)

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TradeFilterData {
    pub result: Vec<TradeFilterGroupDef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeFilterGroupDef {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub hidden: Option<bool>,
    pub filters: Vec<TradeFilterDef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeFilterDef {
    pub id: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default, rename = "fullSpan")]
    pub full_span: Option<bool>,
    #[serde(default, rename = "minMax")]
    pub min_max: Option<bool>,
    #[serde(default)]
    pub input: Option<TradeFilterInputDef>,
    #[serde(default)]
    pub option: Option<TradeFilterOptionDef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeFilterInputDef {
    #[serde(default)]
    pub placeholder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeFilterOptionDef {
    pub options: Vec<TradeFilterOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TradeFilterOption {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
}

// MARK: - Errors

#[derive(Debug, Clone, PartialEq)]
pub enum TradeError {
    RateLimited(f64),
    HttpError(u16, String),
    NetworkError(String),
    NoResults,
    ParseError(String),
}

impl TradeError {
    /// Extracts `error.message` from a trade API error body (`{"error":{"code":2,"message":"..."}}`).
    pub fn api_error_message(body: &str) -> Option<String> {
        #[derive(Deserialize)]
        struct Envelope {
            #[serde(default)]
            error: Option<Payload>,
        }
        #[derive(Deserialize)]
        struct Payload {
            #[serde(default)]
            message: Option<String>,
        }
        let decoded: Envelope = serde_json::from_str(body).ok()?;
        let message = decoded.error?.message?;
        let trimmed = message.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }
}

impl fmt::Display for TradeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TradeError::RateLimited(retry) => {
                write!(f, "Rate limited. Retry in {}s", *retry as i64)
            }
            TradeError::HttpError(code, body) => {
                let message = match Self::api_error_message(body) {
                    Some(api_message) => api_message,
                    None => {
                        // Cap non-JSON bodies (e.g. a Cloudflare HTML page) so they don't flood the error banner.
                        let raw = body.trim();
                        let count = raw.chars().count();
                        if count > 300 {
                            format!("{}…", raw.chars().take(300).collect::<String>())
                        } else {
                            raw.to_string()
                        }
                    }
                };
                if message.is_empty() {
                    write!(f, "Trade API error {code}")
                } else {
                    write!(f, "Trade API error {code}: {message}")
                }
            }
            TradeError::NetworkError(msg) => f.write_str(msg),
            TradeError::NoResults => f.write_str("No matching listings found"),
            TradeError::ParseError(msg) => write!(f, "Failed to parse: {msg}"),
        }
    }
}

impl std::error::Error for TradeError {}

// MARK: - Trade Client

struct ClientState {
    last_request_time: Option<Instant>,
    rate_limit_ban_until: Option<Instant>,
}

/// Rate-limited, caching client for the PoE2 trade API.
///
/// Sync facade over the async Swift actor: each call blocks until the response
/// arrives. `shortcut: no in-flight request coalescing (Swift dedupes identical
/// concurrent requests); add a shared map + condvar if duplicate concurrent
/// requests ever matter.`
pub struct TradeClient {
    cache: Arc<CacheStore>,
    state: Mutex<ClientState>,
}

impl TradeClient {
    pub const USER_AGENT: &'static str = "Poe2Holder/1.0 (macOS; contact: local-dev)";
    pub const BROWSER_USER_AGENT: &'static str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

    pub fn new(cache: impl Into<Arc<CacheStore>>) -> Self {
        Self {
            cache: cache.into(),
            state: Mutex::new(ClientState {
                last_request_time: None,
                rate_limit_ban_until: None,
            }),
        }
    }

    /// RFC 3986 unreserved characters only; needed for base64 search ids.
    pub fn encode_query_value(value: &str) -> String {
        let mut out = String::with_capacity(value.len());
        for byte in value.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    out.push(byte as char)
                }
                _ => out.push_str(&format!("%{byte:02X}")),
            }
        }
        out
    }

    pub fn encode_path_component(value: &str) -> String {
        Self::encode_query_value(value)
    }

    pub fn fetch_url(ids: &[String], search_id: &str) -> String {
        let ids_str = ids
            .iter()
            .map(|id| Self::encode_path_component(id))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{WEB_BASE_URL}/api/trade/fetch/{ids_str}?query={}&realm=poe2",
            Self::encode_query_value(search_id)
        )
    }

    pub fn live_websocket_url(league: &str, search_id: &str) -> String {
        format!(
            "wss://pathofexile2.com/api/trade/live/poe2/{}/{}",
            Self::encode_path_component(league),
            Self::encode_path_component(search_id)
        )
    }

    /// Browser trade site; league-only URL when no search id is known.
    pub fn trade_search_url(league: &str, search_id: Option<&str>) -> String {
        let mut url = format!(
            "{WEB_BASE_URL}/trade/search/poe2/{}",
            Self::encode_path_component(league)
        );
        if let Some(search_id) = search_id {
            if !search_id.is_empty() {
                url.push('/');
                url.push_str(&Self::encode_path_component(search_id));
            }
        }
        url
    }

    /// Shim for `src-tauri` callers still matching on `Option`; use `trade_search_url`.
    pub fn trade_website_url(league: &str, search_id: Option<&str>) -> Option<String> {
        Some(Self::trade_search_url(league, search_id))
    }

    /// Convenience forwarder; the implementation lives on `TradeError`.
    pub fn api_error_message(body: &str) -> Option<String> {
        TradeError::api_error_message(body)
    }

    // MARK: - Public API

    /// Search for items matching a query (`TradeQuery` or `TradeTabQuery`).
    pub fn search<Q: Serialize + ?Sized>(
        &self,
        league: &str,
        query: &Q,
    ) -> Result<TradeSearchResult, TradeError> {
        self.perform_search(league, query)
    }

    fn perform_search<Q: Serialize + ?Sized>(
        &self,
        league: &str,
        query: &Q,
    ) -> Result<TradeSearchResult, TradeError> {
        let url = format!(
            "{BASE_URL}/search/poe2/{}",
            Self::encode_path_component(league)
        );
        let body = serde_json::to_vec(query).map_err(|e| TradeError::ParseError(e.to_string()))?;
        let data = self.request(reqwest::Method::POST, &url, Some(body), None)?;
        decode(&data)
    }

    /// Fetch full item listings by IDs. Live results arrive as short-lived tokens
    /// and need `session` (POESESSID) sent to pathofexile2.com.
    pub fn fetch(
        &self,
        ids: &[String],
        search_id: &str,
        session: Option<&str>,
    ) -> Result<Vec<FetchedListing>, TradeError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        assert!(ids.len() <= MAX_FETCH_IDS, "Max 10 items per fetch");

        let url = Self::fetch_url(ids, search_id);
        log(&format!("Trade fetch: {url}"));

        let data = self.request(reqwest::Method::GET, &url, None, session)?;
        let result: TradeFetchResult = decode(&data)?;
        Ok(result.result)
    }

    /// Get available leagues.
    pub fn get_leagues(&self) -> Result<Vec<LeagueInfo>, TradeError> {
        let cache_key = "trade:leagues";
        if let Some(cached) = self.cache.get::<Vec<LeagueInfo>>(cache_key) {
            return Ok(cached);
        }
        let url = format!("{BASE_URL}/data/leagues");
        let data = self.request(reqwest::Method::GET, &url, None, None)?;
        let result: LeagueData = decode(&data)?;
        let poe2_leagues: Vec<LeagueInfo> = result
            .result
            .into_iter()
            .filter(|league| league.realm == "poe2")
            .collect();
        self.cache.set(cache_key, &poe2_leagues, cache::ttl::TRADE_DATA);
        Ok(poe2_leagues)
    }

    /// Get all searchable stats/mods with their IDs.
    pub fn get_stats(&self) -> Result<Vec<StatEntry>, TradeError> {
        let cache_key = "trade:stats";
        if let Some(cached) = self.cache.get::<Vec<StatEntry>>(cache_key) {
            return Ok(cached);
        }
        let url = format!("{BASE_URL}/data/stats");
        let data = self.request(reqwest::Method::GET, &url, None, None)?;
        let result: StatData = decode(&data)?;
        let all: Vec<StatEntry> = result
            .result
            .into_iter()
            .flat_map(|group| group.entries)
            .collect();
        self.cache.set(cache_key, &all, cache::ttl::TRADE_DATA);
        Ok(all)
    }

    /// Get item types and categories.
    pub fn get_item_types(&self) -> Result<Vec<ItemTypeGroup>, TradeError> {
        // v2: entries now include `name` (unique name) for ItemNameResolver; old cached payloads lack it.
        let cache_key = "trade:items:v2";
        if let Some(cached) = self.cache.get::<Vec<ItemTypeGroup>>(cache_key) {
            return Ok(cached);
        }
        let url = format!("{BASE_URL}/data/items");
        let data = self.request(reqwest::Method::GET, &url, None, None)?;
        let result: ItemTypeData = decode(&data)?;
        self.cache
            .set(cache_key, &result.result, cache::ttl::TRADE_DATA);
        Ok(result.result)
    }

    /// Get the official trade filter definitions, grouped like the trade site's filter panel.
    pub fn get_filter_groups(&self) -> Result<Vec<TradeFilterGroupDef>, TradeError> {
        let cache_key = "trade:filters";
        if let Some(cached) = self.cache.get::<Vec<TradeFilterGroupDef>>(cache_key) {
            return Ok(cached);
        }
        let url = format!("{BASE_URL}/data/filters");
        let data = self.request(reqwest::Method::GET, &url, None, None)?;
        let result: TradeFilterData = decode(&data)?;
        self.cache
            .set(cache_key, &result.result, cache::ttl::TRADE_DATA);
        Ok(result.result)
    }

    // MARK: - Private

    fn request(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Option<Vec<u8>>,
        session: Option<&str>,
    ) -> Result<Vec<u8>, TradeError> {
        // Ban check + minimum request interval; re-check after sleeping so waiters space out.
        loop {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ban_until) = state.rate_limit_ban_until {
                if ban_until > Instant::now() {
                    let wait = ban_until
                        .saturating_duration_since(Instant::now())
                        .as_secs_f64()
                        .max(1.0);
                    return Err(TradeError::RateLimited(wait));
                }
            }
            let now = Instant::now();
            let elapsed = state
                .last_request_time
                .map(|last| now.saturating_duration_since(last));
            match elapsed {
                Some(elapsed) if elapsed < MIN_REQUEST_INTERVAL => {
                    let wait = MIN_REQUEST_INTERVAL - elapsed;
                    drop(state);
                    std::thread::sleep(wait);
                }
                _ => {
                    state.last_request_time = Some(now);
                    break;
                }
            }
        }

        // Manual Cookie headers (live tokens) are sent only when a session is given,
        // and only ever to the pinned trade host.
        if session.is_some() && !url.starts_with("https://pathofexile2.com/") {
            return Err(TradeError::NetworkError(
                "Refusing to send session cookie to a non-pathofexile2.com URL.".to_string(),
            ));
        }
        let cookie = session.map(|session| format!("POESESSID={session}"));
        let user_agent = if session.is_some() {
            Self::BROWSER_USER_AGENT
        } else {
            Self::USER_AGENT
        };
        let mut headers: Vec<(&str, &str)> = vec![
            ("Content-Type", "application/json"),
            ("Accept", "application/json"),
            ("User-Agent", user_agent),
        ];
        if let Some(cookie) = cookie.as_deref() {
            headers.push(("Cookie", cookie));
        }

        let response = crate::net::send(method, url, &headers, body.as_deref())?;

        if response.status == 429 {
            let retry_after = response
                .retry_after
                .as_deref()
                .and_then(|value| value.trim().parse::<f64>().ok())
                .unwrap_or(5.0);
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.rate_limit_ban_until = (retry_after.is_finite() && retry_after > 0.0)
                .then(|| Instant::now() + Duration::from_secs_f64(retry_after.min(86_400.0)));
            return Err(TradeError::RateLimited(retry_after));
        }

        if !(200..=299).contains(&response.status) {
            let body = String::from_utf8_lossy(&response.body).into_owned();
            let message = TradeError::api_error_message(&body).unwrap_or_else(|| body.clone());
            let preview: String = message.chars().take(500).collect();
            log(&format!("Trade API error {}: {preview}", response.status));
            return Err(TradeError::HttpError(response.status, body));
        }

        Ok(response.body)
    }
}

fn decode<T: serde::de::DeserializeOwned>(data: &[u8]) -> Result<T, TradeError> {
    serde_json::from_slice(data).map_err(|e| TradeError::ParseError(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn client() -> TradeClient {
        let dir = std::env::temp_dir().join(format!("poe2holder-trade-test-{}", uuid::Uuid::new_v4()));
        TradeClient::new(CacheStore::at(dir))
    }

    fn serve_once(response: &'static str) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
                if request.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            stream.write_all(response.as_bytes()).unwrap();
            stream.flush().unwrap();
            String::from_utf8_lossy(&request).to_string()
        });
        (format!("http://{addr}/test"), handle)
    }

    #[test]
    fn encode_query_value_escapes_base64_characters() {
        assert_eq!(
            TradeClient::encode_query_value("abc+def/ghi=="),
            "abc%2Bdef%2Fghi%3D%3D"
        );
    }

    #[test]
    fn fetch_url_encodes_search_id_and_includes_realm() {
        let url = TradeClient::fetch_url(&["a".into(), "b".into()], "H4sI+abc/def=");
        assert_eq!(
            url,
            "https://pathofexile2.com/api/trade/fetch/a,b?query=H4sI%2Babc%2Fdef%3D&realm=poe2"
        );
        assert!(!url.contains('+'));
    }

    #[test]
    fn fetch_url_percent_encodes_reserved_characters_in_ids() {
        let url = TradeClient::fetch_url(
            &["a/b?c#d+e=f,g h".into(), "ok".into()],
            "s1",
        );
        assert_eq!(
            url,
            "https://pathofexile2.com/api/trade/fetch/a%2Fb%3Fc%23d%2Be%3Df%2Cg%20h,ok?query=s1&realm=poe2"
        );
    }

    #[test]
    fn fetch_url_preserves_jwt_path_characters() {
        let token = "eyJhbGciOiJIUzI1NiJ9.abc-def_ghi.jkl";
        let url = TradeClient::fetch_url(&[token.into()], "search-1");
        assert_eq!(
            url,
            format!("https://pathofexile2.com/api/trade/fetch/{token}?query=search-1&realm=poe2")
        );
    }

    #[test]
    fn encode_path_component_escapes_spaces() {
        assert_eq!(
            TradeClient::encode_path_component("Conquerors of Wraeclast"),
            "Conquerors%20of%20Wraeclast"
        );
    }

    #[test]
    fn live_websocket_url_encodes_league_and_search() {
        assert_eq!(
            TradeClient::live_websocket_url("Standard", "H4sI+abc/def="),
            "wss://pathofexile2.com/api/trade/live/poe2/Standard/H4sI%2Babc%2Fdef%3D"
        );
    }

    #[test]
    fn trade_website_url() {
        assert_eq!(
            TradeClient::trade_search_url("Standard", None),
            "https://pathofexile2.com/trade/search/poe2/Standard"
        );
        assert_eq!(
            TradeClient::trade_search_url("Standard", Some("")),
            "https://pathofexile2.com/trade/search/poe2/Standard"
        );
        assert_eq!(
            TradeClient::trade_search_url("Conquerors of Wraeclast", Some("H4sI+abc/def=")),
            "https://pathofexile2.com/trade/search/poe2/Conquerors%20of%20Wraeclast/H4sI%2Babc%2Fdef%3D"
        );
        assert_eq!(
            TradeClient::trade_website_url("Standard", None),
            Some("https://pathofexile2.com/trade/search/poe2/Standard".to_string())
        );
    }

    #[test]
    fn fetch_result_tolerates_non_array_result_and_non_object_entries() {
        let empty: TradeFetchResult =
            serde_json::from_str(r#"{"result": "garbage"}"#).unwrap();
        assert!(empty.result.is_empty());
        let empty: TradeFetchResult = serde_json::from_str(r#"{"result": 5}"#).unwrap();
        assert!(empty.result.is_empty());
        let empty: TradeFetchResult = serde_json::from_str(r#"{"result": null}"#).unwrap();
        assert!(empty.result.is_empty());
        let empty: TradeFetchResult = serde_json::from_str(r#"{}"#).unwrap();
        assert!(empty.result.is_empty());

        let json = r#"
        {
          "result": [
            null,
            "garbage",
            5,
            [1, 2],
            {"id": "ok1", "item": {}, "listing": {}},
            {"broken": true}
          ]
        }
        "#;
        let decoded: TradeFetchResult = serde_json::from_str(json).unwrap();
        let ids: Vec<&str> = decoded.result.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(ids, vec!["ok1", ""]);
    }

    #[test]
    fn fetch_result_skips_null_listings() {
        let json = r#"
        {
          "result": [
            null,
            {
              "id": "abc123",
              "item": {"name": "Test Item", "typeLine": "Quarterstaff"},
              "listing": {"price": {"amount": 5, "currency": "chaos"}, "whisper": "hi"}
            },
            null
          ]
        }
        "#;
        let decoded: TradeFetchResult = serde_json::from_str(json).unwrap();
        assert_eq!(decoded.result.len(), 1);
        assert_eq!(decoded.result[0].id, "abc123");
        assert_eq!(
            decoded.result[0].listing.price.as_ref().unwrap().currency.as_deref(),
            Some("chaos")
        );
    }

    #[test]
    fn fetch_result_decodes_object_form_mods_and_properties() {
        let json = r#"
        {
          "result": [
            {
              "id": "live1",
              "item": {
                "name": "Ventor's Gamble",
                "typeLine": "Gold Ring",
                "ilvl": 82,
                "identified": true,
                "frameType": 3,
                "properties": [
                  {"name": "[Bow]", "values": [], "displayMode": 0, "type": 109},
                  {"name": "[Physical] Damage", "values": [["27-51", 1]], "displayMode": 0, "type": 10},
                  {"name": "[Critical|Critical Hit] Chance", "values": [["5.00%", 0]], "displayMode": 0, "type": 12}
                ],
                "implicitMods": [{
                  "description": "10% increased [ItemRarity|Rarity of Items] found",
                  "domain": "implicit", "hash": "stat.implicit.stat_1"
                }],
                "explicitMods": [{
                  "description": "+13 to maximum Life",
                  "domain": "explicit", "hash": "stat.explicit.stat_3299347043", "mods": []
                }],
                "enchantMods": [{"description": "Enchant mod"}],
                "runeMods": [{"description": "Rune mod"}],
                "craftedMods": [{"description": "Crafted mod"}],
                "fracturedMods": [{"description": "Fractured mod"}],
                "desecratedMods": [{"description": "Desecrated mod"}],
                "mutatedMods": [{"description": "Mutated mod"}]
              },
              "listing": {
                "price": {"amount": 10, "currency": "divine"},
                "account": {"name": "a", "lastCharacterName": "Seller"},
                "whisper": "@Seller hi"
              }
            },
            {
              "id": "legacy1",
              "item": {"name": "", "typeLine": "Gold Ring", "identified": false, "explicitMods": ["+5 to Strength"]},
              "listing": {}
            }
          ]
        }
        "#;
        let decoded: TradeFetchResult = serde_json::from_str(json).unwrap();
        assert_eq!(decoded.result.len(), 2);

        let live = &decoded.result[0].item;
        assert_eq!(live.name.as_deref(), Some("Ventor's Gamble"));
        assert_eq!(live.type_line.as_deref(), Some("Gold Ring"));
        assert_eq!(live.item_level, Some(82));
        assert_eq!(live.properties.as_ref().unwrap().len(), 3);
        assert_eq!(live.explicit_mods, Some(vec!["+13 to maximum Life".to_string()]));
        assert_eq!(
            live.implicit_mods,
            Some(vec!["10% increased [ItemRarity|Rarity of Items] found".to_string()])
        );
        assert_eq!(live.enchant_mods, Some(vec!["Enchant mod".to_string()]));
        assert_eq!(live.rune_mods, Some(vec!["Rune mod".to_string()]));
        assert_eq!(live.crafted_mods, Some(vec!["Crafted mod".to_string()]));
        assert_eq!(live.fractured_mods, Some(vec!["Fractured mod".to_string()]));
        assert_eq!(live.desecrated_mods, Some(vec!["Desecrated mod".to_string()]));
        assert_eq!(live.mutated_mods, Some(vec!["Mutated mod".to_string()]));

        let legacy = &decoded.result[1].item;
        assert_eq!(legacy.name.as_deref(), Some(""));
        assert_eq!(legacy.explicit_mods, Some(vec!["+5 to Strength".to_string()]));
        assert_eq!(legacy.implicit_mods, None);

        // Property values coerce mixed number/string cells.
        let damage = &live.properties.as_ref().unwrap()[1];
        assert_eq!(damage.values, vec![vec!["27-51".to_string(), "1".to_string()]]);
        // Object-form entries without `mods[].tier` and legacy string lists produce no tiers.
        assert_eq!(live.mod_tiers, None);
        assert_eq!(legacy.mod_tiers, None);
        // Sort hashes come from each object entry's `hash`, aligned with the kept mods.
        let hashes = live.mod_hashes.as_ref().expect("hash map");
        assert_eq!(
            hashes.get("implicitMods"),
            Some(&vec![Some("stat.implicit.stat_1".to_string())])
        );
        assert_eq!(
            hashes.get("explicitMods"),
            Some(&vec![Some("stat.explicit.stat_3299347043".to_string())])
        );
        assert_eq!(hashes.get("enchantMods"), None);
        assert_eq!(legacy.mod_hashes, None);
    }

    #[test]
    fn fetch_result_parses_mod_tiers_from_mods_array() {
        let json = r#"
        {
          "result": [
            {
              "id": "a",
              "item": {
                "name": "Test",
                "explicitMods": [
                  {
                    "description": "+10 to maximum Life",
                    "hash": "stat.explicit.stat_1",
                    "mods": [{"name": "Hale", "tier": "P1", "level": 82, "magnitudes": []}]
                  },
                  {
                    "description": "+25% to Fire Resistance",
                    "hash": "stat.explicit.stat_2",
                    "mods": [{"name": "of the Kiln", "tier": "S2"}]
                  },
                  {
                    "description": "+5 to Strength",
                    "hash": "not-a-stat-hash",
                    "mods": [{"name": "of the Bear", "tier": "3"}]
                  },
                  {"description": "Untiered", "mods": []}
                ],
                "implicitMods": [{"description": "+5 to all Attributes"}],
                "runeMods": ["legacy string mod"],
                "craftedMods": [
                  {"description": "Crafted", "mods": [{"tier": null}, {"tier": 4}]}
                ]
              },
              "listing": {}
            }
          ]
        }
        "#;
        let decoded: TradeFetchResult = serde_json::from_str(json).unwrap();
        let item = &decoded.result[0].item;
        assert_eq!(
            item.explicit_mods,
            Some(vec![
                "+10 to maximum Life".to_string(),
                "+25% to Fire Resistance".to_string(),
                "+5 to Strength".to_string(),
                "Untiered".to_string(),
            ])
        );
        let tiers = item.mod_tiers.as_ref().expect("tier map");
        assert_eq!(
            tiers.get("explicitMods"),
            Some(&vec![Some(1), Some(2), Some(3), None])
        );
        assert_eq!(tiers.get("craftedMods"), Some(&vec![Some(4)]));
        assert!(!tiers.contains_key("implicitMods"));
        assert!(!tiers.contains_key("runeMods"));
        let hashes = item.mod_hashes.as_ref().expect("hash map");
        assert_eq!(
            hashes.get("explicitMods"),
            Some(&vec![
                Some("stat.explicit.stat_1".to_string()),
                Some("stat.explicit.stat_2".to_string()),
                None,
                None,
            ])
        );
        assert!(!hashes.contains_key("implicitMods"));
        assert!(!hashes.contains_key("runeMods"));
        assert!(!hashes.contains_key("craftedMods"));
    }

    #[test]
    fn fetch_result_tolerates_odd_mod_shapes() {
        let json = r#"
        {
          "result": [
            {
              "id": "a",
              "item": {
                "name": "Test",
                "explicitMods": [{"description": "ok"}, "legacy", {}, null, 5, {"description": ""}],
                "implicitMods": [{"description": "implicit ok"}, {}]
              },
              "listing": {}
            },
            {
              "id": "b",
              "item": {"name": "Bad", "explicitMods": "oops", "implicitMods": 42},
              "listing": {"price": {"amount": 1, "currency": "exalted"}}
            }
          ]
        }
        "#;
        let decoded: TradeFetchResult = serde_json::from_str(json).unwrap();
        assert_eq!(decoded.result.len(), 2);
        assert_eq!(
            decoded.result[0].item.explicit_mods,
            Some(vec!["ok".to_string(), "legacy".to_string()])
        );
        assert_eq!(
            decoded.result[0].item.implicit_mods,
            Some(vec!["implicit ok".to_string()])
        );
        assert_eq!(decoded.result[1].item.name.as_deref(), Some("Bad"));
        assert_eq!(decoded.result[1].item.explicit_mods, None);
        assert_eq!(decoded.result[1].item.implicit_mods, None);
        assert_eq!(
            decoded.result[1].listing.price.as_ref().unwrap().amount,
            Some(1.0)
        );
    }

    #[test]
    fn listing_price_accepts_numeric_string_and_display_price() {
        let json = r#"
        {"id":"x","item":{},"listing":{"price":{"amount":"12.5","currency":"divine"}}}
        "#;
        let listing: FetchedListing = serde_json::from_str(json).unwrap();
        assert_eq!(listing.listing.price.as_ref().unwrap().amount, Some(12.5));
        assert_eq!(listing.display_price(), "12.5 divine");

        let no_price: FetchedListing = serde_json::from_str(r#"{"id":"x"}"#).unwrap();
        assert_eq!(no_price.display_price(), "No price");
    }

    #[test]
    fn http_error_includes_api_message() {
        let body = r#"{"error":{"code":2,"message":"Unknown item name"}}"#;
        let error = TradeError::HttpError(400, body.to_string());
        assert_eq!(error.to_string(), "Trade API error 400: Unknown item name");
        assert_eq!(
            TradeError::api_error_message(body).as_deref(),
            Some("Unknown item name")
        );
        assert_eq!(
            TradeClient::api_error_message(body).as_deref(),
            Some("Unknown item name")
        );
        assert_eq!(TradeError::api_error_message("not json"), None);
        assert_eq!(TradeError::api_error_message(r#"{"error":{"message":""}}"#), None);
        assert_eq!(
            TradeError::HttpError(500, String::new()).to_string(),
            "Trade API error 500"
        );

        let html = "<html>blocked</html>".repeat(100);
        let capped = TradeError::HttpError(502, html).to_string();
        assert!(capped.starts_with("Trade API error 502: <html>"));
        assert!(capped.ends_with('…'));
        assert!(capped.chars().count() < 340);
    }

    fn ok_response() -> &'static str {
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}"
    }

    #[test]
    fn public_request_sends_default_agent_and_no_cookie() {
        let client = client();
        let (url, handle) = serve_once(ok_response());
        client
            .request(reqwest::Method::GET, &url, None, None)
            .unwrap();
        let request = handle.join().unwrap().to_lowercase();
        assert!(request.contains("get /test http/1.1"));
        assert!(request.contains("user-agent: poe2holder/1.0 (macos; contact: local-dev)"));
        assert!(!request.contains("cookie"));
    }

    #[test]
    fn session_request_is_refused_for_non_pinned_hosts() {
        let client = client();
        let error = client
            .request(
                reqwest::Method::GET,
                "http://127.0.0.1:1/live",
                None,
                Some("session123"),
            )
            .unwrap_err();
        match error {
            TradeError::NetworkError(message) => {
                assert!(message.contains("Refusing to send session cookie"), "{message}");
            }
            other => panic!("expected refusal, got {other:?}"),
        }

        // A public request goes out without a cookie and with the default user agent.
        let (url, handle) = serve_once(ok_response());
        client
            .request(reqwest::Method::GET, &url, None, None)
            .unwrap();
        let request = handle.join().unwrap().to_lowercase();
        assert!(!request.contains("cookie"));
        assert!(request.contains("user-agent: poe2holder/1.0"));
    }

    #[test]
    fn request_429_sets_ban_until_and_returns_rate_limited() {
        let client = client();
        let response = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 7\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let (url, handle) = serve_once(response);
        let error = client
            .request(reqwest::Method::GET, &url, None, None)
            .unwrap_err();
        assert_eq!(error, TradeError::RateLimited(7.0));
        handle.join().unwrap();

        // While banned, the next request fails fast without hitting the network.
        let error = client
            .request(reqwest::Method::GET, "http://127.0.0.1:1/unreachable", None, None)
            .unwrap_err();
        match error {
            TradeError::RateLimited(retry) => assert!(retry >= 1.0 && retry <= 7.0),
            other => panic!("expected rate limited, got {other:?}"),
        }
    }

    #[test]
    fn request_429_without_retry_after_defaults_to_5_seconds() {
        let client = client();
        let response = "HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let (url, handle) = serve_once(response);
        let error = client
            .request(reqwest::Method::GET, &url, None, None)
            .unwrap_err();
        assert_eq!(error, TradeError::RateLimited(5.0));
        handle.join().unwrap();
    }

    #[test]
    fn request_non_2xx_returns_http_error_with_raw_body() {
        let client = client();
        let body = r#"{"error":{"code":2,"message":"Unknown item name"}}"#;
        let response: &'static str = Box::leak(
            format!(
                "HTTP/1.1 400 Bad Request\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .into_boxed_str(),
        );
        let (url, handle) = serve_once(response);
        let error = client
            .request(reqwest::Method::GET, &url, None, None)
            .unwrap_err();
        assert_eq!(error, TradeError::HttpError(400, body.to_string()));
        assert_eq!(error.to_string(), "Trade API error 400: Unknown item name");
        handle.join().unwrap();
    }
}
