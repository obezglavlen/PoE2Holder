//! PoE2 currency exchange and price history client (port of `Services/Poe2ScoutClient.swift`).
//!
//! Sync facade over the shared `net::http_get` helper (blocking reqwest) to match the
//! other ported services; callers on async runtimes should call it off the UI thread.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use poe2holder_core::{ParsedItem, Rarity};
use serde::{Deserialize, Deserializer, Serialize};

use crate::cache::{ttl, CacheStore};
use crate::logger::log;
use crate::trade::TradeError;

const BASE_URL: &str = "https://api.poe2scout.com";
const SNAPSHOT_FAILURE_BACKOFF: Duration = Duration::from_secs(30);

// MARK: - Models

/// One row of `/poe2/Leagues/{league}/ReferenceCurrencies`. `RelativePrice` is in the league's base currency.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Poe2ScoutReferenceCurrency {
    #[serde(rename = "ApiId")]
    pub api_id: String,
    #[serde(rename = "RelativePrice")]
    pub relative_price: f64,
}

/// One item from `/poe2/Leagues/{league}/Items` (Poe2Scout tracks uniques and currency).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Poe2ScoutItem {
    #[serde(rename = "ItemId")]
    pub item_id: i64,
    #[serde(rename = "CategoryApiId", default)]
    pub category_api_id: Option<String>,
    #[serde(rename = "Text", default)]
    pub text: Option<String>,
    #[serde(rename = "Name", default)]
    pub name: Option<String>,
    #[serde(rename = "Type", default)]
    pub r#type: Option<String>,
    #[serde(rename = "ApiId", default)]
    pub api_id: Option<String>,
    #[serde(rename = "CurrentPrice", default)]
    pub current_price: Option<f64>,
    #[serde(rename = "IconUrl", default)]
    pub icon_url: Option<String>,
}

impl Poe2ScoutItem {
    pub fn id(&self) -> i64 {
        self.item_id
    }
}

/// One selectable reference currency from the league currency category.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct Poe2ScoutCurrency {
    #[serde(rename = "ApiId")]
    pub api_id: String,
    #[serde(rename = "Text")]
    pub text: String,
}

impl Poe2ScoutCurrency {
    pub fn id(&self) -> &str {
        &self.api_id
    }
}

impl<'de> Deserialize<'de> for Poe2ScoutCurrency {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        // Some category rows may omit/blank fields; keep decoding and filter them in get_currencies.
        let value = serde_json::Value::deserialize(deserializer)?;
        let object = value
            .as_object()
            .ok_or_else(|| serde::de::Error::custom("expected object"))?;
        let field = |key: &str| {
            object
                .get(key)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        Ok(Self {
            api_id: field("ApiId"),
            text: field("Text"),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Poe2ScoutCurrencyPage {
    #[serde(rename = "Items", default)]
    pub items: Option<Vec<Poe2ScoutCurrency>>,
}

/// One price-history point, already converted to the requested reference currency.
/// `time` is Unix epoch seconds (Swift `Date.timeIntervalSince1970`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Poe2ScoutPricePoint {
    pub price: f64,
    pub time: f64,
    #[serde(default)]
    pub quantity: Option<i64>,
}

impl Poe2ScoutPricePoint {
    pub fn id(&self) -> String {
        format!("{}-{}-{}", self.time, self.price, self.quantity.unwrap_or(0))
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Poe2ScoutHistoryResponse {
    #[serde(rename = "PriceHistory", default)]
    pub price_history: Option<Vec<Poe2ScoutRawPricePoint>>,
    #[serde(rename = "HasMore", default)]
    pub has_more: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Poe2ScoutRawPricePoint {
    #[serde(rename = "Price", default)]
    pub price: Option<f64>,
    #[serde(rename = "Time", default)]
    pub time: Option<String>,
    #[serde(rename = "Quantity", default)]
    pub quantity: Option<i64>,
}

// MARK: - Errors / HTTP

#[derive(Debug, thiserror::Error)]
pub enum ScoutError {
    #[error("HTTP {0}")]
    Http(u16),
    #[error("{0}")]
    Network(String),
}

impl From<TradeError> for ScoutError {
    fn from(error: TradeError) -> Self {
        match error {
            TradeError::HttpError(status, _) => ScoutError::Http(status),
            TradeError::RateLimited(_) => ScoutError::Http(429),
            other => ScoutError::Network(other.to_string()),
        }
    }
}

/// Local GET wrapper over the shared HTTP facade (15s client timeout note: the shared
/// `net` client uses 30s; reused here to avoid a second blocking reqwest client).
fn scout_get(url: &str) -> Result<String, ScoutError> {
    crate::net::http_get(
        url,
        &[
            ("User-Agent", "Poe2Holder/1.0"),
            ("Accept", "application/json"),
        ],
    )
    .map_err(ScoutError::from)
}

/// Builds `{BASE_URL}/poe2/Leagues/{league}[/rest...]` with each segment percent-encoded.
fn league_url(league: &str, rest: &[&str]) -> Option<reqwest::Url> {
    let mut url = reqwest::Url::parse(BASE_URL).ok()?;
    {
        let mut segments = url.path_segments_mut().ok()?;
        segments.pop_if_empty();
        segments.push("poe2");
        segments.push("Leagues");
        segments.push(league);
        for segment in rest {
            segments.push(segment);
        }
    }
    Some(url)
}

// MARK: - Client

struct InFlightSnapshot {
    result: Mutex<Option<Option<HashMap<String, f64>>>>,
    condvar: Condvar,
}

struct SnapshotState {
    failure_until: HashMap<String, Instant>,
    in_flight: HashMap<String, Arc<InFlightSnapshot>>,
}

impl SnapshotState {
    fn new() -> Self {
        Self {
            failure_until: HashMap::new(),
            in_flight: HashMap::new(),
        }
    }
}

/// Fetches live PoE2 currency exchange rates from Poe2Scout.
/// No API key required for the public endpoints.
pub struct Poe2ScoutClient {
    cache: Arc<CacheStore>,
    snapshot_state: Mutex<SnapshotState>,
}

impl Poe2ScoutClient {
    pub fn new(cache: impl Into<Arc<CacheStore>>) -> Self {
        Self {
            cache: cache.into(),
            snapshot_state: Mutex::new(SnapshotState::new()),
        }
    }

    // MARK: - Public API

    /// Get the chaos-equivalent value of a price entry.
    /// Returns `None` if the currency isn't recognized or the rate is unavailable.
    pub fn chaos_equivalent(&self, amount: f64, currency: &str, league: &str) -> Option<f64> {
        let rate = self.rate_to_chaos(&currency.to_lowercase(), league)?;
        Some(amount * rate)
    }

    /// Get exchange rate from one currency to another.
    pub fn exchange_rate(&self, source: &str, target: &str, league: &str) -> Option<f64> {
        let pairs = self.fetch_snapshot(league)?;
        rate(source, target, &pairs)
    }

    /// Convert an amount to chaos using a snapshot fetched via `fetch_snapshot`.
    pub fn convert_chaos(
        &self,
        amount: f64,
        currency: &str,
        pairs: &HashMap<String, f64>,
    ) -> Option<f64> {
        let c = normalize_currency(&currency.to_lowercase());
        if c == "chaos" {
            return Some(amount);
        }
        let rate = rate(&c, "chaos", pairs)?;
        Some(amount * rate)
    }

    /// Fetch all league names for PoE2 realm.
    pub fn get_leagues(&self) -> Vec<String> {
        let cache_key = "poe2scout:leagues";
        if let Some(cached) = self.cache.get::<Vec<String>>(cache_key) {
            return cached;
        }
        let url = format!("{BASE_URL}/poe2/Leagues");
        match scout_get(&url) {
            Ok(data) => {
                if let Ok(rows) =
                    serde_json::from_str::<Vec<serde_json::Map<String, serde_json::Value>>>(&data)
                {
                    // The API uses "Value" today; "name" is the older key.
                    let names: Vec<String> = rows
                        .iter()
                        .filter_map(|row| {
                            let value = match row.get("name") {
                                Some(value) => Some(value),
                                None => row.get("Value"),
                            };
                            value.and_then(|v| v.as_str()).map(str::to_string)
                        })
                        .collect();
                    self.cache.set(cache_key, &names, ttl::TRADE_DATA);
                    return names;
                }
                Vec::new()
            }
            Err(error) => {
                log(&format!("Poe2Scout leagues error: {error}"));
                Vec::new()
            }
        }
    }

    /// Price history is only published for uniques and currency; fall back to the three core orbs
    /// so the chart selector still works when the league currency fetch fails.
    pub fn fallback_currencies() -> Vec<Poe2ScoutCurrency> {
        vec![
            Poe2ScoutCurrency {
                api_id: "exalted".to_string(),
                text: "Exalted Orb".to_string(),
            },
            Poe2ScoutCurrency {
                api_id: "chaos".to_string(),
                text: "Chaos Orb".to_string(),
            },
            Poe2ScoutCurrency {
                api_id: "divine".to_string(),
                text: "Divine Orb".to_string(),
            },
        ]
    }

    /// Valid league currencies, sorted by display name case-insensitively.
    pub fn sanitize_currencies(items: &[Poe2ScoutCurrency]) -> Vec<Poe2ScoutCurrency> {
        let mut valid: Vec<Poe2ScoutCurrency> = items
            .iter()
            .filter(|c| !c.api_id.trim().is_empty() && !c.text.trim().is_empty())
            .cloned()
            .collect();
        valid.sort_by(|a, b| a.text.to_lowercase().cmp(&b.text.to_lowercase()));
        valid
    }

    /// Fetch the league's currency orb list (cached 24h); returns the core fallback on failure.
    pub fn get_currencies(&self, league: &str) -> Vec<Poe2ScoutCurrency> {
        let cache_key = format!("poe2scout:currencies:{league}");
        if let Some(cached) = self.cache.get::<Vec<Poe2ScoutCurrency>>(&cache_key) {
            let valid = Self::sanitize_currencies(&cached);
            if !valid.is_empty() {
                return valid;
            }
        }
        let Some(mut url) = league_url(league, &["Currencies", "ByCategory"]) else {
            return Self::fallback_currencies();
        };
        url.query_pairs_mut()
            .append_pair("category", "currency")
            .append_pair("perPage", "250");
        match scout_get(url.as_str()) {
            Ok(data) => match serde_json::from_str::<Poe2ScoutCurrencyPage>(&data) {
                Ok(page) => {
                    let currencies = Self::sanitize_currencies(&page.items.unwrap_or_default());
                    if currencies.is_empty() {
                        return Self::fallback_currencies();
                    }
                    self.cache.set(&cache_key, &currencies, ttl::TRADE_DATA);
                    currencies
                }
                Err(error) => {
                    log(&format!(
                        "Poe2Scout currencies error for {league}: {error}"
                    ));
                    Self::fallback_currencies()
                }
            },
            Err(ScoutError::Http(status)) => {
                log(&format!(
                    "Poe2Scout currencies HTTP error for {league}: {status}"
                ));
                Self::fallback_currencies()
            }
            Err(error) => {
                log(&format!(
                    "Poe2Scout currencies error for {league}: {error}"
                ));
                Self::fallback_currencies()
            }
        }
    }

    /// Fetch the league's tracked item list (cached 24h); `None` on failure, `Some` (possibly empty) on success.
    pub fn get_items(&self, league: &str) -> Option<Vec<Poe2ScoutItem>> {
        let cache_key = format!("poe2scout:items:{league}");
        if let Some(cached) = self.cache.get::<Vec<Poe2ScoutItem>>(&cache_key) {
            return Some(cached);
        }
        let url = league_url(league, &["Items"])?;
        match scout_get(url.as_str()) {
            Ok(data) => match serde_json::from_str::<Vec<Poe2ScoutItem>>(&data) {
                Ok(items) => {
                    self.cache.set(&cache_key, &items, ttl::TRADE_DATA);
                    Some(items)
                }
                Err(error) => {
                    log(&format!("Poe2Scout items error for {league}: {error}"));
                    None
                }
            },
            Err(ScoutError::Http(status)) => {
                log(&format!("Poe2Scout items HTTP error for {league}: {status}"));
                None
            }
            Err(error) => {
                log(&format!("Poe2Scout items error for {league}: {error}"));
                None
            }
        }
    }

    /// Fetch price history converted to `reference_currency` (newest-first from the API, returned ascending).
    /// Returns `None` on network/HTTP/decode error and `Some(vec![])` for a valid empty history.
    pub fn get_price_history(
        &self,
        item_id: i64,
        league: &str,
        reference_currency: &str,
        log_count: i64,
    ) -> Option<Vec<Poe2ScoutPricePoint>> {
        let cache_key =
            format!("poe2scout:history:{league}:{item_id}:{reference_currency}:{log_count}");
        if let Some(cached) = self.cache.get::<Vec<Poe2ScoutPricePoint>>(&cache_key) {
            return Some(cached);
        }
        let item_id_text = item_id.to_string();
        let mut url = league_url(league, &["Items", &item_id_text, "History"])?;
        url.query_pairs_mut()
            .append_pair("logCount", &log_count.to_string())
            .append_pair("referenceCurrency", reference_currency);
        match scout_get(url.as_str()) {
            Ok(data) => match Self::parse_price_history(data.as_bytes()) {
                Ok(points) => {
                    self.cache.set(&cache_key, &points, ttl::CURRENCY_RATES);
                    Some(points)
                }
                Err(error) => {
                    log(&format!(
                        "Poe2Scout history error for {league}/{item_id}: {error}"
                    ));
                    None
                }
            },
            Err(ScoutError::Http(status)) => {
                log(&format!(
                    "Poe2Scout history HTTP error for {league}/{item_id}: {status}"
                ));
                None
            }
            Err(error) => {
                log(&format!(
                    "Poe2Scout history error for {league}/{item_id}: {error}"
                ));
                None
            }
        }
    }

    // MARK: - Price history parsing

    /// Tolerant ISO-8601 parser: handles fractional seconds of any precision (Poe2Scout sends 7 digits)
    /// and timestamps without fractional seconds. Returns Unix epoch seconds.
    pub fn parse_timestamp(raw: &str) -> Option<f64> {
        fn digits(bytes: &[u8], i: &mut usize, n: usize) -> Option<i64> {
            if *i + n > bytes.len() {
                return None;
            }
            let mut value = 0i64;
            for _ in 0..n {
                let byte = bytes[*i];
                if !byte.is_ascii_digit() {
                    return None;
                }
                value = value * 10 + (byte - b'0') as i64;
                *i += 1;
            }
            Some(value)
        }

        let text = raw.trim();
        if text.is_empty() {
            return None;
        }
        let bytes = text.as_bytes();
        let mut i = 0usize;

        let year = digits(bytes, &mut i, 4)?;
        if bytes.get(i) != Some(&b'-') {
            return None;
        }
        i += 1;
        let month = digits(bytes, &mut i, 2)?;
        if bytes.get(i) != Some(&b'-') {
            return None;
        }
        i += 1;
        let day = digits(bytes, &mut i, 2)?;
        if !matches!(bytes.get(i), Some(b'T') | Some(b't')) {
            return None;
        }
        i += 1;
        let hour = digits(bytes, &mut i, 2)?;
        if bytes.get(i) != Some(&b':') {
            return None;
        }
        i += 1;
        let minute = digits(bytes, &mut i, 2)?;
        if bytes.get(i) != Some(&b':') {
            return None;
        }
        i += 1;
        let second = digits(bytes, &mut i, 2)?;

        if !(1..=12).contains(&month)
            || day < 1
            || day > days_in_month(year, month)
            || hour > 23
            || minute > 59
            || second > 59
        {
            return None;
        }

        // Normalize arbitrary fractional precision (e.g. 7 digits) to milliseconds.
        let mut millis = 0i64;
        if bytes.get(i) == Some(&b'.') {
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i == start {
                return None;
            }
            let fraction = &bytes[start..i];
            for k in 0..3 {
                millis = millis * 10 + fraction.get(k).map(|c| (c - b'0') as i64).unwrap_or(0);
            }
        }

        let offset_secs = match bytes.get(i) {
            Some(b'Z') | Some(b'z') => {
                i += 1;
                0i64
            }
            Some(sign @ (b'+' | b'-')) => {
                i += 1;
                let oh = digits(bytes, &mut i, 2)?;
                if bytes.get(i) == Some(&b':') {
                    i += 1;
                }
                let om = digits(bytes, &mut i, 2)?;
                if oh > 23 || om > 59 {
                    return None;
                }
                let total = oh * 3600 + om * 60;
                if *sign == b'+' {
                    total
                } else {
                    -total
                }
            }
            _ => return None,
        };
        if i != bytes.len() {
            return None;
        }

        let days = days_from_civil(year, month as u32, day as u32);
        let secs = days * 86_400 + hour * 3600 + minute * 60 + second - offset_secs;
        Some(secs as f64 + millis as f64 / 1000.0)
    }

    /// Decode a history response, skipping invalid timestamps/non-finite/negative prices, sorted oldest-first.
    pub fn parse_price_history(data: &[u8]) -> Result<Vec<Poe2ScoutPricePoint>, serde_json::Error> {
        let response: Poe2ScoutHistoryResponse = serde_json::from_slice(data)?;
        let mut points: Vec<Poe2ScoutPricePoint> = Vec::new();
        for raw in response.price_history.unwrap_or_default() {
            let Some(price) = raw.price else {
                continue;
            };
            if !price.is_finite() || price < 0.0 {
                continue;
            }
            let Some(time_string) = raw.time.as_deref() else {
                continue;
            };
            let Some(time) = Self::parse_timestamp(time_string) else {
                continue;
            };
            points.push(Poe2ScoutPricePoint {
                price,
                time,
                quantity: raw.quantity,
            });
        }
        points.sort_by(|a, b| {
            a.time
                .partial_cmp(&b.time)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Ok(points)
    }

    /// Resolve a parsed item to Poe2Scout's tracked item (uniques and currency only).
    pub fn resolve_item(item: &ParsedItem, items: &[Poe2ScoutItem]) -> Option<Poe2ScoutItem> {
        fn lower(value: Option<&str>) -> String {
            value.unwrap_or("").trim().to_lowercase()
        }
        fn strip_orb(value: &str) -> &str {
            value.strip_suffix(" orb").unwrap_or(value)
        }

        match item.rarity {
            Rarity::Currency => {
                let names: Vec<String> = [Some(item.name.as_str()), Some(item.base_type.as_str())]
                    .into_iter()
                    .map(lower)
                    .filter(|name| !name.is_empty())
                    .collect();
                if names.is_empty() {
                    return None;
                }
                // Stackables live in several categories (currency, fragments, uncutgems, essences, runes, ...),
                // so match by text/name/apiId without a category guard. Exact display text wins first
                // (e.g. "Uncut Support Gem (Level 2)" vs other levels).
                if let Some(exact) = items.iter().find(|candidate| {
                    let text = lower(candidate.text.as_deref());
                    !text.is_empty() && names.contains(&text)
                }) {
                    return Some(exact.clone());
                }
                items
                    .iter()
                    .find(|candidate| {
                        let fields: Vec<String> = [
                            candidate.text.as_deref(),
                            candidate.name.as_deref(),
                            candidate.r#type.as_deref(),
                            candidate.api_id.as_deref(),
                        ]
                        .into_iter()
                        .map(lower)
                        .filter(|field| !field.is_empty())
                        .collect();
                        names.iter().any(|name| {
                            let stripped_name = strip_orb(name);
                            fields.iter().any(|field| {
                                let stripped_field = strip_orb(field);
                                name.as_str() == field.as_str()
                                    || stripped_name == field.as_str()
                                    || name.as_str() == stripped_field
                                    || stripped_name == stripped_field
                            })
                        })
                    })
                    .cloned()
            }
            Rarity::Unique => {
                let name = lower(Some(item.name.as_str()));
                let base = lower(Some(item.base_type.as_str()));
                if name.is_empty() {
                    return None;
                }
                if !base.is_empty() {
                    if let Some(exact) = items.iter().find(|candidate| {
                        lower(candidate.name.as_deref()) == name
                            && lower(candidate.r#type.as_deref()) == base
                    }) {
                        return Some(exact.clone());
                    }
                }
                if let Some(by_name) = items
                    .iter()
                    .find(|candidate| lower(candidate.name.as_deref()) == name)
                {
                    return Some(by_name.clone());
                }
                let full_text = if base.is_empty() {
                    name
                } else {
                    format!("{name} {base}")
                };
                items
                    .iter()
                    .find(|candidate| lower(candidate.text.as_deref()) == full_text)
                    .cloned()
            }
            _ => None,
        }
    }

    // MARK: - Private

    // shortcut: Poe2Scout's /ReferenceCurrencies only returns exalted, chaos, divine.
    // Currencies beyond these (alch, regal, vaal, annul, mirror, aug, transmute)
    // will have no chaos conversion until we fetch /Items too.
    fn rate_to_chaos(&self, currency: &str, league: &str) -> Option<f64> {
        let c = normalize_currency(currency);
        if c == "chaos" {
            return Some(1.0);
        }
        self.exchange_rate(&c, "chaos", league)
    }

    /// Build exchange pairs from raw reference-currency rows.
    /// Each row's relative price is in the league's base currency; `source->target` is
    /// how many target units one source unit is worth.
    pub fn build_snapshot_pairs(refs: &[Poe2ScoutReferenceCurrency]) -> HashMap<String, f64> {
        let entries: Vec<&Poe2ScoutReferenceCurrency> = refs
            .iter()
            .filter(|entry| entry.relative_price > 0.0)
            .collect();
        let mut pairs: HashMap<String, f64> = HashMap::new();
        for source in &entries {
            for target in &entries {
                if target.api_id != source.api_id {
                    pairs.insert(
                        format!(
                            "{}->{}",
                            source.api_id.to_lowercase(),
                            target.api_id.to_lowercase()
                        ),
                        source.relative_price / target.relative_price,
                    );
                }
            }
        }
        pairs
    }

    /// Exchange-rate snapshot for `league`, or `None` if unavailable.
    /// Cached results win; failures are remembered briefly and concurrent calls share one request.
    pub fn fetch_snapshot(&self, league: &str) -> Option<HashMap<String, f64>> {
        self.fetch_snapshot_with(league, &|league| self.fetch_snapshot_from_network(league))
    }

    /// Snapshot fetch/coalescing/backoff with the network call injected (test seam).
    fn fetch_snapshot_with(
        &self,
        league: &str,
        fetch: &(dyn Fn(&str) -> Option<HashMap<String, f64>> + Send + Sync),
    ) -> Option<HashMap<String, f64>> {
        let cache_key = format!("poe2scout:snapshot:{league}");
        if let Some(cached) = self.cache.get::<HashMap<String, f64>>(&cache_key) {
            return Some(cached);
        }

        let (is_leader, flight) = {
            let mut state = self
                .snapshot_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(failure_until) = state.failure_until.get(league) {
                if *failure_until > Instant::now() {
                    return None;
                }
            }
            if let Some(existing) = state.in_flight.get(league) {
                (false, Arc::clone(existing))
            } else {
                let flight = Arc::new(InFlightSnapshot {
                    result: Mutex::new(None),
                    condvar: Condvar::new(),
                });
                state
                    .in_flight
                    .insert(league.to_string(), Arc::clone(&flight));
                (true, flight)
            }
        };

        if !is_leader {
            let mut result = flight.result.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(value) = result.as_ref() {
                    return value.clone();
                }
                result = flight
                    .condvar
                    .wait(result)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }

        let result = fetch(league);
        if let Some(ref pairs) = result {
            self.cache.set(&cache_key, pairs, ttl::CURRENCY_RATES);
        }
        {
            let mut state = self
                .snapshot_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.in_flight.remove(league);
            if result.is_none() {
                state.failure_until.insert(
                    league.to_string(),
                    Instant::now() + SNAPSHOT_FAILURE_BACKOFF,
                );
            }
            let mut done = flight.result.lock().unwrap_or_else(|e| e.into_inner());
            *done = Some(result.clone());
            flight.condvar.notify_all();
        }
        result
    }

    fn fetch_snapshot_from_network(&self, league: &str) -> Option<HashMap<String, f64>> {
        let url = league_url(league, &["ReferenceCurrencies"])?;
        match scout_get(url.as_str()) {
            Ok(data) => {
                // The live API exposes relative prices rather than a precomputed pair map, so derive every cross rate.
                match serde_json::from_str::<Vec<Poe2ScoutReferenceCurrency>>(&data) {
                    Ok(currencies) => Some(Self::build_snapshot_pairs(&currencies)),
                    Err(error) => {
                        log(&format!("Poe2Scout snapshot error for {league}: {error}"));
                        None
                    }
                }
            }
            // Non-2xx is silent here, matching Swift (only the throw path logs).
            Err(ScoutError::Http(_)) => None,
            Err(error) => {
                log(&format!("Poe2Scout snapshot error for {league}: {error}"));
                None
            }
        }
    }
}

// MARK: - Helpers

fn normalize_currency(c: &str) -> String {
    match c {
        "exalted orb" | "exalted" => "exalted",
        "divine orb" | "divine" => "divine",
        "chaos orb" | "chaos" => "chaos",
        "orb of alchemy" | "alch" => "alch",
        "orb of augmentation" | "aug" => "aug",
        "orb of transmutation" | "transmute" => "transmute",
        "regal orb" | "regal" => "regal",
        "vaal orb" | "vaal" => "vaal",
        "orb of annulment" | "annul" => "annul",
        "mirror of kalandra" | "mirror" => "mirror",
        "exalted_divine" => "divine",
        other => other,
    }
    .to_string()
}

/// Look up one currency-to-currency rate inside an already-fetched snapshot.
fn rate(source: &str, target: &str, pairs: &HashMap<String, f64>) -> Option<f64> {
    let src = normalize_currency(&source.to_lowercase());
    let dst = normalize_currency(&target.to_lowercase());

    // Direct pair
    if let Some(&value) = pairs.get(&format!("{src}->{dst}")) {
        return Some(value);
    }

    // Reverse pair
    if let Some(&value) = pairs.get(&format!("{dst}->{src}")) {
        if value != 0.0 {
            return Some(1.0 / value);
        }
    }

    // Triangular via chaos
    if src != "chaos" && dst != "chaos" {
        if let (Some(&to_chaos), Some(&from_chaos)) = (
            pairs.get(&format!("{src}->chaos")),
            pairs.get(&format!("chaos->{dst}")),
        ) {
            return Some(to_chaos * from_chaos);
        }
    }

    None
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Days since 1970-01-01 (Howard Hinnant's civil-date algorithm).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn test_cache() -> CacheStore {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "poe2holder-scout-test-{}-{}",
            std::process::id(),
            n
        ));
        CacheStore::at(dir)
    }

    const ITEMS_JSON: &str = r#"[
      {"ItemId": 2, "CategoryApiId": "accessory", "Text": "Astramentis Stellar Amulet", "Name": "Astramentis", "Type": "Stellar Amulet", "ApiId": null, "CurrentPrice": 0, "IconUrl": "https://example.com/astramentis.png"},
      {"ItemId": 287, "CategoryApiId": "currency", "Text": "Chaos Orb", "Name": null, "Type": null, "ApiId": "chaos", "CurrentPrice": 2, "IconUrl": "https://example.com/chaos.png"},
      {"ItemId": 290, "CategoryApiId": "currency", "Text": "Exalted Orb", "Name": null, "Type": null, "ApiId": "exalted", "CurrentPrice": 1, "IconUrl": null},
      {"ItemId": 291, "CategoryApiId": "currency", "Text": "Divine Orb", "Name": null, "Type": null, "ApiId": "divine", "CurrentPrice": 22.6, "IconUrl": null}
    ]"#;

    #[test]
    fn decode_items_and_resolve_unique_and_currency() {
        let items: Vec<Poe2ScoutItem> = serde_json::from_str(ITEMS_JSON).unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].item_id, 2);
        assert_eq!(items[0].id(), 2);
        assert_eq!(items[0].name.as_deref(), Some("Astramentis"));
        assert_eq!(items[0].r#type.as_deref(), Some("Stellar Amulet"));
        assert_eq!(items[1].api_id.as_deref(), Some("chaos"));
        assert!(items[1].name.is_none());
        assert_eq!(items[1].category_api_id.as_deref(), Some("currency"));
        assert_eq!(items[3].current_price, Some(22.6));
        // Cache JSON keys match Swift CodingKeys.
        let serialized = serde_json::to_string(&items[0]).unwrap();
        assert!(serialized.contains("\"ItemId\":2"));
        assert!(serialized.contains("\"CategoryApiId\":\"accessory\""));

        let unique_text = "Rarity: Unique\nAstramentis\nStellar Amulet\n--------\nItem Level: 80";
        let unique = poe2holder_core::ItemParser::parse(unique_text).unwrap();
        let resolved_unique = Poe2ScoutClient::resolve_item(&unique, &items).unwrap();
        assert_eq!(resolved_unique.item_id, 2);

        let currency_text = "Rarity: Currency\nChaos Orb\n--------\nStack Size: 20/20";
        let chaos = poe2holder_core::ItemParser::parse(currency_text).unwrap();
        let resolved_chaos = Poe2ScoutClient::resolve_item(&chaos, &items).unwrap();
        assert_eq!(resolved_chaos.item_id, 287);
        assert_eq!(resolved_chaos.api_id.as_deref(), Some("chaos"));

        let exalted = poe2holder_core::ItemParser::parse(
            "Rarity: Currency\nExalted Orb\n--------\nStack Size: 20/20",
        )
        .unwrap();
        assert_eq!(
            Poe2ScoutClient::resolve_item(&exalted, &items).unwrap().item_id,
            290
        );
    }

    #[test]
    fn resolve_item_fallbacks_and_non_matches() {
        // Currency match tolerates the " orb" suffix/alias against ApiId/Text.
        let suffix_items: Vec<Poe2ScoutItem> = serde_json::from_str(
            r#"[{"ItemId": 999, "CategoryApiId": "currency", "Text": "Chaos", "Name": null, "Type": null, "ApiId": "chaos", "CurrentPrice": null, "IconUrl": null}]"#,
        )
        .unwrap();
        let chaos = poe2holder_core::ItemParser::parse(
            "Rarity: Currency\nChaos Orb\n--------\nStack Size: 20/20",
        )
        .unwrap();
        assert_eq!(
            Poe2ScoutClient::resolve_item(&chaos, &suffix_items)
                .unwrap()
                .item_id,
            999
        );

        // Unique fallback 1: Name matches when the base type differs.
        let by_name_items: Vec<Poe2ScoutItem> = serde_json::from_str(
            r#"[{"ItemId": 10, "CategoryApiId": "accessory", "Text": "Astramentis", "Name": "Astramentis", "Type": "Other Amulet", "ApiId": null, "CurrentPrice": 0, "IconUrl": null}]"#,
        )
        .unwrap();
        let astramentis = poe2holder_core::ItemParser::parse(
            "Rarity: Unique\nAstramentis\nStellar Amulet\n--------\nItem Level: 80",
        )
        .unwrap();
        assert_eq!(
            Poe2ScoutClient::resolve_item(&astramentis, &by_name_items)
                .unwrap()
                .item_id,
            10
        );

        // Unique fallback 2: Text matches "name baseType" when Name/Type are absent.
        let by_text_items: Vec<Poe2ScoutItem> = serde_json::from_str(
            r#"[{"ItemId": 11, "CategoryApiId": "accessory", "Text": "Astramentis Stellar Amulet", "Name": null, "Type": null, "ApiId": null, "CurrentPrice": 0, "IconUrl": null}]"#,
        )
        .unwrap();
        assert_eq!(
            Poe2ScoutClient::resolve_item(&astramentis, &by_text_items)
                .unwrap()
                .item_id,
            11
        );

        // Rares and unknown uniques are not tracked.
        let rare = poe2holder_core::ItemParser::parse(
            "Rarity: Rare\nDoom Loop\nGold Ring\n--------\nItem Level: 80",
        )
        .unwrap();
        assert!(Poe2ScoutClient::resolve_item(&rare, &by_text_items).is_none());
        let unknown_unique = poe2holder_core::ItemParser::parse(
            "Rarity: Unique\nUnknown Unique\nGold Ring\n--------\nItem Level: 80",
        )
        .unwrap();
        assert!(Poe2ScoutClient::resolve_item(&unknown_unique, &by_name_items).is_none());
    }

    #[test]
    fn resolve_stackable_outside_currency_category() {
        let stackables: Vec<Poe2ScoutItem> = serde_json::from_str(
            r#"[
              {"ItemId": 301, "CategoryApiId": "fragments", "Text": "Breach Splinter", "Name": null, "Type": null, "ApiId": "breach-splinter", "CurrentPrice": 0, "IconUrl": null},
              {"ItemId": 4511, "CategoryApiId": "uncutgems", "Text": "Uncut Support Gem (Level 1)", "Name": null, "Type": null, "ApiId": "uncut-support-gem-1", "CurrentPrice": 0, "IconUrl": null},
              {"ItemId": 4513, "CategoryApiId": "uncutgems", "Text": "Uncut Support Gem (Level 2)", "Name": null, "Type": null, "ApiId": "uncut-support-gem-2", "CurrentPrice": 0, "IconUrl": null},
              {"ItemId": 357, "CategoryApiId": "essences", "Text": "Essence of the Body", "Name": null, "Type": null, "ApiId": "essence-of-the-body", "CurrentPrice": 0, "IconUrl": null},
              {"ItemId": 312, "CategoryApiId": "runes", "Text": "Lesser Desert Rune", "Name": null, "Type": null, "ApiId": "lesser-desert-rune", "CurrentPrice": 0, "IconUrl": null}
            ]"#,
        )
        .unwrap();

        let breach = poe2holder_core::ItemParser::parse(
            "Rarity: Currency\nBreach Splinter\n--------\nStack Size: 12/20",
        )
        .unwrap();
        assert_eq!(
            Poe2ScoutClient::resolve_item(&breach, &stackables)
                .unwrap()
                .item_id,
            301
        );

        let uncut_gem_2 = poe2holder_core::ItemParser::parse(
            "Item Class: Uncut Gems\nRarity: Currency\nUncut Support Gem (Level 2)\n--------\nStack Size: 1/1",
        )
        .unwrap();
        assert_eq!(
            Poe2ScoutClient::resolve_item(&uncut_gem_2, &stackables)
                .unwrap()
                .item_id,
            4513
        );

        let uncut_gem_1 = poe2holder_core::ItemParser::parse(
            "Item Class: Uncut Gems\nRarity: Currency\nUncut Support Gem (Level 1)\n--------\nStack Size: 1/1",
        )
        .unwrap();
        assert_eq!(
            Poe2ScoutClient::resolve_item(&uncut_gem_1, &stackables)
                .unwrap()
                .item_id,
            4511
        );

        let essence = poe2holder_core::ItemParser::parse(
            "Rarity: Currency\nEssence of the Body\n--------\nStack Size: 1/10",
        )
        .unwrap();
        assert_eq!(
            Poe2ScoutClient::resolve_item(&essence, &stackables)
                .unwrap()
                .item_id,
            357
        );

        let rune = poe2holder_core::ItemParser::parse(
            "Rarity: Currency\nLesser Desert Rune\n--------\nStack Size: 1/10",
        )
        .unwrap();
        assert_eq!(
            Poe2ScoutClient::resolve_item(&rune, &stackables)
                .unwrap()
                .item_id,
            312
        );
    }

    #[test]
    fn decode_currencies_wrapper_sanitize_and_fallback() {
        let json = r#"{"CurrentPage":1,"Pages":1,"Total":5,"Items":[
          {"ApiId":"divine","Text":"Divine Orb"},
          {"ApiId":"chaos","Text":"Chaos Orb"},
          {"ApiId":"","Text":"Broken"},
          {"ApiId":"exalted","Text":"Exalted Orb"},
          {"ApiId":"mirror","Text":""}
        ]}"#;
        let page: Poe2ScoutCurrencyPage = serde_json::from_str(json).unwrap();
        let raw = page.items.unwrap();
        assert_eq!(
            raw.iter().map(|c| c.api_id.as_str()).collect::<Vec<_>>(),
            ["divine", "chaos", "", "exalted", "mirror"]
        );

        let sanitized = Poe2ScoutClient::sanitize_currencies(&raw);
        assert_eq!(
            sanitized
                .iter()
                .map(|c| c.api_id.as_str())
                .collect::<Vec<_>>(),
            ["chaos", "divine", "exalted"]
        );
        assert_eq!(
            sanitized
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>(),
            ["Chaos Orb", "Divine Orb", "Exalted Orb"]
        );
        assert_eq!(
            sanitized.iter().map(|c| c.id()).collect::<Vec<_>>(),
            ["chaos", "divine", "exalted"]
        );

        let fallback = Poe2ScoutClient::fallback_currencies();
        assert_eq!(
            fallback
                .iter()
                .map(|c| c.api_id.as_str())
                .collect::<Vec<_>>(),
            ["exalted", "chaos", "divine"]
        );
        assert_eq!(
            fallback.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
            ["Exalted Orb", "Chaos Orb", "Divine Orb"]
        );

        // Missing / null fields decode to empty strings instead of failing.
        let tolerant: Poe2ScoutCurrency = serde_json::from_str(r#"{"Text":"Only Text"}"#).unwrap();
        assert_eq!(tolerant.api_id, "");
        assert_eq!(tolerant.text, "Only Text");
        let nulls: Poe2ScoutCurrency =
            serde_json::from_str(r#"{"ApiId":null,"Text":null}"#).unwrap();
        assert_eq!(nulls.api_id, "");
        assert_eq!(nulls.text, "");
        // Cache JSON keys match Swift CodingKeys.
        let serialized = serde_json::to_string(&fallback[0]).unwrap();
        assert!(serialized.contains("\"ApiId\":\"exalted\""));
        assert!(serialized.contains("\"Text\":\"Exalted Orb\""));
    }

    #[test]
    fn parse_price_history_sorts_ascending_and_skips_invalid_points() {
        let json = r#"{
          "PriceHistory": [
            {"Price": 0.088, "Time": "2026-12-26T12:29:49.7425580Z", "Quantity": 0},
            {"Price": 0.08, "Time": "2026-12-26T11:29:49.7425580Z", "Quantity": 2},
            {"Price": 0.056, "Time": "2026-12-26T10:29:49.7425580Z", "Quantity": 38},
            {"Price": 0.05, "Time": "2026-12-26T09:29:49Z", "Quantity": 5},
            {"Price": 0.07, "Time": "not-a-date", "Quantity": 1},
            {"Price": -1, "Time": "2026-12-26T13:29:49.7425580Z", "Quantity": 1},
            {"Price": 0.09, "Time": "2026-12-26T13:29:49.7425580Z", "Quantity": null}
          ],
          "HasMore": true
        }"#;
        let points = Poe2ScoutClient::parse_price_history(json.as_bytes()).unwrap();
        assert_eq!(points.len(), 5);
        assert_eq!(
            points.iter().map(|p| p.price).collect::<Vec<_>>(),
            [0.05, 0.056, 0.08, 0.088, 0.09]
        );
        assert_eq!(
            points.iter().map(|p| p.quantity).collect::<Vec<_>>(),
            [Some(5), Some(38), Some(2), Some(0), None]
        );
        assert!(points.windows(2).all(|w| w[0].time <= w[1].time));
        assert!((points[4].time - points[3].time - 3600.0).abs() < 0.001);

        assert_eq!(
            Poe2ScoutClient::parse_price_history(br#"{"PriceHistory":[],"HasMore":false}"#)
                .unwrap(),
            vec![]
        );
        assert!(Poe2ScoutClient::parse_price_history(b"not json").is_err());
    }

    #[test]
    fn parse_timestamp_fractional_non_fractional_and_invalid() {
        let base = 1_798_287_038.0; // 2026-12-26T12:10:38Z

        let fractional =
            Poe2ScoutClient::parse_timestamp("2026-12-26T12:10:38.1310200Z").unwrap();
        assert!((fractional - (base + 0.131)).abs() < 0.0001);

        let plain = Poe2ScoutClient::parse_timestamp("2026-12-26T12:10:38Z").unwrap();
        assert!((plain - base).abs() < 0.0001);

        let offset = Poe2ScoutClient::parse_timestamp("2026-12-26T13:10:38+01:00").unwrap();
        assert!((offset - base).abs() < 0.0001);

        assert!(Poe2ScoutClient::parse_timestamp("not-a-date").is_none());
        assert!(Poe2ScoutClient::parse_timestamp("").is_none());
        assert!(Poe2ScoutClient::parse_timestamp("2026-13-26T12:10:38Z").is_none());
    }

    #[test]
    fn league_url_encodes_path_segments_and_query() {
        let url = league_url("Conquerors of Wraeclast", &["Currencies", "ByCategory"]).unwrap();
        assert_eq!(
            url.as_str(),
            "https://api.poe2scout.com/poe2/Leagues/Conquerors%20of%20Wraeclast/Currencies/ByCategory"
        );
        let mut history = league_url("Standard", &["Items", "42", "History"]).unwrap();
        history
            .query_pairs_mut()
            .append_pair("logCount", "48")
            .append_pair("referenceCurrency", "divine");
        assert_eq!(
            history.as_str(),
            "https://api.poe2scout.com/poe2/Leagues/Standard/Items/42/History?logCount=48&referenceCurrency=divine"
        );
    }

    #[test]
    fn snapshot_pair_derivation_math() {
        let refs = vec![
            Poe2ScoutReferenceCurrency {
                api_id: "exalted".to_string(),
                relative_price: 1.0,
            },
            Poe2ScoutReferenceCurrency {
                api_id: "chaos".to_string(),
                relative_price: 3.0,
            },
            Poe2ScoutReferenceCurrency {
                api_id: "divine".to_string(),
                relative_price: 30.0,
            },
        ];
        let pairs = Poe2ScoutClient::build_snapshot_pairs(&refs);

        assert!((pairs["divine->chaos"] - 10.0).abs() < 0.01);
        assert!((pairs["chaos->divine"] - 0.1).abs() < 0.01);
        assert!((pairs["exalted->chaos"] - 1.0 / 3.0).abs() < 0.01);
        assert!((pairs["chaos->exalted"] - 3.0).abs() < 0.01);
        assert!((pairs["divine->exalted"] - 30.0).abs() < 0.01);
        assert!((pairs["exalted->divine"] - 1.0 / 30.0).abs() < 0.01);
        assert!(!pairs.contains_key("divine->divine"));
        assert!(!pairs.contains_key("chaos->chaos"));

        // Non-positive rows are dropped.
        let with_zero = vec![
            Poe2ScoutReferenceCurrency {
                api_id: "divine".to_string(),
                relative_price: 0.0,
            },
            Poe2ScoutReferenceCurrency {
                api_id: "chaos".to_string(),
                relative_price: 3.0,
            },
        ];
        assert!(Poe2ScoutClient::build_snapshot_pairs(&with_zero).is_empty());
    }

    #[test]
    fn convert_rate_direct_reverse_triangular_and_aliases() {
        let refs = vec![
            Poe2ScoutReferenceCurrency {
                api_id: "exalted".to_string(),
                relative_price: 1.0,
            },
            Poe2ScoutReferenceCurrency {
                api_id: "chaos".to_string(),
                relative_price: 3.0,
            },
            Poe2ScoutReferenceCurrency {
                api_id: "divine".to_string(),
                relative_price: 30.0,
            },
        ];
        let pairs = Poe2ScoutClient::build_snapshot_pairs(&refs);
        let client = Poe2ScoutClient::new(test_cache());

        assert_eq!(client.convert_chaos(10.0, "chaos", &pairs), Some(10.0));
        assert!((client.convert_chaos(1.0, "Divine Orb", &pairs).unwrap() - 10.0).abs() < 0.01);
        assert!((client.convert_chaos(2.0, "exalted", &pairs).unwrap() - 2.0 / 3.0).abs() < 0.01);

        // Reverse pair only.
        let reverse = HashMap::from([("chaos->divine".to_string(), 5.0)]);
        assert!((client.convert_chaos(1.0, "divine", &reverse).unwrap() - 0.2).abs() < 1e-9);

        // Normalized aliases.
        let alch = HashMap::from([("alch->chaos".to_string(), 0.25)]);
        assert_eq!(
            client.convert_chaos(4.0, "Orb of Alchemy", &alch),
            Some(1.0)
        );
        assert!(client.convert_chaos(1.0, "unknown", &pairs).is_none());
    }

    #[test]
    fn cached_snapshot_exchange_and_triangular_rate() {
        let cache = test_cache();
        let pairs = HashMap::from([
            ("divine->chaos".to_string(), 10.0),
            ("chaos->exalted".to_string(), 3.0),
        ]);
        cache.set("poe2scout:snapshot:Standard", &pairs, ttl::CURRENCY_RATES);
        let client = Poe2ScoutClient::new(cache);

        assert!((client.chaos_equivalent(1.0, "divine", "Standard").unwrap() - 10.0).abs() < 1e-9);
        assert_eq!(client.chaos_equivalent(5.0, "Chaos Orb", "Standard"), Some(5.0));
        // Triangular via chaos: divine->chaos (10) * chaos->exalted (3).
        assert!(
            (client
                .exchange_rate("divine", "exalted", "Standard")
                .unwrap()
                - 30.0)
                .abs()
                < 1e-9
        );
    }

    #[test]
    fn cached_endpoints_use_swift_cache_keys() {
        let cache = test_cache();
        cache.set(
            "poe2scout:leagues",
            &vec!["Standard".to_string()],
            ttl::TRADE_DATA,
        );
        let items: Vec<Poe2ScoutItem> = serde_json::from_str(ITEMS_JSON).unwrap();
        cache.set("poe2scout:items:Standard", &items, ttl::TRADE_DATA);
        let currencies = vec![
            Poe2ScoutCurrency {
                api_id: "divine".to_string(),
                text: "Divine Orb".to_string(),
            },
            Poe2ScoutCurrency {
                api_id: "chaos".to_string(),
                text: "Chaos Orb".to_string(),
            },
        ];
        cache.set("poe2scout:currencies:Standard", &currencies, ttl::TRADE_DATA);
        let points = vec![Poe2ScoutPricePoint {
            price: 0.088,
            time: 1_798_287_038.0,
            quantity: Some(2),
        }];
        cache.set(
            "poe2scout:history:Standard:42:divine:48",
            &points,
            ttl::CURRENCY_RATES,
        );
        let client = Poe2ScoutClient::new(cache);

        assert_eq!(client.get_leagues(), vec!["Standard".to_string()]);
        assert_eq!(client.get_items("Standard").unwrap(), items);
        let loaded = client.get_currencies("Standard");
        assert_eq!(
            loaded
                .iter()
                .map(|c| c.api_id.as_str())
                .collect::<Vec<_>>(),
            ["chaos", "divine"]
        );
        assert_eq!(
            client
                .get_price_history(42, "Standard", "divine", 48)
                .unwrap(),
            points
        );
    }

    #[test]
    fn concurrent_snapshot_fetches_share_one_request() {
        let client = Arc::new(Poe2ScoutClient::new(test_cache()));
        let calls = Arc::new(AtomicUsize::new(0));
        let gate = Arc::new((Mutex::new(false), Condvar::new()));

        let leader_client = Arc::clone(&client);
        let leader_calls = Arc::clone(&calls);
        let leader_gate = Arc::clone(&gate);
        let leader = std::thread::spawn(move || {
            let fetch = |_: &str| {
                leader_calls.fetch_add(1, Ordering::SeqCst);
                let (lock, condvar) = &*leader_gate;
                let mut released = lock.lock().unwrap();
                while !*released {
                    released = condvar.wait(released).unwrap();
                }
                Some(HashMap::from([("divine->chaos".to_string(), 10.0)]))
            };
            leader_client.fetch_snapshot_with("Standard", &fetch)
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        while calls.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "leader never entered fetch");
            std::thread::sleep(Duration::from_millis(2));
        }

        let follower_calls = Arc::new(AtomicUsize::new(0));
        let follower_client = Arc::clone(&client);
        let follower_calls_for_thread = Arc::clone(&follower_calls);
        let follower = std::thread::spawn(move || {
            let fetch = move |_: &str| {
                follower_calls_for_thread.fetch_add(1, Ordering::SeqCst);
                Some(HashMap::new())
            };
            follower_client.fetch_snapshot_with("Standard", &fetch)
        });

        // Let the follower attach to the in-flight request before releasing the leader.
        std::thread::sleep(Duration::from_millis(50));
        {
            let (lock, condvar) = &*gate;
            *lock.lock().unwrap() = true;
            condvar.notify_all();
        }

        let leader_result = leader.join().unwrap();
        let follower_result = follower.join().unwrap();
        let expected = Some(HashMap::from([("divine->chaos".to_string(), 10.0)]));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(follower_calls.load(Ordering::SeqCst), 0);
        assert_eq!(leader_result, expected);
        assert_eq!(follower_result, expected);
    }

    #[test]
    fn snapshot_failure_backs_off_then_retries() {
        let client = Poe2ScoutClient::new(test_cache());
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch = |_: &str| {
            calls.fetch_add(1, Ordering::SeqCst);
            None
        };

        assert_eq!(client.fetch_snapshot_with("Standard", &fetch), None);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(client
            .snapshot_state
            .lock()
            .unwrap()
            .failure_until
            .contains_key("Standard"));

        // Within the backoff window the network is not hit again.
        assert_eq!(client.fetch_snapshot_with("Standard", &fetch), None);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Once the backoff expires, a retry happens.
        client
            .snapshot_state
            .lock()
            .unwrap()
            .failure_until
            .clear();
        assert_eq!(client.fetch_snapshot_with("Standard", &fetch), None);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
}
