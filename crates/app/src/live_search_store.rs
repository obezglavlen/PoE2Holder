//! Live-search configs, entries, persistence and query rebuilding
//! (port of `Services/LiveSearchStore.swift`).
//!
//! Persistence uses a Rust-native JSON shape with a `version: 2` field:
//! `{"version": 2, "configs": [{"trade": {...}}, {"item": {...}}]}`.
//! Swift's Codable wrote enum payloads under `_0` (`{"trade": {"_0": {...}}}`);
//! loading unwraps that shape so existing files are preserved.
//! Loading is tolerant per entry: valid configs load, bad/incompatible ones are
//! logged and dropped; missing files are quiet; corrupt files load empty.
//!
//! `LiveSearchStore::with_hooks` is the injected-closure constructor (Swift's
//! test init); `new` wires the same closures to `TradeClient` and `PriceEstimator`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use poe2holder_core::{
    ModMatch, ParsedItem, PseudoConverter, Rarity, StatCondition, StatEntry, ValueRange,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::base_stats::{compact_number, BaseStatFilter, BaseStatFilters};
use crate::live_search::{LiveSearchManager, SessionProvider};
use crate::logger::log;
use crate::paths::{app_support_dir, atomic_write};
use crate::price_estimator::{
    ItemSearchPlanResult, PriceError, PriceEstimator, PriceMath, QueryMode,
};
use crate::trade::{
    FetchedListing, ItemTypeGroup, TradeClient, TradeError, TradeFilterGroupDef, TradeSearchResult,
};
use crate::trade_query::RangeFilter;
use crate::trade_tab_query::{
    parse_number, ItemNameResolver, TradeFilterBuilder, TradeFilterInputState, TradeFilterValue,
    TradeStatRow, TradeTabQuery,
};

// MARK: - Configs

/// Everything needed to rebuild a Trade tab query for a Live Search entry and import it back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeSearchConfig {
    pub league: String,
    pub status: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, rename = "type")]
    pub r#type: Option<String>,
    pub name_input: String,
    pub filter_states: HashMap<String, TradeFilterInputState>,
    pub stat_rows: Vec<TradeStatRow>,
    pub stat_mode: String,
    pub stat_count_min: String,
    pub rarity: Rarity,
}

impl TradeSearchConfig {
    /// Stat rows that have a selected modifier.
    pub fn modifier_rows(&self) -> Vec<&TradeStatRow> {
        self.stat_rows
            .iter()
            .filter(|row| row.stat.is_some())
            .collect()
    }

    pub fn display_title(&self) -> String {
        if let Some(name) = &self.name {
            if !name.is_empty() {
                return name.clone();
            }
        }
        if let Some(r#type) = &self.r#type {
            if !r#type.is_empty() {
                return r#type.clone();
            }
        }
        let trimmed = self.name_input.trim();
        if trimmed.is_empty() {
            "Custom search".to_string()
        } else {
            trimmed.to_string()
        }
    }

    /// Item card stand-in for this search (name/type/rarity only, no roll data).
    pub fn display_item(&self) -> ParsedItem {
        let title = self.display_title();
        let base_type = match (&self.name, &self.r#type) {
            (Some(_), Some(r#type)) => r#type.clone(),
            _ => title.clone(),
        };
        let mut item = ParsedItem::new(self.rarity, title, base_type);
        item.identified = true;
        item
    }

    /// Build the same query the Trade tab sends, using dynamic filter definitions from `/data/filters`.
    pub fn build_query(
        &self,
        filter_groups: &[TradeFilterGroupDef],
        seller_account: Option<&str>,
        status_override: Option<&str>,
    ) -> TradeTabQuery {
        let mut filters: BTreeMap<String, BTreeMap<String, TradeFilterValue>> = BTreeMap::new();
        for group in filter_groups.iter().filter(|group| group.id != "status_filters") {
            let mut values: BTreeMap<String, TradeFilterValue> = BTreeMap::new();
            for def in &group.filters {
                let key = format!("{}.{}", group.id, def.id);
                if let Some(state) = self.filter_states.get(&key) {
                    if let Some(value) = TradeFilterBuilder::value(def, state) {
                        values.insert(def.id.clone(), value);
                    }
                }
            }
            if !values.is_empty() {
                filters.insert(group.id.clone(), values);
            }
        }
        if let Some(seller) = seller_account.map(str::trim).filter(|seller| !seller.is_empty()) {
            let trade_filters = filters.entry("trade_filters".to_string()).or_default();
            trade_filters.insert(
                "account".to_string(),
                TradeFilterValue {
                    input: Some(seller.to_string()),
                    ..Default::default()
                },
            );
        }
        TradeTabQuery::build(
            status_override.unwrap_or(&self.status),
            self.name.as_deref(),
            self.r#type.as_deref(),
            &self.stat_rows,
            &self.stat_mode,
            &self.stat_count_min,
            &filters,
        )
    }

    /// Human-readable min/max summary for a modifier row ("min 50", "max 80", "50–80", "any").
    pub fn range_summary(min: &str, max: &str) -> String {
        let lo = min.trim();
        let hi = max.trim();
        match (lo.is_empty(), hi.is_empty()) {
            (true, true) => "any".to_string(),
            (false, true) => format!("min {lo}"),
            (true, false) => format!("max {hi}"),
            (false, false) => format!("{lo}–{hi}"),
        }
    }

    /// Card rarity for a typed item name/type: uniques by resolved name, currency by group, else normal.
    pub fn display_rarity(input: &str, groups: &[ItemTypeGroup]) -> Rarity {
        let Some((name, _)) = ItemNameResolver::resolve(input, groups) else {
            return Rarity::Normal;
        };
        if name.is_some() {
            return Rarity::Unique;
        }
        let query = input.trim().to_lowercase();
        for group in groups {
            let is_currency = group.id.to_lowercase().contains("currency")
                || group.label.to_lowercase().contains("currency");
            if !is_currency {
                continue;
            }
            let matched = group.entries.iter().any(|entry| {
                entry.text.as_deref().map(str::to_lowercase) == Some(query.clone())
                    || entry.r#type.as_deref().map(str::to_lowercase) == Some(query.clone())
                    || entry.name.as_deref().map(str::to_lowercase) == Some(query.clone())
            });
            if matched {
                return Rarity::Currency;
            }
        }
        Rarity::Normal
    }
}

/// Price Check plan for an item-based live search: item, selected mods, base stat ranges and league.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemSearchConfig {
    pub item: ParsedItem,
    pub selected_mod_indices: HashSet<usize>,
    pub base_stats: BaseStatFilters,
    pub league: String,
}

/// One read-only base stat range row shown on a Live Search card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveStatSummary {
    pub label: String,
    pub range: String,
}

/// Query behind a Live Search tab entry: a Trade tab query config or a Price Check item plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LiveSearchConfig {
    Trade(TradeSearchConfig),
    Item(ItemSearchConfig),
}

impl LiveSearchConfig {
    pub fn league(&self) -> &str {
        match self {
            LiveSearchConfig::Trade(config) => &config.league,
            LiveSearchConfig::Item(config) => &config.league,
        }
    }

    pub fn display_item(&self) -> ParsedItem {
        match self {
            LiveSearchConfig::Trade(config) => config.display_item(),
            LiveSearchConfig::Item(config) => config.item.clone(),
        }
    }

    pub fn display_title(&self) -> String {
        match self {
            LiveSearchConfig::Trade(config) => config.display_title(),
            LiveSearchConfig::Item(config) => {
                let name = config.item.name.trim();
                if !name.is_empty() {
                    return name.to_string();
                }
                let base = config.item.base_type.trim();
                if base.is_empty() {
                    "Item search".to_string()
                } else {
                    base.to_string()
                }
            }
        }
    }

    /// `/data/filters` equipment filter labels, in definition order.
    pub const EQUIPMENT_FILTER_LABELS: [(&'static str, &'static str); 15] = [
        ("damage", "Damage"),
        ("aps", "Attacks per Second"),
        ("crit", "Critical Chance"),
        ("dps", "Damage per Second"),
        ("pdps", "Physical DPS"),
        ("edps", "Elemental DPS"),
        ("reload_time", "Reload Time"),
        ("ar", "Armour"),
        ("ev", "Evasion"),
        ("es", "Energy Shield"),
        ("ward", "Runic Ward"),
        ("block", "Block"),
        ("spirit", "Spirit"),
        ("rune_sockets", "Augmentable Sockets"),
        ("total_augment_sockets", "Total Augment Sockets"),
    ];

    /// Selected/changed base stat bounds from either config; empty when none were set or ignored.
    pub fn base_stat_rows(&self) -> Vec<LiveStatSummary> {
        match self {
            LiveSearchConfig::Item(config) => {
                if !requires_mod_selection(&config.item) {
                    return Vec::new();
                }
                let fields: [(&str, &Option<RangeFilter>); 11] = [
                    (BaseStatFilter::LABELS[0], &config.base_stats.dps),
                    (BaseStatFilter::LABELS[1], &config.base_stats.pdps),
                    (BaseStatFilter::LABELS[2], &config.base_stats.edps),
                    (BaseStatFilter::LABELS[3], &config.base_stats.ar),
                    (BaseStatFilter::LABELS[4], &config.base_stats.ev),
                    (BaseStatFilter::LABELS[5], &config.base_stats.es),
                    (BaseStatFilter::LABELS[6], &config.base_stats.crit),
                    (BaseStatFilter::LABELS[7], &config.base_stats.aps),
                    (BaseStatFilter::LABELS[8], &config.base_stats.ward),
                    (BaseStatFilter::LABELS[9], &config.base_stats.block),
                    (BaseStatFilter::LABELS[10], &config.base_stats.spirit),
                ];
                fields
                    .into_iter()
                    .flat_map(|(label, range)| {
                        bound_rows(
                            label,
                            range.as_ref().and_then(|range| range.min),
                            range.as_ref().and_then(|range| range.max),
                        )
                    })
                    .collect()
            }
            LiveSearchConfig::Trade(config) => {
                let prefix = "equipment_filters.";
                let known: HashSet<String> = Self::EQUIPMENT_FILTER_LABELS
                    .iter()
                    .map(|(key, _)| format!("{prefix}{key}"))
                    .collect();
                let mut ordered: Vec<(String, String)> = Self::EQUIPMENT_FILTER_LABELS
                    .iter()
                    .filter(|(key, _)| config.filter_states.contains_key(&format!("{prefix}{key}")))
                    .map(|(key, label)| (key.to_string(), label.to_string()))
                    .collect();
                let mut extras: Vec<String> = config
                    .filter_states
                    .keys()
                    .filter(|key| key.starts_with(prefix) && !known.contains(*key))
                    .map(|key| key[prefix.len()..].to_string())
                    .collect();
                extras.sort();
                for id in extras {
                    let label = humanized_stat_label(&id);
                    ordered.push((id, label));
                }
                ordered
                    .into_iter()
                    .flat_map(|(id, label)| {
                        let Some(state) = config.filter_states.get(&format!("{prefix}{id}")) else {
                            return Vec::new();
                        };
                        bound_rows(
                            &label,
                            parse_number(&state.min),
                            parse_number(&state.max),
                        )
                    })
                    .collect()
            }
        }
    }
}

/// One summary row per valid bound ("<Label> Min: <value>" / "<Label> Max: <value>").
fn bound_rows(label: &str, min: Option<f64>, max: Option<f64>) -> Vec<LiveStatSummary> {
    let mut rows = Vec::new();
    if let Some(min) = min.filter(|value| value.is_finite()) {
        rows.push(LiveStatSummary {
            label: label.to_string(),
            range: format!("Min: {}", compact_number(min)),
        });
    }
    if let Some(max) = max.filter(|value| value.is_finite()) {
        rows.push(LiveStatSummary {
            label: label.to_string(),
            range: format!("Max: {}", compact_number(max)),
        });
    }
    rows
}

fn humanized_stat_label(id: &str) -> String {
    let text = id
        .split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    if text.is_empty() {
        id.to_string()
    } else {
        text
    }
}

/// True when the item needs at least one toggled mod for a mod-based search.
pub fn requires_mod_selection(item: &ParsedItem) -> bool {
    matches!(item.rarity, Rarity::Rare | Rarity::Magic | Rarity::Waystone)
}

// MARK: - Item plan → Trade config

/// Pure mapping of a Price Check item plan result into a Trade tab query config.
pub fn make_item_trade_config(
    item: &ParsedItem,
    base_stats: &BaseStatFilters,
    matched: &[ModMatch],
    query_mode: QueryMode,
    stats: &[StatEntry],
    league: &str,
) -> TradeSearchConfig {
    let available: HashSet<String> = stats.iter().map(|entry| entry.id.clone()).collect();
    let conversion = PseudoConverter::convert_for_item(matched, Some(&available), item);
    let mut explicit: Vec<StatCondition> = Vec::new();
    for (index, mod_match) in matched.iter().enumerate() {
        if conversion.consumed_indices.contains(&index) || mod_match.result.confidence < 0.5 {
            continue;
        }
        let value = PriceMath::padded_range(&mod_match.r#mod.values).map(|(min, max)| ValueRange {
            min: Some(min),
            max: Some(max),
        });
        explicit.push(StatCondition {
            id: mod_match.result.stat_id.clone(),
            option: None,
            value,
            disabled: false,
        });
    }
    let enabled: Vec<StatCondition> = conversion
        .pseudo_filters
        .iter()
        .chain(explicit.iter())
        .filter(|condition| !condition.disabled)
        .cloned()
        .collect();
    let stat_rows: Vec<TradeStatRow> = enabled
        .iter()
        .map(|condition| {
            let matched_text = matched
                .iter()
                .find(|mod_match| mod_match.result.stat_id == condition.id)
                .map(|mod_match| mod_match.result.text.clone());
            let stat = stats
                .iter()
                .find(|entry| entry.id == condition.id)
                .cloned()
                .unwrap_or_else(|| {
                    StatEntry::new(
                        condition.id.clone(),
                        matched_text.unwrap_or_else(|| condition.id.clone()),
                        None,
                    )
                });
            let min = condition
                .value
                .as_ref()
                .and_then(|value| value.min)
                .map(compact_number)
                .unwrap_or_default();
            let max = condition
                .value
                .as_ref()
                .and_then(|value| value.max)
                .map(compact_number)
                .unwrap_or_default();
            TradeStatRow::new(Some(stat), min, max)
        })
        .collect();
    let relaxed = query_mode == QueryMode::Relaxed;

    let mut filter_states: HashMap<String, TradeFilterInputState> = HashMap::new();
    let set_range = |filter_states: &mut HashMap<String, TradeFilterInputState>,
                     key: &str,
                     range: &Option<RangeFilter>| {
        if let Some(range) = range {
            filter_states.insert(
                key.to_string(),
                TradeFilterInputState {
                    option: None,
                    min: range.min.map(compact_number).unwrap_or_default(),
                    max: range.max.map(compact_number).unwrap_or_default(),
                    input: String::new(),
                },
            );
        }
    };
    let add_equipment_filters = |filter_states: &mut HashMap<String, TradeFilterInputState>| {
        set_range(filter_states, "equipment_filters.dps", &base_stats.dps);
        set_range(filter_states, "equipment_filters.pdps", &base_stats.pdps);
        set_range(filter_states, "equipment_filters.edps", &base_stats.edps);
        set_range(filter_states, "equipment_filters.ar", &base_stats.ar);
        set_range(filter_states, "equipment_filters.ev", &base_stats.ev);
        set_range(filter_states, "equipment_filters.es", &base_stats.es);
        set_range(filter_states, "equipment_filters.crit", &base_stats.crit);
        set_range(filter_states, "equipment_filters.aps", &base_stats.aps);
        set_range(filter_states, "equipment_filters.ward", &base_stats.ward);
        set_range(filter_states, "equipment_filters.block", &base_stats.block);
        set_range(filter_states, "equipment_filters.spirit", &base_stats.spirit);
    };
    let add_item_level = |filter_states: &mut HashMap<String, TradeFilterInputState>| {
        if let Some(ilvl) = item.item_level {
            filter_states.insert(
                "type_filters.ilvl".to_string(),
                TradeFilterInputState {
                    option: None,
                    min: (ilvl - 5).max(0).to_string(),
                    max: (ilvl + 5).to_string(),
                    input: String::new(),
                },
            );
        }
    };

    let category = PriceEstimator::category_for_item_class(item.item_class.as_deref());
    let name: Option<String>;
    let r#type: Option<String>;
    let name_input: String;
    match item.rarity {
        Rarity::Unique => {
            name = Some(item.name.clone());
            r#type = Some(item.base_type.clone());
            name_input = item.name.clone();
            filter_states.insert(
                "type_filters.rarity".to_string(),
                TradeFilterInputState {
                    option: Some("unique".to_string()),
                    ..Default::default()
                },
            );
        }
        Rarity::Gem => {
            // Gems/currency are type-only: the trade API rejects their display names in `name`.
            name = None;
            r#type = Some(item.base_type.clone());
            name_input = item.name.clone();
            if let Some(level) = item.gem_level {
                let text = level.to_string();
                filter_states.insert(
                    "misc_filters.gem_level".to_string(),
                    TradeFilterInputState {
                        option: None,
                        min: text.clone(),
                        max: text,
                        input: String::new(),
                    },
                );
            }
            if item.corrupted {
                filter_states.insert(
                    "misc_filters.corrupted".to_string(),
                    TradeFilterInputState {
                        option: Some("true".to_string()),
                        ..Default::default()
                    },
                );
            }
        }
        Rarity::Currency => {
            name = None;
            r#type = Some(item.base_type.clone());
            name_input = item.name.clone();
        }
        Rarity::Waystone => {
            name = None;
            r#type = None;
            name_input = item.base_type.clone();
            if let Some(category) = &category {
                filter_states.insert(
                    "type_filters.category".to_string(),
                    TradeFilterInputState {
                        option: Some(category.clone()),
                        ..Default::default()
                    },
                );
            }
            add_item_level(&mut filter_states);
            if let Some(tier) = item.waystone_tier {
                let text = tier.to_string();
                filter_states.insert(
                    "map_filters.map_tier".to_string(),
                    TradeFilterInputState {
                        option: None,
                        min: text.clone(),
                        max: text,
                        input: String::new(),
                    },
                );
            }
            add_equipment_filters(&mut filter_states);
        }
        Rarity::Magic => {
            name = None;
            r#type = if category.is_none() {
                Some(item.base_type.clone())
            } else {
                None
            };
            name_input = item.base_type.clone();
            if let Some(category) = &category {
                filter_states.insert(
                    "type_filters.category".to_string(),
                    TradeFilterInputState {
                        option: Some(category.clone()),
                        ..Default::default()
                    },
                );
            }
            filter_states.insert(
                "type_filters.rarity".to_string(),
                TradeFilterInputState {
                    option: Some("magic".to_string()),
                    ..Default::default()
                },
            );
            add_item_level(&mut filter_states);
            add_equipment_filters(&mut filter_states);
        }
        _ => {
            // Rare (and normal fallback), mirroring PriceEstimator's default mod-search path.
            name = None;
            r#type = Some(item.base_type.clone());
            name_input = item.base_type.clone();
            if let Some(category) = &category {
                filter_states.insert(
                    "type_filters.category".to_string(),
                    TradeFilterInputState {
                        option: Some(category.clone()),
                        ..Default::default()
                    },
                );
            }
            filter_states.insert(
                "type_filters.rarity".to_string(),
                TradeFilterInputState {
                    option: Some("rare".to_string()),
                    ..Default::default()
                },
            );
            add_item_level(&mut filter_states);
            add_equipment_filters(&mut filter_states);
        }
    }

    TradeSearchConfig {
        league: league.to_string(),
        status: "any".to_string(),
        name,
        r#type,
        name_input,
        filter_states,
        stat_rows,
        stat_mode: if relaxed { "count" } else { "and" }.to_string(),
        stat_count_min: if relaxed {
            ((enabled.len() as i64 - 2).max(1)).to_string()
        } else {
            String::new()
        },
        rarity: item.rarity,
    }
}

// MARK: - Entry

/// One Live Search tab entry: its query config, live socket manager and search state.
pub struct LiveSearchEntry {
    pub id: Uuid,
    config: Mutex<LiveSearchConfig>,
    is_loading: AtomicBool,
    error_message: Mutex<Option<String>>,
    search_generation: AtomicU64,
    resolved_plan: Mutex<Option<ItemSearchPlanResult>>,
    pub manager: LiveSearchManager,
}

impl LiveSearchEntry {
    pub fn new(config: LiveSearchConfig, manager: LiveSearchManager) -> Self {
        Self {
            id: Uuid::new_v4(),
            config: Mutex::new(config),
            is_loading: AtomicBool::new(false),
            error_message: Mutex::new(None),
            search_generation: AtomicU64::new(0),
            resolved_plan: Mutex::new(None),
            manager,
        }
    }

    pub fn config(&self) -> LiveSearchConfig {
        self.config.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn is_loading(&self) -> bool {
        self.is_loading.load(Ordering::Relaxed)
    }

    pub fn error_message(&self) -> Option<String> {
        self.error_message
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn search_generation(&self) -> u64 {
        self.search_generation.load(Ordering::Relaxed)
    }

    /// Search-only plan for item entries, reused by Import to Trade and the listing Trade button.
    pub fn resolved_plan(&self) -> Option<ItemSearchPlanResult> {
        self.resolved_plan
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_config(&self, config: LiveSearchConfig) {
        *self.config.lock().unwrap_or_else(|e| e.into_inner()) = config;
    }

    fn set_is_loading(&self, value: bool) {
        self.is_loading.store(value, Ordering::Relaxed);
    }

    fn set_error_message(&self, message: Option<String>) {
        *self.error_message.lock().unwrap_or_else(|e| e.into_inner()) = message;
    }

    fn bump_generation(&self) -> u64 {
        self.search_generation.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn set_resolved_plan(&self, plan: Option<ItemSearchPlanResult>) {
        *self.resolved_plan.lock().unwrap_or_else(|e| e.into_inner()) = plan;
    }
}

// MARK: - Persistence

const PERSIST_VERSION: i64 = 2;

#[derive(Serialize)]
struct PersistedLiveSearches<'a> {
    version: i64,
    configs: &'a [LiveSearchConfig],
}

/// Top-level shape on read: `configs` stays as raw values so each entry can fail independently.
#[derive(Deserialize)]
struct PersistedFile {
    #[serde(default)]
    #[allow(dead_code)]
    version: i64,
    configs: Vec<Value>,
}

/// Swift's synthesized Codable encodes enum payloads under `_0`
/// (`{"trade": {"_0": {...}}}`); unwrap it to Rust's `{"trade": {...}}`.
fn unwrap_swift_enum_payload(mut value: Value) -> Value {
    if let Some(top) = value.as_object_mut() {
        for payload in top.values_mut() {
            if let Some(inner) = payload.as_object_mut() {
                if let Some(unwrapped) = inner.remove("_0") {
                    *payload = unwrapped;
                }
            }
        }
    }
    value
}

/// `<app_support>/Poe2Holder/live_searches.json`; saved in Application Support so Clear Cache keeps them.
pub fn live_searches_path() -> PathBuf {
    app_support_dir().join("live_searches.json")
}

// MARK: - Store hooks & store

pub type FilterGroupsFn =
    Arc<dyn Fn() -> Result<Vec<TradeFilterGroupDef>, TradeError> + Send + Sync>;
pub type SearchFn =
    Arc<dyn Fn(&str, &TradeTabQuery) -> Result<TradeSearchResult, TradeError> + Send + Sync>;
pub type StatsFn = Arc<dyn Fn() -> Result<Vec<StatEntry>, TradeError> + Send + Sync>;
pub type EstimateItemFn = Arc<
    dyn Fn(&ParsedItem, &str, &HashSet<usize>, &BaseStatFilters) -> Result<ItemSearchPlanResult, PriceError>
        + Send
        + Sync,
>;
pub type MakeManagerFn = Arc<dyn Fn() -> LiveSearchManager + Send + Sync>;
pub type StartLiveFn = Arc<dyn Fn(&LiveSearchEntry, &str) + Send + Sync>;

/// Injected dependencies (Swift's closure-based test initializer).
pub struct LiveSearchHooks {
    pub filter_groups: FilterGroupsFn,
    pub search: SearchFn,
    pub stats: StatsFn,
    pub estimate_item: EstimateItemFn,
    pub make_manager: MakeManagerFn,
    pub start_live: StartLiveFn,
}

impl LiveSearchHooks {
    pub fn new<FG, S, ST, MM, SL>(
        filter_groups: FG,
        search: S,
        stats: ST,
        make_manager: MM,
        start_live: SL,
    ) -> Self
    where
        FG: Fn() -> Result<Vec<TradeFilterGroupDef>, TradeError> + Send + Sync + 'static,
        S: Fn(&str, &TradeTabQuery) -> Result<TradeSearchResult, TradeError> + Send + Sync + 'static,
        ST: Fn() -> Result<Vec<StatEntry>, TradeError> + Send + Sync + 'static,
        MM: Fn() -> LiveSearchManager + Send + Sync + 'static,
        SL: Fn(&LiveSearchEntry, &str) + Send + Sync + 'static,
    {
        Self {
            filter_groups: Arc::new(filter_groups),
            search: Arc::new(search),
            stats: Arc::new(stats),
            // Matches Swift's default: `throw PriceError.notEnoughMods`.
            estimate_item: Arc::new(|_, _, _, _| Err(PriceError::NotEnoughMods)),
            make_manager: Arc::new(make_manager),
            start_live: Arc::new(start_live),
        }
    }

    pub fn with_estimate_item<E>(mut self, estimate_item: E) -> Self
    where
        E: Fn(
                &ParsedItem,
                &str,
                &HashSet<usize>,
                &BaseStatFilters,
            ) -> Result<ItemSearchPlanResult, PriceError>
            + Send
            + Sync
            + 'static,
    {
        self.estimate_item = Arc::new(estimate_item);
        self
    }
}

/// Owns all Live Search tab entries; one `LiveSearchManager` per entry keeps sockets independent.
pub struct LiveSearchStore {
    entries: Arc<Mutex<Vec<Arc<LiveSearchEntry>>>>,
    filter_groups: FilterGroupsFn,
    search: SearchFn,
    stats: StatsFn,
    estimate_item: EstimateItemFn,
    make_manager: MakeManagerFn,
    start_live: StartLiveFn,
    storage_url: Option<PathBuf>,
    save_lock: Mutex<()>,
    stats_cache: Mutex<Option<Vec<StatEntry>>>,
}

impl LiveSearchStore {
    pub fn default_storage_url() -> PathBuf {
        live_searches_path()
    }

    /// Production wiring: filter/search/stats/plan come from `TradeClient`/`PriceEstimator`,
    /// managers read the POESESSID through `session_provider` when started.
    pub fn new(
        trade_client: Arc<TradeClient>,
        price_estimator: Arc<PriceEstimator>,
        session_provider: SessionProvider,
    ) -> Self {
        let storage_url = Some(Self::default_storage_url());
        let hooks = LiveSearchHooks {
            filter_groups: {
                let client = Arc::clone(&trade_client);
                Arc::new(move || client.get_filter_groups())
            },
            search: {
                let client = Arc::clone(&trade_client);
                Arc::new(move |league, query| client.search(league, query))
            },
            stats: {
                let client = Arc::clone(&trade_client);
                Arc::new(move || client.get_stats())
            },
            estimate_item: {
                let estimator = Arc::clone(&price_estimator);
                Arc::new(move |item, league, selected, base_stats| {
                    estimator.plan_search(item, league, Some(selected), base_stats)
                })
            },
            make_manager: {
                let client = Arc::clone(&trade_client);
                let estimator = Arc::clone(&price_estimator);
                let session_provider = Arc::clone(&session_provider);
                Arc::new(move || {
                    LiveSearchManager::new(
                        Arc::clone(&client),
                        Arc::clone(&estimator),
                        Arc::clone(&session_provider),
                    )
                })
            },
            start_live: Arc::new(|entry, search_id| {
                let league = entry.config().league().to_string();
                entry.manager.start(search_id, &league);
            }),
        };
        let store = Self::from_hooks(hooks, storage_url);
        store.load_persisted();
        store
    }

    pub fn with_hooks(hooks: LiveSearchHooks, storage_url: Option<PathBuf>) -> Self {
        let store = Self::from_hooks(hooks, storage_url);
        store.load_persisted();
        store
    }

    fn from_hooks(hooks: LiveSearchHooks, storage_url: Option<PathBuf>) -> Self {
        Self {
            entries: Arc::new(Mutex::new(Vec::new())),
            filter_groups: hooks.filter_groups,
            search: hooks.search,
            stats: hooks.stats,
            estimate_item: hooks.estimate_item,
            make_manager: hooks.make_manager,
            start_live: hooks.start_live,
            storage_url,
            save_lock: Mutex::new(()),
            stats_cache: Mutex::new(None),
        }
    }

    pub fn entries(&self) -> Vec<Arc<LiveSearchEntry>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn entry(&self, entry_id: Uuid) -> Option<Arc<LiveSearchEntry>> {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|entry| entry.id == entry_id)
            .cloned()
    }

    /// Restore saved configs and resume watching each one. Missing file is quiet; corrupt or
    /// incompatible entries are logged and dropped.
    fn load_persisted(&self) {
        let Some(storage_url) = &self.storage_url else {
            return;
        };
        let data = match fs::read(storage_url) {
            Ok(data) => data,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => {
                log(&format!("Live searches load failed: {error}"));
                return;
            }
        };
        let file: PersistedFile = match serde_json::from_slice(&data) {
            Ok(file) => file,
            Err(error) => {
                log(&format!("Live searches load failed: {error}"));
                return;
            }
        };
        let mut configs = Vec::new();
        let mut dropped = 0usize;
        for value in file.configs {
            match serde_json::from_value::<LiveSearchConfig>(unwrap_swift_enum_payload(value)) {
                Ok(config) => configs.push(config),
                Err(_) => dropped += 1,
            }
        }
        if dropped > 0 {
            log(&format!(
                "Live searches load: dropped {dropped} incompatible config(s)"
            ));
        }
        for config in configs {
            let entry = Arc::new(LiveSearchEntry::new(config, (self.make_manager)()));
            self.entries
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(Arc::clone(&entry));
            // Non-blocking: marks the entry as loading and runs the network work on a thread.
            self.restart(&entry);
        }
    }

    /// Persist configs only (not search ids, results, plans or status).
    fn save(&self) {
        let Some(storage_url) = &self.storage_url else {
            return;
        };
        // Capture the snapshot under the same lock as the write so a delayed
        // save cannot overwrite a newer snapshot.
        let _save = self.save_lock.lock().unwrap_or_else(|e| e.into_inner());
        let configs: Vec<LiveSearchConfig> = self
            .entries()
            .iter()
            .map(|entry| entry.config())
            .collect();
        let payload = PersistedLiveSearches {
            version: PERSIST_VERSION,
            configs: &configs,
        };
        let data = match serde_json::to_vec(&payload) {
            Ok(data) => data,
            Err(error) => {
                log(&format!("Live searches save failed: {error}"));
                return;
            }
        };
        if let Err(error) = atomic_write(storage_url, &data) {
            log(&format!("Live searches save failed: {error}"));
        }
    }

    // MARK: - Mutations

    pub fn add(&self, config: TradeSearchConfig) {
        self.append(LiveSearchConfig::Trade(config), None, None);
    }

    /// Add a Price Check item plan; reuse `existing_search_id` and its resolved plan when available.
    pub fn add_item(
        &self,
        config: ItemSearchConfig,
        existing_search_id: Option<&str>,
        existing_plan: Option<ItemSearchPlanResult>,
    ) {
        self.append(LiveSearchConfig::Item(config), existing_search_id, existing_plan);
    }

    fn append(
        &self,
        config: LiveSearchConfig,
        existing_search_id: Option<&str>,
        existing_plan: Option<ItemSearchPlanResult>,
    ) {
        let entry = Arc::new(LiveSearchEntry::new(config, (self.make_manager)()));
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Arc::clone(&entry));
        match existing_search_id.filter(|search_id| !search_id.is_empty()) {
            Some(search_id) => {
                entry.set_resolved_plan(existing_plan);
                self.start_with_existing_search_id(&entry, search_id);
            }
            None => self.restart(&entry),
        }
        self.save();
    }

    fn start_with_existing_search_id(&self, entry: &Arc<LiveSearchEntry>, search_id: &str) {
        entry.bump_generation();
        entry.set_error_message(None);
        entry.set_is_loading(false);
        entry.manager.clear();
        (self.start_live)(entry, search_id);
    }

    pub fn update(&self, entry_id: Uuid, config: LiveSearchConfig) -> bool {
        let Some(entry) = self.entry(entry_id) else {
            return false;
        };
        entry.set_config(config);
        self.restart(&entry);
        self.save();
        true
    }

    pub fn update_trade(&self, entry_id: Uuid, config: TradeSearchConfig) -> bool {
        self.update(entry_id, LiveSearchConfig::Trade(config))
    }

    pub fn remove(&self, entry_id: Uuid) {
        let removed = {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            let index = entries.iter().position(|entry| entry.id == entry_id);
            index.map(|index| entries.remove(index))
        };
        if let Some(entry) = removed {
            entry.manager.clear();
            self.save();
        }
    }

    /// Stop sockets and clear cached sessions but keep entries and saved configs (used on quit
    /// and whenever the stored POESESSID is deleted/changed, so no stale cookie is reused).
    pub fn stop_all(&self) {
        for entry in self.entries() {
            // Invalidate any in-flight background restart so it can't start a socket afterwards.
            entry.bump_generation();
            entry.set_is_loading(false);
            entry.manager.clear();
        }
    }

    pub fn clear_all(&self) {
        self.stop_all();
        self.entries.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.save();
    }

    /// Stop the entry's socket, then search for a search id and start watching it.
    /// Returns immediately: the network work runs on a background thread and results are
    /// applied only if the entry still exists and its `search_generation` is unchanged.
    pub fn restart(&self, entry: &Arc<LiveSearchEntry>) {
        let generation = entry.bump_generation();
        entry.set_resolved_plan(None);
        entry.set_error_message(None);
        entry.set_is_loading(true);
        entry.manager.clear();

        let config = entry.config();
        let filter_groups = Arc::clone(&self.filter_groups);
        let search = Arc::clone(&self.search);
        let estimate_item = Arc::clone(&self.estimate_item);
        let start_live = Arc::clone(&self.start_live);
        let entries = Arc::clone(&self.entries);
        let entry_for_worker = Arc::clone(entry);
        let spawned = std::thread::Builder::new()
            .name("poe2holder-live-restart".to_string())
            .spawn(move || {
                let result: Result<(Option<String>, Option<ItemSearchPlanResult>), String> =
                    match &config {
                        LiveSearchConfig::Trade(trade_config) => (|| {
                            let groups = (filter_groups)().map_err(|error| error.to_string())?;
                            let query = trade_config.build_query(&groups, None, None);
                            let result = (search)(&trade_config.league, &query)
                                .map_err(|error| error.to_string())?;
                            Ok((Some(result.id), None))
                        })(),
                        LiveSearchConfig::Item(item_config) => (|| {
                            let plan = (estimate_item)(
                                &item_config.item,
                                &item_config.league,
                                &item_config.selected_mod_indices,
                                &item_config.base_stats,
                            )
                            .map_err(|error| error.to_string())?;
                            let search_id = plan.search_id.clone();
                            Ok((search_id, Some(plan)))
                        })(),
                    };

                let still_present = entries
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .iter()
                    .any(|current| current.id == entry_for_worker.id);
                if generation != entry_for_worker.search_generation() || !still_present {
                    return;
                }
                match result {
                    Ok((search_id, plan)) => {
                        if let Some(plan) = plan {
                            entry_for_worker.set_resolved_plan(Some(plan));
                        }
                        match search_id.filter(|search_id| !search_id.is_empty()) {
                            Some(search_id) => {
                                entry_for_worker.set_is_loading(false);
                                (start_live)(&entry_for_worker, &search_id);
                            }
                            None => {
                                entry_for_worker.set_is_loading(false);
                                entry_for_worker.set_error_message(Some(
                                    "Search did not return a live search id.".to_string(),
                                ));
                            }
                        }
                    }
                    Err(message) => {
                        entry_for_worker.set_is_loading(false);
                        entry_for_worker.set_error_message(Some(message));
                    }
                }
            });
        if let Err(error) = spawned {
            log(&format!("Live search restart failed to spawn: {error}"));
            entry.set_is_loading(false);
            entry.set_error_message(Some("Couldn't start search.".to_string()));
        }
    }

    // MARK: - Import & listing trade URLs

    /// Build the Trade tab query config for an entry (item entries re-run the price-check plan mapping).
    pub fn make_trade_import_config(
        &self,
        entry: &LiveSearchEntry,
    ) -> Result<TradeSearchConfig, String> {
        match entry.config() {
            LiveSearchConfig::Trade(config) => Ok(config),
            LiveSearchConfig::Item(config) => {
                let (matched, query_mode, stats) = if matches!(
                    config.item.rarity,
                    Rarity::Currency | Rarity::Gem | Rarity::Unique
                ) {
                    (Vec::new(), QueryMode::Exact, Vec::new())
                } else {
                    let generation = entry.search_generation();
                    let plan = if let Some(cached) = entry.resolved_plan() {
                        cached
                    } else {
                        let plan = (self.estimate_item)(
                            &config.item,
                            &config.league,
                            &config.selected_mod_indices,
                            &config.base_stats,
                        )
                        .map_err(|error| error.to_string())?;
                        if generation == entry.search_generation()
                            && self.entry(entry.id).is_some()
                        {
                            entry.set_resolved_plan(Some(plan.clone()));
                        }
                        plan
                    };
                    let stats = self.load_stats().map_err(|error| error.to_string())?;
                    (plan.matched, plan.query_mode, stats)
                };
                Ok(make_item_trade_config(
                    &config.item,
                    &config.base_stats,
                    &matched,
                    query_mode,
                    &stats,
                    &config.league,
                ))
            }
        }
    }

    /// Build a trade-site URL for one live listing: resolve an item entry's config, then search
    /// with its full query + seller.
    pub fn listing_trade_url(
        &self,
        entry: &LiveSearchEntry,
        listing: &FetchedListing,
    ) -> Result<String, String> {
        let config = match entry.config() {
            LiveSearchConfig::Trade(config) => config,
            LiveSearchConfig::Item(_) => self.make_trade_import_config(entry)?,
        };
        self.listing_trade_url_for_config(&config, listing)
    }

    /// Build a trade-site URL for one listing: full query config plus the seller account, any status.
    pub fn listing_trade_url_for_config(
        &self,
        config: &TradeSearchConfig,
        listing: &FetchedListing,
    ) -> Result<String, String> {
        let seller = listing
            .listing
            .account
            .as_ref()
            .and_then(|account| account.name.as_deref())
            .map(str::trim)
            .filter(|seller| !seller.is_empty())
            .ok_or_else(|| "Seller account name unavailable.".to_string())?;
        let groups = (self.filter_groups)().map_err(|error| error.to_string())?;
        let query = config.build_query(&groups, Some(seller), Some("any"));
        let result = (self.search)(&config.league, &query).map_err(|error| error.to_string())?;
        let search_id = result.id.trim();
        if search_id.is_empty() {
            return Err("Search did not return a search id.".to_string());
        }
        Ok(TradeClient::trade_search_url(&config.league, Some(search_id)))
    }

    /// Trade stats for the Edit Modifiers picker (cached after the first successful fetch).
    pub fn load_stats(&self) -> Result<Vec<StatEntry>, TradeError> {
        if let Some(cached) = self
            .stats_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return Ok(cached);
        }
        let fetched = (self.stats)()?;
        if !fetched.is_empty() {
            *self.stats_cache.lock().unwrap_or_else(|e| e.into_inner()) = Some(fetched.clone());
        }
        Ok(fetched)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::live_search::{LiveSearchStatus, SessionProvider, MISSING_SESSION_MESSAGE};
    use crate::scout::Poe2ScoutClient;
    use crate::trade::{
        FetchedItem, ListingAccount, ListingInfo, TradeFilterDef, TradeFilterInputDef,
        TradeFilterOption, TradeFilterOptionDef,
    };
    use poe2holder_core::{MatchResult, Mod, ModType};
    use zeroize::Zeroizing;

    // MARK: - Helpers

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir()
                .join(format!("Poe2HolderTests-{}", Uuid::new_v4()));
            let _ = fs::create_dir_all(&path);
            Self(path)
        }

        fn join(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn stat(id: &str, text: &str) -> StatEntry {
        StatEntry::new(id, text, Some("explicit"))
    }

    fn def(id: &str, min_max: Option<bool>, option: bool, input: bool) -> TradeFilterDef {
        TradeFilterDef {
            id: id.to_string(),
            text: None,
            full_span: None,
            min_max,
            input: input.then(|| TradeFilterInputDef {
                placeholder: Some(String::new()),
            }),
            option: option.then(|| TradeFilterOptionDef {
                options: vec![
                    TradeFilterOption {
                        id: None,
                        text: Some("Any".into()),
                    },
                    TradeFilterOption {
                        id: Some("unique".into()),
                        text: Some("Unique".into()),
                    },
                ],
            }),
        }
    }

    fn group(id: &str, label: &str, filters: Vec<TradeFilterDef>) -> TradeFilterGroupDef {
        TradeFilterGroupDef {
            id: id.to_string(),
            title: Some(label.to_string()),
            hidden: None,
            filters,
        }
    }

    fn state(option: Option<&str>, min: &str, max: &str, input: &str) -> TradeFilterInputState {
        TradeFilterInputState {
            option: option.map(str::to_string),
            min: min.to_string(),
            max: max.to_string(),
            input: input.to_string(),
        }
    }

    fn base_config() -> TradeSearchConfig {
        TradeSearchConfig {
            league: "Standard".to_string(),
            status: "online".to_string(),
            name: None,
            r#type: None,
            name_input: String::new(),
            filter_states: HashMap::new(),
            stat_rows: Vec::new(),
            stat_mode: "and".to_string(),
            stat_count_min: String::new(),
            rarity: Rarity::Normal,
        }
    }

    fn item(
        rarity: Rarity,
        name: &str,
        base_type: &str,
        item_class: Option<&str>,
    ) -> ParsedItem {
        let mut parsed = ParsedItem::new(rarity, name, base_type);
        parsed.item_class = item_class.map(str::to_string);
        parsed
    }

    fn mod_match(
        text: &str,
        stat_id: &str,
        confidence: f64,
        values: &[f64],
        stat_text: Option<&str>,
    ) -> ModMatch {
        ModMatch {
            index: 0,
            r#mod: Mod {
                text: text.to_string(),
                tier: None,
                roll_range: None,
                values: values.to_vec(),
            },
            result: MatchResult {
                stat_id: stat_id.to_string(),
                confidence,
                text: stat_text.unwrap_or(text).to_string(),
            },
            r#type: ModType::Explicit,
        }
    }

    fn plan(
        search_id: Option<&str>,
        matched: Vec<ModMatch>,
        query_mode: QueryMode,
    ) -> ItemSearchPlanResult {
        ItemSearchPlanResult {
            search_id: search_id.map(str::to_string),
            matched,
            query_mode,
        }
    }

    fn fetched_listing(id: &str, account_name: Option<&str>) -> FetchedListing {
        FetchedListing {
            id: id.to_string(),
            item: FetchedItem::default(),
            listing: ListingInfo {
                account: account_name.map(|name| ListingAccount {
                    name: Some(name.to_string()),
                    last_character_name: None,
                }),
                ..Default::default()
            },
        }
    }

    fn test_manager() -> LiveSearchManager {
        let dir = std::env::temp_dir().join(format!(
            "poe2holder-live-store-manager-{}",
            Uuid::new_v4()
        ));
        let trade = Arc::new(TradeClient::new(crate::cache::CacheStore::at(
            dir.join("trade"),
        )));
        let scout = Arc::new(Poe2ScoutClient::new(crate::cache::CacheStore::at(
            dir.join("scout"),
        )));
        let estimator = Arc::new(PriceEstimator::new(
            Arc::clone(&trade),
            scout,
            Arc::new(poe2holder_core::ModMatcher::new()),
        ));
        LiveSearchManager::new(trade, estimator, Arc::new(|| Ok(None)))
    }

    fn query_body(
        config: &TradeSearchConfig,
        groups: &[TradeFilterGroupDef],
        seller: Option<&str>,
        status: Option<&str>,
    ) -> Value {
        let query = config.build_query(groups, seller, status);
        let root = serde_json::to_value(&query).unwrap();
        root["query"].clone()
    }

    fn query_body_empty_groups(config: &TradeSearchConfig) -> Value {
        query_body(config, &[], None, None)
    }

    type Started = Arc<Mutex<Vec<String>>>;

    fn new_started() -> Started {
        Arc::new(Mutex::new(Vec::new()))
    }

    fn started_names(started: &Started) -> Vec<String> {
        started.lock().unwrap().clone()
    }

    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !condition() {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for background restart"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    // MARK: - Query building

    #[test]
    fn build_query_encodes_config_and_skips_status_filters() {
        let groups = vec![
            group(
                "status_filters",
                "Group",
                vec![def("status", None, true, false)],
            ),
            group(
                "type_filters",
                "Group",
                vec![
                    def("rarity", None, true, false),
                    def("ilvl", Some(true), false, false),
                ],
            ),
            group(
                "equipment_filters",
                "Group",
                vec![def("empty", Some(true), false, false)],
            ),
        ];
        let config = TradeSearchConfig {
            name: Some("Astramentis".into()),
            r#type: Some("Stellar Amulet".into()),
            name_input: "Astramentis".into(),
            filter_states: HashMap::from([
                ("status_filters.status".into(), state(Some("any"), "", "", "")),
                ("type_filters.rarity".into(), state(Some("unique"), "", "", "")),
                ("type_filters.ilvl".into(), state(None, "80", "", "")),
                ("equipment_filters.empty".into(), state(None, "   ", "", "")),
            ]),
            stat_rows: vec![
                TradeStatRow::new(Some(stat("explicit.stat_1", "+# to maximum Life")), "50".into(), String::new()),
                TradeStatRow::new(None, "10".into(), "20".into()),
                TradeStatRow::new(Some(stat("explicit.stat_2", "+# to Strength")), String::new(), "30".into()),
            ],
            stat_mode: "count".into(),
            stat_count_min: "2".into(),
            rarity: Rarity::Unique,
            ..base_config()
        };

        let body = query_body(&config, &groups, None, None);

        assert_eq!(body["status"]["option"], "online");
        assert_eq!(body["name"], "Astramentis");
        assert_eq!(body["type"], "Stellar Amulet");

        let stats = body["stats"].as_array().unwrap();
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0]["type"], "count");
        assert_eq!(stats[0]["value"]["min"], 2);
        let conditions = stats[0]["filters"].as_array().unwrap();
        assert_eq!(conditions.len(), 2);
        assert_eq!(conditions[0]["id"], "explicit.stat_1");
        assert_eq!(conditions[0]["value"]["min"], 50.0);
        assert_eq!(conditions[1]["id"], "explicit.stat_2");
        assert_eq!(conditions[1]["value"]["max"], 30.0);

        let filters = body["filters"].as_object().unwrap();
        assert!(!filters.contains_key("status_filters"));
        assert!(!filters.contains_key("equipment_filters"));
        let type_filters = &filters["type_filters"]["filters"];
        assert_eq!(type_filters["rarity"]["option"], "unique");
        assert_eq!(type_filters["ilvl"]["min"], 80.0);
    }

    #[test]
    fn build_query_omits_stats_and_filters_when_empty() {
        let config = TradeSearchConfig {
            r#type: Some("Gold Ring".into()),
            stat_rows: vec![TradeStatRow::new(None, "10".into(), String::new())],
            ..base_config()
        };
        let groups = vec![group(
            "type_filters",
            "Group",
            vec![def("rarity", None, true, false)],
        )];
        let body = query_body(&config, &groups, None, None);
        assert_eq!(body["type"], "Gold Ring");
        assert!(body.get("name").is_none());
        assert!(body.get("stats").is_none());
        assert!(body.get("filters").is_none());
    }

    #[test]
    fn build_query_injects_seller_account_and_status_override() {
        let groups = vec![
            group(
                "trade_filters",
                "Group",
                vec![
                    def("account", None, false, true),
                    def("indexed", None, true, false),
                ],
            ),
            group(
                "equipment_filters",
                "Group",
                vec![def("dps", Some(true), false, false)],
            ),
        ];
        let config = TradeSearchConfig {
            r#type: Some("Gold Ring".into()),
            filter_states: HashMap::from([
                (
                    "trade_filters.account".into(),
                    state(None, "", "", "Old#1111"),
                ),
                (
                    "trade_filters.indexed".into(),
                    state(Some("1day"), "", "", ""),
                ),
                (
                    "equipment_filters.dps".into(),
                    state(None, "100", "200", ""),
                ),
            ]),
            ..base_config()
        };

        let body = query_body(&config, &groups, Some(" Orkunke#0405 "), Some("any"));
        assert_eq!(body["status"]["option"], "any");
        let filters = &body["filters"];
        let trade_filters = &filters["trade_filters"]["filters"];
        assert_eq!(trade_filters["account"]["input"], "Orkunke#0405");
        assert_eq!(trade_filters["indexed"]["option"], "1day");
        let equip_filters = &filters["equipment_filters"]["filters"];
        assert_eq!(equip_filters["dps"]["min"], 100.0);
        assert_eq!(equip_filters["dps"]["max"], 200.0);

        let plain = query_body(&config, &groups, None, None);
        assert_eq!(plain["status"]["option"], "online");
        assert_eq!(
            plain["filters"]["trade_filters"]["filters"]["account"]["input"],
            "Old#1111"
        );

        let no_account = TradeSearchConfig {
            r#type: Some("Gold Ring".into()),
            ..base_config()
        };
        let empty = query_body(&no_account, &groups, Some("   "), None);
        assert!(empty.get("filters").is_none());
    }

    #[test]
    fn modifier_rows_keep_only_rows_with_stat() {
        let config = TradeSearchConfig {
            stat_rows: vec![
                TradeStatRow::new(Some(stat("a", "Stat A")), "5".into(), String::new()),
                TradeStatRow::new(None, "10".into(), String::new()),
                TradeStatRow::new(Some(stat("b", "Stat B")), String::new(), "9".into()),
            ],
            ..base_config()
        };
        let ids: Vec<&str> = config
            .modifier_rows()
            .iter()
            .map(|row| row.stat.as_ref().unwrap().id.as_str())
            .collect();
        assert_eq!(ids, vec!["a", "b"]);
    }

    // MARK: - Display

    #[test]
    fn display_item_and_title() {
        let unique = TradeSearchConfig {
            name: Some("Astramentis".into()),
            r#type: Some("Stellar Amulet".into()),
            name_input: "astramentis".into(),
            rarity: Rarity::Unique,
            ..base_config()
        };
        assert_eq!(unique.display_title(), "Astramentis");
        assert_eq!(unique.display_item().name, "Astramentis");
        assert_eq!(unique.display_item().base_type, "Stellar Amulet");
        assert_eq!(unique.display_item().rarity, Rarity::Unique);

        let currency = TradeSearchConfig {
            r#type: Some("Exalted Orb".into()),
            name_input: "Exalted Orb".into(),
            rarity: Rarity::Currency,
            ..base_config()
        };
        assert_eq!(currency.display_title(), "Exalted Orb");
        assert_eq!(currency.display_item().name, "Exalted Orb");
        assert_eq!(currency.display_item().base_type, "Exalted Orb");
        assert_eq!(currency.display_item().rarity, Rarity::Currency);

        let typed = TradeSearchConfig {
            name_input: "  Gold Ring  ".into(),
            ..base_config()
        };
        assert_eq!(typed.display_title(), "Gold Ring");
        assert_eq!(typed.display_item().name, "Gold Ring");
        assert_eq!(typed.display_item().base_type, "Gold Ring");

        let empty = TradeSearchConfig {
            name_input: "   ".into(),
            ..base_config()
        };
        assert_eq!(empty.display_title(), "Custom search");
        assert_eq!(empty.display_item().name, "Custom search");
        assert_eq!(empty.display_item().base_type, "Custom search");
    }

    #[test]
    fn range_summary_formats_bounds() {
        assert_eq!(TradeSearchConfig::range_summary("", ""), "any");
        assert_eq!(TradeSearchConfig::range_summary(" 50 ", ""), "min 50");
        assert_eq!(TradeSearchConfig::range_summary("", " 80 "), "max 80");
        assert_eq!(TradeSearchConfig::range_summary("50", "80"), "50–80");
    }

    #[test]
    fn base_stat_rows_for_item_config() {
        let base_stats = BaseStatFilters {
            dps: Some(RangeFilter {
                min: Some(100.0),
                max: Some(200.0),
            }),
            pdps: Some(RangeFilter {
                min: Some(300.0),
                max: None,
            }),
            ar: Some(RangeFilter {
                min: Some(500.0),
                max: None,
            }),
            ..Default::default()
        };
        let config = LiveSearchConfig::Item(ItemSearchConfig {
            item: item(Rarity::Rare, "Doom Loop", "Gold Ring", None),
            selected_mod_indices: HashSet::new(),
            base_stats: base_stats.clone(),
            league: "Standard".into(),
        });
        assert_eq!(
            config.base_stat_rows(),
            vec![
                LiveStatSummary {
                    label: "DPS".into(),
                    range: "Min: 100".into(),
                },
                LiveStatSummary {
                    label: "DPS".into(),
                    range: "Max: 200".into(),
                },
                LiveStatSummary {
                    label: "pDPS".into(),
                    range: "Min: 300".into(),
                },
                LiveStatSummary {
                    label: "Armour".into(),
                    range: "Min: 500".into(),
                },
            ]
        );

        let empty = LiveSearchConfig::Item(ItemSearchConfig {
            item: item(Rarity::Rare, "Doom Loop", "Gold Ring", None),
            selected_mod_indices: HashSet::new(),
            base_stats: BaseStatFilters::default(),
            league: "Standard".into(),
        });
        assert!(empty.base_stat_rows().is_empty());

        let unique_with_base_stats = LiveSearchConfig::Item(ItemSearchConfig {
            item: item(Rarity::Unique, "Astramentis", "Stellar Amulet", Some("amulets")),
            selected_mod_indices: HashSet::new(),
            base_stats,
            league: "Standard".into(),
        });
        assert!(unique_with_base_stats.base_stat_rows().is_empty());
    }

    #[test]
    fn base_stat_rows_for_trade_config() {
        let config = LiveSearchConfig::Trade(TradeSearchConfig {
            filter_states: HashMap::from([
                (
                    "equipment_filters.dps".into(),
                    state(None, "100", "200", ""),
                ),
                ("equipment_filters.es".into(), state(None, "500", "", "")),
                (
                    "equipment_filters.ar".into(),
                    state(None, "   ", "", ""),
                ),
                (
                    "type_filters.rarity".into(),
                    state(Some("unique"), "", "", ""),
                ),
            ]),
            ..base_config()
        });
        assert_eq!(
            config.base_stat_rows(),
            vec![
                LiveStatSummary {
                    label: "Damage per Second".into(),
                    range: "Min: 100".into(),
                },
                LiveStatSummary {
                    label: "Damage per Second".into(),
                    range: "Max: 200".into(),
                },
                LiveStatSummary {
                    label: "Energy Shield".into(),
                    range: "Min: 500".into(),
                },
            ]
        );
        assert!(LiveSearchConfig::Trade(base_config()).base_stat_rows().is_empty());
    }

    #[test]
    fn base_stat_rows_for_trade_config_skips_invalid_ranges() {
        let config = LiveSearchConfig::Trade(TradeSearchConfig {
            filter_states: HashMap::from([
                (
                    "equipment_filters.dps".into(),
                    state(None, "abc", "def", ""),
                ),
                (
                    "equipment_filters.pdps".into(),
                    state(None, "NaN", "", ""),
                ),
                (
                    "equipment_filters.ar".into(),
                    state(None, "500", "abc", ""),
                ),
                (
                    "equipment_filters.es".into(),
                    state(None, "inf", "", ""),
                ),
                (
                    "equipment_filters.ev".into(),
                    state(None, "100.5", "200", ""),
                ),
            ]),
            ..base_config()
        });
        assert_eq!(
            config.base_stat_rows(),
            vec![
                LiveStatSummary {
                    label: "Armour".into(),
                    range: "Min: 500".into(),
                },
                LiveStatSummary {
                    label: "Evasion".into(),
                    range: "Min: 100.5".into(),
                },
                LiveStatSummary {
                    label: "Evasion".into(),
                    range: "Max: 200".into(),
                },
            ]
        );
    }

    #[test]
    fn base_stat_rows_for_trade_config_includes_all_equipment_stats() {
        let config = LiveSearchConfig::Trade(TradeSearchConfig {
            filter_states: HashMap::from([
                (
                    "equipment_filters.total_augment_sockets".into(),
                    state(None, "2", "", ""),
                ),
                (
                    "equipment_filters.pdps".into(),
                    state(None, "300", "", ""),
                ),
                (
                    "equipment_filters.crit".into(),
                    state(None, "25", "", ""),
                ),
                (
                    "equipment_filters.aps".into(),
                    state(None, "1.5", "", ""),
                ),
                (
                    "equipment_filters.damage".into(),
                    state(None, "10", "20", ""),
                ),
                (
                    "equipment_filters.ward".into(),
                    state(None, "50", "", ""),
                ),
                (
                    "equipment_filters.spirit".into(),
                    state(None, "", "100", ""),
                ),
                (
                    "equipment_filters.rune_sockets".into(),
                    state(None, "1", "", ""),
                ),
                (
                    "equipment_filters.custom_stat".into(),
                    state(None, "7", "", ""),
                ),
                (
                    "equipment_filters.aaa_unknown".into(),
                    state(None, "", "9", ""),
                ),
            ]),
            ..base_config()
        });
        assert_eq!(
            config.base_stat_rows(),
            vec![
                LiveStatSummary { label: "Damage".into(), range: "Min: 10".into() },
                LiveStatSummary { label: "Damage".into(), range: "Max: 20".into() },
                LiveStatSummary { label: "Attacks per Second".into(), range: "Min: 1.5".into() },
                LiveStatSummary { label: "Critical Chance".into(), range: "Min: 25".into() },
                LiveStatSummary { label: "Physical DPS".into(), range: "Min: 300".into() },
                LiveStatSummary { label: "Runic Ward".into(), range: "Min: 50".into() },
                LiveStatSummary { label: "Spirit".into(), range: "Max: 100".into() },
                LiveStatSummary { label: "Augmentable Sockets".into(), range: "Min: 1".into() },
                LiveStatSummary { label: "Total Augment Sockets".into(), range: "Min: 2".into() },
                LiveStatSummary { label: "Aaa Unknown".into(), range: "Max: 9".into() },
                LiveStatSummary { label: "Custom Stat".into(), range: "Min: 7".into() },
            ]
        );
    }

    #[test]
    fn base_stat_rows_for_item_config_normalized_labels_and_empty() {
        let base_stats = BaseStatFilters {
            pdps: Some(RangeFilter {
                min: Some(300.0),
                max: Some(500.0),
            }),
            edps: Some(RangeFilter {
                min: None,
                max: Some(150.0),
            }),
            ev: Some(RangeFilter {
                min: Some(200.0),
                max: None,
            }),
            es: Some(RangeFilter {
                min: Some(50.0),
                max: Some(50.0),
            }),
            crit: Some(RangeFilter {
                min: Some(5.0),
                max: None,
            }),
            aps: Some(RangeFilter {
                min: Some(1.2),
                max: None,
            }),
            ward: Some(RangeFilter {
                min: Some(40.0),
                max: None,
            }),
            block: Some(RangeFilter {
                min: Some(20.0),
                max: None,
            }),
            spirit: Some(RangeFilter {
                min: Some(100.0),
                max: None,
            }),
            ..Default::default()
        };
        let config = LiveSearchConfig::Item(ItemSearchConfig {
            item: item(Rarity::Rare, "Doom Loop", "Gold Ring", None),
            selected_mod_indices: HashSet::new(),
            base_stats,
            league: "Standard".into(),
        });
        assert_eq!(
            config.base_stat_rows(),
            vec![
                LiveStatSummary { label: "pDPS".into(), range: "Min: 300".into() },
                LiveStatSummary { label: "pDPS".into(), range: "Max: 500".into() },
                LiveStatSummary { label: "eDPS".into(), range: "Max: 150".into() },
                LiveStatSummary { label: "Evasion".into(), range: "Min: 200".into() },
                LiveStatSummary { label: "ES".into(), range: "Min: 50".into() },
                LiveStatSummary { label: "ES".into(), range: "Max: 50".into() },
                LiveStatSummary { label: "Crit".into(), range: "Min: 5".into() },
                LiveStatSummary { label: "APS".into(), range: "Min: 1.2".into() },
                LiveStatSummary { label: "Ward".into(), range: "Min: 40".into() },
                LiveStatSummary { label: "Block".into(), range: "Min: 20".into() },
                LiveStatSummary { label: "Spirit".into(), range: "Min: 100".into() },
            ]
        );
        let no_stats = LiveSearchConfig::Trade(TradeSearchConfig {
            filter_states: HashMap::from([(
                "equipment_filters.pdps".into(),
                state(None, "  ", "", ""),
            )]),
            ..base_config()
        });
        assert!(no_stats.base_stat_rows().is_empty());
    }

    #[test]
    fn display_rarity_resolves_unique_currency_and_normal() {
        let groups = vec![
            ItemTypeGroup {
                id: "currency".into(),
                label: "Currency".into(),
                entries: vec![crate::trade::ItemTypeEntry {
                    r#type: Some("Exalted Orb".into()),
                    text: Some("Exalted Orb".into()),
                    name: None,
                }],
            },
            ItemTypeGroup {
                id: "unique_accessories".into(),
                label: "Uniques".into(),
                entries: vec![crate::trade::ItemTypeEntry {
                    r#type: Some("Stellar Amulet".into()),
                    text: Some("Astramentis Stellar Amulet".into()),
                    name: Some("Astramentis".into()),
                }],
            },
            ItemTypeGroup {
                id: "weapon".into(),
                label: "Weapons".into(),
                entries: vec![crate::trade::ItemTypeEntry {
                    r#type: Some("Quarterstaff".into()),
                    text: Some("Quarterstaff".into()),
                    name: None,
                }],
            },
        ];
        assert_eq!(
            TradeSearchConfig::display_rarity("Exalted Orb", &groups),
            Rarity::Currency
        );
        assert_eq!(
            TradeSearchConfig::display_rarity("exalted orb", &groups),
            Rarity::Currency
        );
        assert_eq!(
            TradeSearchConfig::display_rarity("Astramentis", &groups),
            Rarity::Unique
        );
        assert_eq!(
            TradeSearchConfig::display_rarity("Astramentis Stellar Amulet", &groups),
            Rarity::Unique
        );
        assert_eq!(
            TradeSearchConfig::display_rarity("Quarterstaff", &groups),
            Rarity::Normal
        );
        assert_eq!(
            TradeSearchConfig::display_rarity("Not an item", &groups),
            Rarity::Normal
        );
        assert_eq!(
            TradeSearchConfig::display_rarity("", &groups),
            Rarity::Normal
        );
    }

    // MARK: - Lifecycle

    fn started_store(
        search_ids: Arc<Mutex<Vec<String>>>,
        started: Started,
    ) -> LiveSearchStore {
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            move |_: &str, _: &TradeTabQuery| {
                let mut ids = search_ids.lock().unwrap();
                ids.push(String::new());
                let next = ids.len();
                Ok(TradeSearchResult {
                    id: format!("search-{next}"),
                    total: 0,
                    result: Vec::new(),
                })
            },
            || Ok(Vec::new()),
            test_manager,
            move |_: &LiveSearchEntry, search_id: &str| {
                started.lock().unwrap().push(search_id.to_string());
            },
        );
        LiveSearchStore::with_hooks(hooks, None)
    }

    #[test]
    fn update_ignores_stale_search_result() {
        let search_ids = Arc::new(Mutex::new(Vec::new()));
        let started = new_started();
        let store = started_store(search_ids, started.clone());

        store.add(TradeSearchConfig {
            name: Some("Old".into()),
            ..base_config()
        });
        wait_until(|| started_names(&started) == vec!["search-1"]);
        let entry = store.entries()[0].clone();

        let new_config = TradeSearchConfig {
            name: Some("New".into()),
            ..base_config()
        };
        store.update_trade(entry.id, new_config.clone());

        wait_until(|| started_names(&started) == vec!["search-1", "search-2"]);
        wait_until(|| !entry.is_loading());
        assert_eq!(entry.config(), LiveSearchConfig::Trade(new_config));
        assert_eq!(entry.error_message(), None);
        assert_eq!(entry.search_generation(), 2);
    }

    #[test]
    fn remove_during_pending_search_clears_manager_and_ignores_late_result() {
        let search_ids = Arc::new(Mutex::new(Vec::new()));
        let started = new_started();
        let store = started_store(search_ids, started.clone());

        store.add(TradeSearchConfig {
            name: Some("Item".into()),
            ..base_config()
        });
        let entry = store.entries()[0].clone();
        // An in-progress/errored socket state must be cleared on removal.
        entry.manager.start("", "Standard");
        assert_ne!(entry.manager.status(), LiveSearchStatus::Idle);

        store.remove(entry.id);
        assert!(store.entries().is_empty());
        assert_eq!(entry.manager.status(), LiveSearchStatus::Idle);
        assert_eq!(entry.manager.search_id(), None);
    }

    #[test]
    fn clear_all_removes_entries_and_clears_managers() {
        let search_ids = Arc::new(Mutex::new(Vec::new()));
        let started = new_started();
        let store = started_store(search_ids, started.clone());

        store.add(TradeSearchConfig {
            name: Some("A".into()),
            ..base_config()
        });
        store.add(TradeSearchConfig {
            name: Some("B".into()),
            ..base_config()
        });
        let entries = store.entries();
        assert_eq!(entries.len(), 2);
        for entry in &entries {
            entry.manager.start("", "Standard");
        }

        store.clear_all();
        assert!(store.entries().is_empty());
        for entry in &entries {
            assert_eq!(entry.manager.status(), LiveSearchStatus::Idle);
            assert_eq!(entry.manager.search_id(), None);
        }
    }

    #[test]
    fn successful_restart_runs_search_and_starts_live_with_new_search_id() {
        let search_ids = Arc::new(Mutex::new(Vec::new()));
        let started = new_started();
        let store = started_store(search_ids, started.clone());

        store.add(TradeSearchConfig {
            name: Some("A".into()),
            ..base_config()
        });
        wait_until(|| started_names(&started) == vec!["search-1"]);
        let entry = store.entries()[0].clone();
        wait_until(|| !entry.is_loading());
        assert_eq!(entry.error_message(), None);
        assert_eq!(entry.manager.search_id(), None);

        store.restart(&entry);
        wait_until(|| started_names(&started) == vec!["search-1", "search-2"]);
        wait_until(|| !entry.is_loading());
        assert_eq!(entry.error_message(), None);
        assert_eq!(entry.manager.status(), LiveSearchStatus::Idle);
        assert_eq!(entry.manager.search_id(), None);
    }

    // MARK: - Item-based live searches

    #[test]
    fn add_item_with_existing_search_id_starts_live_without_estimating() {
        let started = new_started();
        let estimates = Arc::new(AtomicUsize::new(0));
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            |_: &str, _: &TradeTabQuery| {
                Err(TradeError::NetworkError("should not search".into()))
            },
            || Ok(Vec::new()),
            test_manager,
            {
                let started = started.clone();
                move |_: &LiveSearchEntry, search_id: &str| {
                    started.lock().unwrap().push(search_id.to_string());
                }
            },
        )
        .with_estimate_item({
            let estimates = estimates.clone();
            move |_, _, _, _| {
                estimates.fetch_add(1, Ordering::SeqCst);
                Err(PriceError::NotEnoughMods)
            }
        });
        let store = LiveSearchStore::with_hooks(hooks, None);
        let config = ItemSearchConfig {
            item: item(Rarity::Rare, "Doom Loop", "Gold Ring", Some("rings")),
            selected_mod_indices: HashSet::from([0]),
            base_stats: BaseStatFilters::default(),
            league: "Standard".into(),
        };
        store.add_item(config.clone(), Some("search-existing"), None);

        let entry = store.entries()[0].clone();
        assert_eq!(entry.config(), LiveSearchConfig::Item(config));
        assert_eq!(started_names(&started), vec!["search-existing"]);
        assert_eq!(estimates.load(Ordering::SeqCst), 0);
        assert!(!entry.is_loading());
        assert_eq!(entry.error_message(), None);
    }

    #[test]
    fn add_item_without_search_id_estimates_and_starts_live() {
        let started = new_started();
        let received: Arc<Mutex<Option<(ParsedItem, String, HashSet<usize>, BaseStatFilters)>>> =
            Arc::new(Mutex::new(None));
        let config = ItemSearchConfig {
            item: item(Rarity::Rare, "Doom Loop", "Gold Ring", Some("rings")),
            selected_mod_indices: HashSet::from([0]),
            base_stats: BaseStatFilters::default(),
            league: "Standard".into(),
        };
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            |_: &str, _: &TradeTabQuery| {
                Err(TradeError::NetworkError("should not search".into()))
            },
            || Ok(Vec::new()),
            test_manager,
            {
                let started = started.clone();
                move |_: &LiveSearchEntry, search_id: &str| {
                    started.lock().unwrap().push(search_id.to_string());
                }
            },
        )
        .with_estimate_item({
            let received = received.clone();
            move |item, league, indices, base_stats| {
                *received.lock().unwrap() = Some((
                    item.clone(),
                    league.to_string(),
                    indices.clone(),
                    base_stats.clone(),
                ));
                Ok(plan(Some("search-fresh"), Vec::new(), QueryMode::Exact))
            }
        });
        let store = LiveSearchStore::with_hooks(hooks, None);
        store.add_item(config.clone(), None, None);

        let entry = store.entries()[0].clone();
        wait_until(|| !entry.is_loading());
        let received = received.lock().unwrap().clone().unwrap();
        assert_eq!(received.0, config.item);
        assert_eq!(received.1, "Standard");
        assert_eq!(received.2, HashSet::from([0]));
        assert_eq!(received.3, BaseStatFilters::default());
        assert_eq!(started_names(&started), vec!["search-fresh"]);
        assert_eq!(
            entry.resolved_plan().unwrap().search_id.as_deref(),
            Some("search-fresh")
        );
        assert!(!entry.is_loading());
        assert_eq!(entry.error_message(), None);
    }

    #[test]
    fn update_item_mods_reestimates_and_ignores_stale_result() {
        let started = new_started();
        let calls = Arc::new(AtomicUsize::new(0));
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            |_: &str, _: &TradeTabQuery| {
                Err(TradeError::NetworkError("should not search".into()))
            },
            || Ok(Vec::new()),
            test_manager,
            {
                let started = started.clone();
                move |_: &LiveSearchEntry, search_id: &str| {
                    started.lock().unwrap().push(search_id.to_string());
                }
            },
        )
        .with_estimate_item({
            let calls = calls.clone();
            move |_, _, _, _| {
                let next = calls.fetch_add(1, Ordering::SeqCst) + 1;
                Ok(plan(
                    Some(&format!("search-{next}")),
                    Vec::new(),
                    QueryMode::Similar,
                ))
            }
        });
        let store = LiveSearchStore::with_hooks(hooks, None);
        let base_item = item(Rarity::Rare, "Doom Loop", "Gold Ring", Some("rings"));
        let first = ItemSearchConfig {
            item: base_item.clone(),
            selected_mod_indices: HashSet::from([0]),
            base_stats: BaseStatFilters::default(),
            league: "Standard".into(),
        };
        store.add_item(first, None, None);
        wait_until(|| calls.load(Ordering::SeqCst) == 1);
        let entry = store.entries()[0].clone();
        wait_until(|| !entry.is_loading());

        let updated = ItemSearchConfig {
            item: base_item,
            selected_mod_indices: HashSet::from([0, 1]),
            base_stats: BaseStatFilters::default(),
            league: "Standard".into(),
        };
        store.update(entry.id, LiveSearchConfig::Item(updated.clone()));
        wait_until(|| calls.load(Ordering::SeqCst) == 2);
        wait_until(|| started_names(&started) == vec!["search-1", "search-2"]);
        wait_until(|| !entry.is_loading());

        assert_eq!(entry.config(), LiveSearchConfig::Item(updated));
        assert_eq!(entry.error_message(), None);
    }

    #[test]
    fn item_estimate_failure_sets_error_message() {
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            |_: &str, _: &TradeTabQuery| {
                Err(TradeError::NetworkError("should not search".into()))
            },
            || Ok(Vec::new()),
            test_manager,
            |_: &LiveSearchEntry, _: &str| {},
        )
        .with_estimate_item(|_, _, _, _| Err(PriceError::NotEnoughMods));
        let store = LiveSearchStore::with_hooks(hooks, None);
        store.add_item(
            ItemSearchConfig {
                item: item(Rarity::Rare, "Doom Loop", "Gold Ring", Some("rings")),
                selected_mod_indices: HashSet::from([0]),
                base_stats: BaseStatFilters::default(),
                league: "Standard".into(),
            },
            None,
            None,
        );
        let entry = store.entries()[0].clone();
        wait_until(|| !entry.is_loading());
        assert_eq!(entry.error_message().as_deref(), Some("No mods to search"));
    }

    #[test]
    fn item_plan_without_search_id_sets_error() {
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            |_: &str, _: &TradeTabQuery| {
                Err(TradeError::NetworkError("should not search".into()))
            },
            || Ok(Vec::new()),
            test_manager,
            |_: &LiveSearchEntry, _: &str| {},
        )
        .with_estimate_item(|_, _, _, _| Ok(plan(None, Vec::new(), QueryMode::Exact)));
        let store = LiveSearchStore::with_hooks(hooks, None);
        store.add_item(
            ItemSearchConfig {
                item: item(Rarity::Rare, "Doom Loop", "Gold Ring", Some("rings")),
                selected_mod_indices: HashSet::from([0]),
                base_stats: BaseStatFilters::default(),
                league: "Standard".into(),
            },
            None,
            None,
        );
        let entry = store.entries()[0].clone();
        wait_until(|| !entry.is_loading());
        assert_eq!(
            entry.error_message().as_deref(),
            Some("Search did not return a live search id.")
        );
    }

    // MARK: - Import config mapping

    #[test]
    fn make_item_trade_config_unique() {
        let unique = item(Rarity::Unique, "Astramentis", "Stellar Amulet", Some("amulets"));
        let config = make_item_trade_config(
            &unique,
            &BaseStatFilters::default(),
            &[],
            QueryMode::Exact,
            &[],
            "Standard",
        );
        assert_eq!(config.league, "Standard");
        assert_eq!(config.status, "any");
        assert_eq!(config.name.as_deref(), Some("Astramentis"));
        assert_eq!(config.r#type.as_deref(), Some("Stellar Amulet"));
        assert_eq!(config.name_input, "Astramentis");
        assert_eq!(config.rarity, Rarity::Unique);
        assert_eq!(
            config.filter_states,
            HashMap::from([(
                "type_filters.rarity".to_string(),
                state(Some("unique"), "", "", "")
            )])
        );
        assert!(config.stat_rows.is_empty());
        assert_eq!(config.stat_mode, "and");
        assert_eq!(config.stat_count_min, "");
    }

    #[test]
    fn make_item_trade_config_gem_and_currency() {
        let mut gem = item(Rarity::Gem, "Spark", "Spark", Some("Skill Gems"));
        gem.gem_level = Some(20);
        gem.corrupted = true;
        let gem_config = make_item_trade_config(
            &gem,
            &BaseStatFilters::default(),
            &[],
            QueryMode::Exact,
            &[],
            "Standard",
        );
        assert_eq!(gem_config.name, None);
        assert_eq!(gem_config.r#type.as_deref(), Some("Spark"));
        assert_eq!(gem_config.name_input, "Spark");
        assert_eq!(
            gem_config.filter_states["misc_filters.gem_level"].min,
            "20"
        );
        assert_eq!(
            gem_config.filter_states["misc_filters.gem_level"].max,
            "20"
        );
        assert_eq!(
            gem_config.filter_states["misc_filters.corrupted"]
                .option
                .as_deref(),
            Some("true")
        );
        let gem_body = query_body_empty_groups(&gem_config);
        assert!(gem_body.get("name").is_none());
        assert_eq!(gem_body["type"], "Spark");

        let currency = item(
            Rarity::Currency,
            "Divine Orb",
            "Divine Orb",
            Some("Stackable Currency"),
        );
        let currency_config = make_item_trade_config(
            &currency,
            &BaseStatFilters::default(),
            &[],
            QueryMode::Exact,
            &[],
            "Standard",
        );
        assert_eq!(currency_config.name, None);
        assert_eq!(currency_config.r#type.as_deref(), Some("Divine Orb"));
        assert_eq!(currency_config.name_input, "Divine Orb");
        assert!(currency_config.filter_states.is_empty());
        let currency_body = query_body_empty_groups(&currency_config);
        assert!(currency_body.get("name").is_none());
        assert_eq!(currency_body["type"], "Divine Orb");
    }

    #[test]
    fn make_item_trade_config_rare_maps_pseudo_explicit_and_base_stats() {
        let mut rare = item(Rarity::Rare, "Doom Loop", "Gold Ring", Some("rings"));
        rare.item_level = Some(80);
        let stats = [
            stat("pseudo.pseudo_total_life", "+# to maximum Life"),
            stat("explicit.stat_accuracy", "+# to Accuracy Rating"),
            stat("explicit.stat_fire_res", "+#% to Fire Resistance"),
        ];
        let matched = [
            mod_match(
                "+50 to maximum Life",
                "explicit.stat_life",
                1.0,
                &[50.0],
                Some("+# to maximum Life"),
            ),
            mod_match(
                "+100 to Accuracy Rating",
                "explicit.stat_accuracy",
                1.0,
                &[100.0],
                Some("+# to Accuracy Rating"),
            ),
            mod_match(
                "+10% to Fire Resistance",
                "explicit.stat_fire_res",
                0.3,
                &[10.0],
                None,
            ),
        ];
        let base_stats = BaseStatFilters {
            dps: Some(RangeFilter {
                min: Some(100.0),
                max: Some(200.0),
            }),
            ar: Some(RangeFilter {
                min: Some(50.0),
                max: None,
            }),
            ..Default::default()
        };
        let config = make_item_trade_config(
            &rare,
            &base_stats,
            &matched,
            QueryMode::Similar,
            &stats,
            "Hardcore",
        );

        assert_eq!(config.name, None);
        assert_eq!(config.r#type.as_deref(), Some("Gold Ring"));
        assert_eq!(config.name_input, "Gold Ring");
        assert_eq!(config.rarity, Rarity::Rare);
        assert_eq!(config.stat_mode, "and");
        assert_eq!(config.stat_count_min, "");
        let row_ids: Vec<&str> = config
            .stat_rows
            .iter()
            .map(|row| row.stat.as_ref().unwrap().id.as_str())
            .collect();
        assert_eq!(
            row_ids,
            vec!["pseudo.pseudo_total_life", "explicit.stat_accuracy"]
        );
        assert_eq!(
            config.stat_rows[0].stat.as_ref().unwrap().text,
            "+# to maximum Life"
        );
        assert_eq!(config.stat_rows[0].min, "45");
        assert_eq!(config.stat_rows[0].max, "60");
        assert_eq!(
            config.stat_rows[1].stat.as_ref().unwrap().text,
            "+# to Accuracy Rating"
        );
        assert_eq!(config.stat_rows[1].min, "80");
        assert_eq!(config.stat_rows[1].max, "120");
        assert_eq!(
            config.filter_states["type_filters.category"]
                .option
                .as_deref(),
            Some("accessory.ring")
        );
        assert_eq!(
            config.filter_states["type_filters.rarity"]
                .option
                .as_deref(),
            Some("rare")
        );
        assert_eq!(config.filter_states["type_filters.ilvl"].min, "75");
        assert_eq!(config.filter_states["type_filters.ilvl"].max, "85");
        assert_eq!(config.filter_states["equipment_filters.dps"].min, "100");
        assert_eq!(config.filter_states["equipment_filters.dps"].max, "200");
        assert_eq!(config.filter_states["equipment_filters.ar"].min, "50");
        assert_eq!(config.filter_states["equipment_filters.ar"].max, "");
        assert!(!config.filter_states.contains_key("equipment_filters.pdps"));
    }

    #[test]
    fn item_trade_config_includes_implicit_in_pseudo_ranges() {
        let mut ring = item(Rarity::Rare, "Test", "Topaz Ring", Some("Rings"));
        ring.implicit_mods.push(poe2holder_core::Mod {
            text: "+24% to Lightning Resistance".into(),
            tier: None,
            roll_range: None,
            values: vec![24.0],
        });
        let matched = [mod_match(
            "+14% to all Elemental Resistances",
            "explicit.all_res",
            1.0,
            &[14.0],
            Some("+#% to all Elemental Resistances"),
        )];
        let stats = [stat(
            "pseudo.pseudo_total_lightning_resistance",
            "+#% total to Lightning Resistance",
        )];
        let config = make_item_trade_config(
            &ring,
            &BaseStatFilters::default(),
            &matched,
            QueryMode::Similar,
            &stats,
            "Standard",
        );
        assert_eq!(config.stat_rows.len(), 1);
        assert_eq!(config.stat_rows[0].min, "34");
        assert_eq!(config.stat_rows[0].max, "46");
    }

    #[test]
    fn item_trade_config_includes_unselected_explicit_in_pseudo_ranges() {
        let mut ring = item(Rarity::Rare, "Test", "Ring", Some("Rings"));
        let matched = [mod_match(
            "+14% to all Elemental Resistances",
            "explicit.all_res",
            1.0,
            &[14.0],
            Some("+#% to all Elemental Resistances"),
        )];
        ring.explicit_mods.push(matched[0].r#mod.clone());
        ring.explicit_mods.push(poe2holder_core::Mod {
            text: "+30% to Cold Resistance".into(),
            tier: None,
            roll_range: None,
            values: vec![30.0],
        });
        let stats = [stat(
            "pseudo.pseudo_total_elemental_resistance",
            "+#% total Elemental Resistance",
        )];
        let config = make_item_trade_config(
            &ring,
            &BaseStatFilters::default(),
            &matched,
            QueryMode::Similar,
            &stats,
            "Standard",
        );
        assert_eq!(config.stat_rows.len(), 1);
        assert_eq!(config.stat_rows[0].min, "64");
        assert_eq!(config.stat_rows[0].max, "87");
    }

    #[test]
    fn item_trade_config_uses_increased_energy_shield_pseudo() {
        let mut amulet = item(Rarity::Rare, "Test", "Amber Amulet", Some("Amulets"));
        let matched = [mod_match(
            "60% increased maximum Energy Shield",
            "explicit.stat_2482852589",
            1.0,
            &[60.0],
            Some("#% increased maximum Energy Shield"),
        )];
        amulet.explicit_mods.push(matched[0].r#mod.clone());
        let stats = [stat(
            "pseudo.pseudo_increased_energy_shield",
            "#% total increased maximum Energy Shield",
        )];
        let config = make_item_trade_config(
            &amulet,
            &BaseStatFilters::default(),
            &matched,
            QueryMode::Similar,
            &stats,
            "Standard",
        );
        assert_eq!(config.stat_rows.len(), 1);
        assert_eq!(
            config.stat_rows[0].stat.as_ref().unwrap().id,
            "pseudo.pseudo_increased_energy_shield"
        );
        assert_eq!(
            (
                config.stat_rows[0].min.as_str(),
                config.stat_rows[0].max.as_str()
            ),
            ("54", "72")
        );
    }

    #[test]
    fn make_item_trade_config_waystone_relaxed_maps_tier_category_and_count_min() {
        let mut waystone = item(
            Rarity::Waystone,
            "Waystone (Tier 15)",
            "Waystone (Tier 15)",
            Some("waystones"),
        );
        waystone.item_level = Some(79);
        waystone.waystone_tier = Some(15);
        let stats = [
            stat("pseudo.pseudo_total_life", "+# to maximum Life"),
            stat("explicit.stat_1", "Mod One"),
            stat("explicit.stat_2", "Mod Two"),
            stat("explicit.stat_3", "Mod Three"),
        ];
        let matched = [
            mod_match(
                "+50 to maximum Life",
                "explicit.stat_life",
                1.0,
                &[50.0],
                None,
            ),
            mod_match("Mod One 1", "explicit.stat_1", 1.0, &[1.0], Some("Mod One")),
            mod_match("Mod Two 2", "explicit.stat_2", 1.0, &[2.0], Some("Mod Two")),
            mod_match(
                "Mod Three 3",
                "explicit.stat_3",
                1.0,
                &[3.0],
                Some("Mod Three"),
            ),
        ];
        let config = make_item_trade_config(
            &waystone,
            &BaseStatFilters::default(),
            &matched,
            QueryMode::Relaxed,
            &stats,
            "Standard",
        );

        assert_eq!(config.name, None);
        assert_eq!(config.r#type, None);
        assert_eq!(config.name_input, "Waystone (Tier 15)");
        assert_eq!(config.rarity, Rarity::Waystone);
        assert_eq!(config.stat_rows.len(), 4);
        assert_eq!(config.stat_mode, "count");
        assert_eq!(config.stat_count_min, "2");
        assert_eq!(
            config.filter_states["type_filters.category"]
                .option
                .as_deref(),
            Some("map.waystone")
        );
        assert_eq!(config.filter_states["type_filters.ilvl"].min, "74");
        assert_eq!(config.filter_states["type_filters.ilvl"].max, "84");
        assert_eq!(config.filter_states["map_filters.map_tier"].min, "15");
        assert_eq!(config.filter_states["map_filters.map_tier"].max, "15");
        assert!(!config.filter_states.contains_key("type_filters.rarity"));
    }

    #[test]
    fn make_trade_import_config_exact_items_skip_estimate_and_stats() {
        let estimates = Arc::new(AtomicUsize::new(0));
        let stat_calls = Arc::new(AtomicUsize::new(0));
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            |_: &str, _: &TradeTabQuery| {
                Err(TradeError::NetworkError("should not search".into()))
            },
            {
                let stat_calls = stat_calls.clone();
                move || {
                    stat_calls.fetch_add(1, Ordering::SeqCst);
                    Ok(Vec::new())
                }
            },
            test_manager,
            |_: &LiveSearchEntry, _: &str| {},
        )
        .with_estimate_item({
            let estimates = estimates.clone();
            move |_, _, _, _| {
                estimates.fetch_add(1, Ordering::SeqCst);
                Err(PriceError::NotEnoughMods)
            }
        });
        let store = LiveSearchStore::with_hooks(hooks, None);
        let unique = item(Rarity::Unique, "Astramentis", "Stellar Amulet", Some("amulets"));
        let entry = LiveSearchEntry::new(
            LiveSearchConfig::Item(ItemSearchConfig {
                item: unique,
                selected_mod_indices: HashSet::new(),
                base_stats: BaseStatFilters::default(),
                league: "Standard".into(),
            }),
            test_manager(),
        );

        let config = store.make_trade_import_config(&entry).unwrap();
        assert_eq!(config.name.as_deref(), Some("Astramentis"));
        assert_eq!(config.r#type.as_deref(), Some("Stellar Amulet"));
        assert_eq!(config.stat_mode, "and");
        assert!(config.stat_rows.is_empty());
        assert_eq!(estimates.load(Ordering::SeqCst), 0);
        assert_eq!(stat_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn make_trade_import_config_caches_plan_from_restart() {
        let estimates = Arc::new(AtomicUsize::new(0));
        let stat_list = vec![stat("explicit.stat_1", "Mod One")];
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            |_: &str, _: &TradeTabQuery| {
                Ok(TradeSearchResult {
                    id: "abc".into(),
                    total: 0,
                    result: Vec::new(),
                })
            },
            move || Ok(stat_list.clone()),
            test_manager,
            |_: &LiveSearchEntry, _: &str| {},
        )
        .with_estimate_item({
            let estimates = estimates.clone();
            move |_, _, _, _| {
                estimates.fetch_add(1, Ordering::SeqCst);
                Ok(plan(
                    Some("search-fresh"),
                    vec![mod_match(
                        "Mod One 1",
                        "explicit.stat_1",
                        1.0,
                        &[1.0],
                        Some("Mod One"),
                    )],
                    QueryMode::Relaxed,
                ))
            }
        });
        let store = LiveSearchStore::with_hooks(hooks, None);
        let mut parsed = item(Rarity::Rare, "Doom Loop", "Gold Ring", Some("rings"));
        parsed.item_level = Some(80);
        store.add_item(
            ItemSearchConfig {
                item: parsed,
                selected_mod_indices: HashSet::from([0]),
                base_stats: BaseStatFilters::default(),
                league: "Standard".into(),
            },
            None,
            None,
        );
        let entry = store.entries()[0].clone();
        wait_until(|| entry.resolved_plan().is_some());
        wait_until(|| !entry.is_loading());

        let config = store.make_trade_import_config(&entry).unwrap();
        assert_eq!(estimates.load(Ordering::SeqCst), 1);
        assert_eq!(config.stat_mode, "count");
        assert_eq!(config.stat_count_min, "1");
    }

    // MARK: - Listing trade URL

    #[test]
    fn listing_trade_url_uses_seller_any_status_and_trade_site_url() {
        let groups = vec![
            group(
                "trade_filters",
                "Group",
                vec![def("account", None, false, true)],
            ),
            group(
                "equipment_filters",
                "Group",
                vec![def("dps", Some(true), false, false)],
            ),
        ];
        let groups_for_store = groups.clone();
        let captured: Arc<Mutex<Option<(String, TradeTabQuery)>>> = Arc::new(Mutex::new(None));
        let hooks = LiveSearchHooks::new(
            move || Ok(groups_for_store.clone()),
            {
                let captured = captured.clone();
                move |league: &str, query: &TradeTabQuery| {
                    *captured.lock().unwrap() = Some((league.to_string(), query.clone()));
                    Ok(TradeSearchResult {
                        id: "abc".into(),
                        total: 1,
                        result: Vec::new(),
                    })
                }
            },
            || Ok(Vec::new()),
            test_manager,
            |_: &LiveSearchEntry, _: &str| {},
        );
        let store = LiveSearchStore::with_hooks(hooks, None);
        let entry = LiveSearchEntry::new(
            LiveSearchConfig::Trade(TradeSearchConfig {
                name: Some("Astramentis".into()),
                filter_states: HashMap::from([
                    (
                        "trade_filters.account".into(),
                        state(None, "", "", "Old#1111"),
                    ),
                    (
                        "equipment_filters.dps".into(),
                        state(None, "100", "200", ""),
                    ),
                ]),
                stat_rows: vec![TradeStatRow::new(
                    Some(stat("explicit.stat_1", "+# to maximum Life")),
                    "50".into(),
                    String::new(),
                )],
                rarity: Rarity::Unique,
                ..base_config()
            }),
            test_manager(),
        );

        let url = store
            .listing_trade_url(&entry, &fetched_listing("listing-1", Some("Orkunke#0405")))
            .unwrap();
        assert_eq!(
            url,
            TradeClient::trade_search_url("Standard", Some("abc"))
        );
        let (league, query) = captured.lock().unwrap().clone().unwrap();
        assert_eq!(league, "Standard");
        let root = serde_json::to_value(&query).unwrap();
        let body = &root["query"];
        assert_eq!(body["status"]["option"], "any");
        let filters = &body["filters"];
        assert_eq!(
            filters["trade_filters"]["filters"]["account"]["input"],
            "Orkunke#0405"
        );
        assert_eq!(
            filters["equipment_filters"]["filters"]["dps"]["min"],
            100.0
        );
        assert_eq!(
            filters["equipment_filters"]["filters"]["dps"]["max"],
            200.0
        );
        let stats = body["stats"].as_array().unwrap();
        let conditions = stats[0]["filters"].as_array().unwrap();
        assert_eq!(conditions[0]["id"], "explicit.stat_1");
    }

    #[test]
    fn listing_trade_url_config_overload_injects_seller_any_status_and_preserves_filters() {
        let groups = vec![
            group(
                "trade_filters",
                "Group",
                vec![
                    def("account", None, false, true),
                    def("indexed", None, true, false),
                ],
            ),
            group(
                "equipment_filters",
                "Group",
                vec![def("ar", Some(true), false, false)],
            ),
        ];
        let captured: Arc<Mutex<Option<TradeTabQuery>>> = Arc::new(Mutex::new(None));
        let hooks = LiveSearchHooks::new(
            move || Ok(groups.clone()),
            {
                let captured = captured.clone();
                move |_: &str, query: &TradeTabQuery| {
                    *captured.lock().unwrap() = Some(query.clone());
                    Ok(TradeSearchResult {
                        id: "xyz".into(),
                        total: 3,
                        result: Vec::new(),
                    })
                }
            },
            || Ok(Vec::new()),
            test_manager,
            |_: &LiveSearchEntry, _: &str| {},
        );
        let store = LiveSearchStore::with_hooks(hooks, None);
        let config = TradeSearchConfig {
            r#type: Some("Expert Hexer's Robe".into()),
            filter_states: HashMap::from([
                (
                    "trade_filters.account".into(),
                    state(None, "", "", "Old#1111"),
                ),
                (
                    "trade_filters.indexed".into(),
                    state(Some("1day"), "", "", ""),
                ),
                (
                    "equipment_filters.ar".into(),
                    state(None, "500", "900", ""),
                ),
            ]),
            stat_rows: vec![TradeStatRow::new(
                Some(stat("explicit.stat_life", "+# to maximum Life")),
                "40".into(),
                String::new(),
            )],
            rarity: Rarity::Rare,
            ..base_config()
        };

        let url = store
            .listing_trade_url_for_config(
                &config,
                &fetched_listing("listing-1", Some("Seller#2222")),
            )
            .unwrap();
        assert_eq!(
            url,
            TradeClient::trade_search_url("Standard", Some("xyz"))
        );
        let query = captured.lock().unwrap().clone().unwrap();
        let root = serde_json::to_value(&query).unwrap();
        let body = &root["query"];
        assert_eq!(body["status"]["option"], "any");
        assert_eq!(body["type"], "Expert Hexer's Robe");
        let filters = &body["filters"];
        let trade_filters = &filters["trade_filters"]["filters"];
        assert_eq!(trade_filters["account"]["input"], "Seller#2222");
        assert_eq!(trade_filters["indexed"]["option"], "1day");
        let equip_filters = &filters["equipment_filters"]["filters"];
        assert_eq!(equip_filters["ar"]["min"], 500.0);
        assert_eq!(equip_filters["ar"]["max"], 900.0);
        let stats = body["stats"].as_array().unwrap();
        let conditions = stats[0]["filters"].as_array().unwrap();
        assert_eq!(conditions[0]["id"], "explicit.stat_life");
    }

    #[test]
    fn listing_trade_url_builds_item_entry_query_with_base_stats() {
        let groups = vec![
            group(
                "trade_filters",
                "Group",
                vec![def("account", None, false, true)],
            ),
            group(
                "equipment_filters",
                "Group",
                vec![def("dps", Some(true), false, false)],
            ),
        ];
        let captured: Arc<Mutex<Option<TradeTabQuery>>> = Arc::new(Mutex::new(None));
        let stat_list = vec![stat("explicit.stat_life", "+# to maximum Life")];
        let hooks = LiveSearchHooks::new(
            move || Ok(groups.clone()),
            {
                let captured = captured.clone();
                move |_: &str, query: &TradeTabQuery| {
                    *captured.lock().unwrap() = Some(query.clone());
                    Ok(TradeSearchResult {
                        id: "abc".into(),
                        total: 1,
                        result: Vec::new(),
                    })
                }
            },
            move || Ok(stat_list.clone()),
            test_manager,
            |_: &LiveSearchEntry, _: &str| {},
        )
        .with_estimate_item(|_, _, _, _| {
            Ok(plan(
                Some("search-1"),
                vec![mod_match(
                    "+50 to maximum Life",
                    "explicit.stat_life",
                    1.0,
                    &[50.0],
                    Some("+# to maximum Life"),
                )],
                QueryMode::Similar,
            ))
        });
        let store = LiveSearchStore::with_hooks(hooks, None);
        let mut parsed = item(Rarity::Rare, "Doom Loop", "Gold Ring", Some("rings"));
        parsed.item_level = Some(80);
        let entry = LiveSearchEntry::new(
            LiveSearchConfig::Item(ItemSearchConfig {
                item: parsed,
                selected_mod_indices: HashSet::from([0]),
                base_stats: BaseStatFilters {
                    dps: Some(RangeFilter {
                        min: Some(100.0),
                        max: Some(200.0),
                    }),
                    ..Default::default()
                },
                league: "Hardcore".into(),
            }),
            test_manager(),
        );

        let url = store
            .listing_trade_url(&entry, &fetched_listing("listing-1", Some("Orkunke#0405")))
            .unwrap();
        assert_eq!(
            url,
            TradeClient::trade_search_url("Hardcore", Some("abc"))
        );
        let query = captured.lock().unwrap().clone().unwrap();
        let root = serde_json::to_value(&query).unwrap();
        let body = &root["query"];
        let filters = &body["filters"];
        assert_eq!(
            filters["trade_filters"]["filters"]["account"]["input"],
            "Orkunke#0405"
        );
        assert_eq!(
            filters["equipment_filters"]["filters"]["dps"]["min"],
            100.0
        );
        assert_eq!(
            filters["equipment_filters"]["filters"]["dps"]["max"],
            200.0
        );
    }

    #[test]
    fn listing_trade_url_item_entry_uses_cached_relaxed_plan_without_reestimating() {
        let estimates = Arc::new(AtomicUsize::new(0));
        let captured: Arc<Mutex<Option<TradeTabQuery>>> = Arc::new(Mutex::new(None));
        let groups = vec![group(
            "trade_filters",
            "Group",
            vec![def("account", None, false, true)],
        )];
        let stat_list = vec![
            stat("explicit.stat_1", "Mod One"),
            stat("explicit.stat_2", "Mod Two"),
        ];
        let hooks = LiveSearchHooks::new(
            move || Ok(groups.clone()),
            {
                let captured = captured.clone();
                move |_: &str, query: &TradeTabQuery| {
                    *captured.lock().unwrap() = Some(query.clone());
                    Ok(TradeSearchResult {
                        id: "abc".into(),
                        total: 2,
                        result: Vec::new(),
                    })
                }
            },
            move || Ok(stat_list.clone()),
            test_manager,
            |_: &LiveSearchEntry, _: &str| {},
        )
        .with_estimate_item({
            let estimates = estimates.clone();
            move |_, _, _, _| {
                estimates.fetch_add(1, Ordering::SeqCst);
                Err(PriceError::NotEnoughMods)
            }
        });
        let store = LiveSearchStore::with_hooks(hooks, None);
        let plan_result = plan(
            Some("search-relaxed"),
            vec![
                mod_match("Mod One 1", "explicit.stat_1", 1.0, &[1.0], Some("Mod One")),
                mod_match("Mod Two 2", "explicit.stat_2", 1.0, &[2.0], Some("Mod Two")),
            ],
            QueryMode::Relaxed,
        );
        let mut parsed = item(Rarity::Rare, "Doom Loop", "Gold Ring", Some("rings"));
        parsed.item_level = Some(80);
        let config = ItemSearchConfig {
            item: parsed,
            selected_mod_indices: HashSet::from([0, 1]),
            base_stats: BaseStatFilters::default(),
            league: "Standard".into(),
        };
        store.add_item(config, Some("search-relaxed"), Some(plan_result));
        let entry = store.entries()[0].clone();
        assert_eq!(
            entry.resolved_plan().unwrap().search_id.as_deref(),
            Some("search-relaxed")
        );
        assert_eq!(entry.resolved_plan().unwrap().query_mode, QueryMode::Relaxed);

        let url = store
            .listing_trade_url(&entry, &fetched_listing("listing-1", Some("Orkunke#0405")))
            .unwrap();
        assert_eq!(
            url,
            TradeClient::trade_search_url("Standard", Some("abc"))
        );
        assert_eq!(estimates.load(Ordering::SeqCst), 0);
        let query = captured.lock().unwrap().clone().unwrap();
        let root = serde_json::to_value(&query).unwrap();
        let body = &root["query"];
        let stat_groups = body["stats"].as_array().unwrap();
        assert_eq!(stat_groups[0]["type"], "count");
        assert_eq!(stat_groups[0]["value"]["min"], 1);
        let conditions = stat_groups[0]["filters"].as_array().unwrap();
        assert_eq!(conditions.len(), 2);
        let filters = &body["filters"];
        assert_eq!(
            filters["trade_filters"]["filters"]["account"]["input"],
            "Orkunke#0405"
        );
        assert_eq!(body["status"]["option"], "any");
    }

    #[test]
    fn listing_trade_url_fails_on_empty_search_id() {
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            |_: &str, _: &TradeTabQuery| {
                Ok(TradeSearchResult {
                    id: "   ".into(),
                    total: 0,
                    result: Vec::new(),
                })
            },
            || Ok(Vec::new()),
            test_manager,
            |_: &LiveSearchEntry, _: &str| {},
        );
        let store = LiveSearchStore::with_hooks(hooks, None);
        let result = store.listing_trade_url_for_config(
            &TradeSearchConfig {
                r#type: Some("Gold Ring".into()),
                ..base_config()
            },
            &fetched_listing("listing-1", Some("Orkunke#0405")),
        );
        assert_eq!(result, Err("Search did not return a search id.".to_string()));
    }

    #[test]
    fn listing_trade_url_fails_without_seller_account_name() {
        let searches = Arc::new(AtomicUsize::new(0));
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            {
                let searches = searches.clone();
                move |_: &str, _: &TradeTabQuery| {
                    searches.fetch_add(1, Ordering::SeqCst);
                    Ok(TradeSearchResult {
                        id: "abc".into(),
                        total: 1,
                        result: Vec::new(),
                    })
                }
            },
            || Ok(Vec::new()),
            test_manager,
            |_: &LiveSearchEntry, _: &str| {},
        );
        let store = LiveSearchStore::with_hooks(hooks, None);
        let entry = LiveSearchEntry::new(
            LiveSearchConfig::Trade(TradeSearchConfig {
                name: Some("Astramentis".into()),
                rarity: Rarity::Unique,
                ..base_config()
            }),
            test_manager(),
        );
        let mut listing = fetched_listing("listing-1", None);
        listing.listing.account = Some(ListingAccount {
            name: None,
            last_character_name: Some("SellerChar".into()),
        });
        let result = store.listing_trade_url(&entry, &listing);
        assert_eq!(
            result,
            Err("Seller account name unavailable.".to_string())
        );
        assert_eq!(searches.load(Ordering::SeqCst), 0);
    }

    // MARK: - Stats

    #[test]
    fn load_stats_caches_success_and_surfaces_failure() {
        let calls = Arc::new(AtomicUsize::new(0));
        let should_fail = Arc::new(AtomicBool::new(true));
        let stats = vec![stat("explicit.stat_1", "+# to maximum Life")];
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            |_: &str, _: &TradeTabQuery| {
                Err(TradeError::NetworkError("should not search".into()))
            },
            {
                let calls = calls.clone();
                let should_fail = should_fail.clone();
                let stats = stats.clone();
                move || {
                    calls.fetch_add(1, Ordering::SeqCst);
                    if should_fail.load(Ordering::SeqCst) {
                        Err(TradeError::NetworkError("offline".into()))
                    } else {
                        Ok(stats.clone())
                    }
                }
            },
            test_manager,
            |_: &LiveSearchEntry, _: &str| {},
        );
        let store = LiveSearchStore::with_hooks(hooks, None);

        assert!(store.load_stats().is_err());

        should_fail.store(false, Ordering::SeqCst);
        let loaded = store.load_stats().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "explicit.stat_1");
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        let cached = store.load_stats().unwrap();
        assert_eq!(cached.len(), 1);
        assert_eq!(cached[0].id, "explicit.stat_1");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    // MARK: - Persistence

    #[derive(Deserialize)]
    struct SavedSearches {
        #[allow(dead_code)]
        version: i64,
        configs: Vec<LiveSearchConfig>,
    }

    fn saved_configs(url: &Path) -> Option<Vec<LiveSearchConfig>> {
        let data = fs::read(url).ok()?;
        let saved: SavedSearches = serde_json::from_slice(&data).ok()?;
        Some(saved.configs)
    }

    fn persistence_store(
        storage_url: Option<PathBuf>,
        started: Started,
        searches: Option<Arc<AtomicUsize>>,
        estimates: Option<Arc<AtomicUsize>>,
    ) -> LiveSearchStore {
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            move |_: &str, _: &TradeTabQuery| {
                if let Some(searches) = &searches {
                    searches.fetch_add(1, Ordering::SeqCst);
                }
                Ok(TradeSearchResult {
                    id: "search-live".into(),
                    total: 0,
                    result: Vec::new(),
                })
            },
            || Ok(Vec::new()),
            test_manager,
            move |_: &LiveSearchEntry, search_id: &str| {
                started.lock().unwrap().push(search_id.to_string());
            },
        )
        .with_estimate_item(move |_, _, _, _| {
            if let Some(estimates) = &estimates {
                estimates.fetch_add(1, Ordering::SeqCst);
            }
            Ok(ItemSearchPlanResult {
                search_id: Some("search-item".into()),
                matched: Vec::new(),
                query_mode: QueryMode::Exact,
            })
        });
        LiveSearchStore::with_hooks(hooks, storage_url)
    }

    #[test]
    fn live_search_configs_codable_roundtrip() {
        let trade_config = TradeSearchConfig {
            name: Some("Astramentis".into()),
            r#type: Some("Stellar Amulet".into()),
            name_input: "Astramentis".into(),
            filter_states: HashMap::from([
                (
                    "type_filters.rarity".into(),
                    state(Some("unique"), "", "", ""),
                ),
                (
                    "equipment_filters.dps".into(),
                    state(None, "100", "200", ""),
                ),
                (
                    "trade_filters.account".into(),
                    state(None, "", "", "Seller#1234"),
                ),
            ]),
            stat_rows: vec![TradeStatRow::new(
                Some(stat("explicit.stat_1", "+# to maximum Life")),
                "50".into(),
                "80".into(),
            )],
            stat_mode: "count".into(),
            stat_count_min: "1".into(),
            rarity: Rarity::Unique,
            ..base_config()
        };

        let mut parsed = ParsedItem::new(
            Rarity::Waystone,
            "Waystone (Tier 15)",
            "Waystone (Tier 15)",
        );
        parsed.item_class = Some("Waystones".into());
        parsed.item_level = Some(79);
        parsed.quality = Some(10);
        parsed.corrupted = true;
        parsed.identified = true;
        parsed.properties = vec![poe2holder_core::ItemProperty {
            name: "Waystone Tier".into(),
            values: vec![vec!["15".into()]],
            display_mode: Some(0),
            r#type: Some(1),
        }];
        parsed.requirements = vec![poe2holder_core::ItemProperty {
            name: "Level".into(),
            values: vec![vec!["65".into()]],
            display_mode: None,
            r#type: None,
        }];
        parsed.implicit_mods = vec![Mod {
            text: "Implicit mod".into(),
            tier: Some(1),
            roll_range: None,
            values: vec![5.0],
        }];
        parsed.explicit_mods = vec![Mod {
            text: "+50 to maximum Life".into(),
            tier: Some(2),
            roll_range: None,
            values: vec![50.0, 10.5],
        }];
        parsed.corrupted_mods = vec![Mod {
            text: "Corrupted mod".into(),
            tier: None,
            roll_range: None,
            values: Vec::new(),
        }];
        parsed.waystone_tier = Some(15);
        parsed.waystone_area_level = Some(79);
        parsed.waystone_drop_chance = Some(120);
        parsed.gem_level = Some(20);
        parsed.gem_max_level = Some(20);
        parsed.armour = Some(500);

        let base_stats = BaseStatFilters {
            dps: Some(RangeFilter {
                min: Some(100.0),
                max: Some(200.0),
            }),
            es: Some(RangeFilter {
                min: Some(50.0),
                max: None,
            }),
            ..Default::default()
        };
        let item_config = ItemSearchConfig {
            item: parsed.clone(),
            selected_mod_indices: HashSet::from([0, 2]),
            base_stats: base_stats.clone(),
            league: "Hardcore".into(),
        };

        let configs = vec![
            LiveSearchConfig::Trade(trade_config),
            LiveSearchConfig::Item(item_config),
        ];
        let data = serde_json::to_vec(&configs).unwrap();
        let decoded: Vec<LiveSearchConfig> = serde_json::from_slice(&data).unwrap();
        assert_eq!(decoded, configs);
        let LiveSearchConfig::Item(decoded_item) = &decoded[1] else {
            panic!("expected item config");
        };
        assert_eq!(decoded_item.item.properties, parsed.properties);
        assert_eq!(decoded_item.item.explicit_mods.len(), 1);
        assert_eq!(decoded_item.item.explicit_mods[0].text, parsed.explicit_mods[0].text);
        assert_eq!(
            decoded_item.item.explicit_mods[0].values,
            vec![50.0, 10.5]
        );
        assert_eq!(decoded_item.item.explicit_mods[0].tier, Some(2));
        assert_eq!(decoded_item.item.implicit_mods[0].values, vec![5.0]);
        assert_eq!(decoded_item.item.waystone_tier, Some(15));
        assert_eq!(decoded_item.item.gem_level, Some(20));
        assert_eq!(decoded_item.selected_mod_indices, HashSet::from([0, 2]));
        assert_eq!(decoded_item.base_stats, base_stats);
    }

    #[test]
    fn live_search_store_persists_and_restores_configs() {
        let dir = TempDir::new();
        let url = dir.join("live_searches.json");

        let trade_config = TradeSearchConfig {
            name: Some("Astramentis".into()),
            r#type: Some("Stellar Amulet".into()),
            name_input: "Astramentis".into(),
            stat_rows: vec![TradeStatRow::new(
                Some(stat("explicit.stat_1", "+# to maximum Life")),
                "50".into(),
                String::new(),
            )],
            rarity: Rarity::Unique,
            ..base_config()
        };
        let item_config = ItemSearchConfig {
            item: item(Rarity::Rare, "Doom Loop", "Gold Ring", Some("rings")),
            selected_mod_indices: HashSet::from([0]),
            base_stats: BaseStatFilters::default(),
            league: "Standard".into(),
        };

        let started = new_started();
        let first = persistence_store(Some(url.clone()), started.clone(), None, None);
        first.add(trade_config.clone());
        first.add_item(item_config.clone(), None, None);
        assert!(url.exists());
        let first_configs: Vec<LiveSearchConfig> =
            first.entries().iter().map(|entry| entry.config()).collect();
        assert_eq!(
            first_configs,
            vec![
                LiveSearchConfig::Trade(trade_config.clone()),
                LiveSearchConfig::Item(item_config.clone())
            ]
        );
        let raw: Value = serde_json::from_slice(&fs::read(&url).unwrap()).unwrap();
        assert_eq!(raw["version"], 2);

        let restored_started = new_started();
        let restored_searches = Arc::new(AtomicUsize::new(0));
        let restored_estimates = Arc::new(AtomicUsize::new(0));
        let second = persistence_store(
            Some(url.clone()),
            restored_started.clone(),
            Some(restored_searches.clone()),
            Some(restored_estimates.clone()),
        );
        let second_configs: Vec<LiveSearchConfig> =
            second.entries().iter().map(|entry| entry.config()).collect();
        assert_eq!(
            second_configs,
            vec![
                LiveSearchConfig::Trade(trade_config.clone()),
                LiveSearchConfig::Item(item_config.clone())
            ]
        );
        wait_until(|| {
            started_names(&restored_started).len() == 2
                && restored_searches.load(Ordering::SeqCst) == 1
                && restored_estimates.load(Ordering::SeqCst) == 1
        });
        let mut expected_started = started_names(&restored_started);
        expected_started.sort();
        assert_eq!(expected_started, vec!["search-item", "search-live"]);
        assert_eq!(restored_searches.load(Ordering::SeqCst), 1);
        assert_eq!(restored_estimates.load(Ordering::SeqCst), 1);

        let removed_id = second.entries()[0].id;
        second.remove(removed_id);
        assert_eq!(
            saved_configs(&url),
            Some(vec![LiveSearchConfig::Item(item_config.clone())])
        );

        second.clear_all();
        assert_eq!(saved_configs(&url), Some(vec![]));

        second.add(trade_config.clone());
        second.stop_all();
        let starts_after_stop = restored_started.lock().unwrap().len();
        assert_eq!(restored_started.lock().unwrap().len(), starts_after_stop);
        assert_eq!(second.entries().len(), 1);
        assert_eq!(
            saved_configs(&url),
            Some(vec![LiveSearchConfig::Trade(trade_config.clone())])
        );
    }

    #[test]
    fn live_search_store_persists_updates_for_trade_and_item_after_restore() {
        let dir = TempDir::new();
        let url = dir.join("live_searches.json");

        let trade_config = TradeSearchConfig {
            name: Some("Old".into()),
            r#type: Some("Stellar Amulet".into()),
            name_input: "Old".into(),
            rarity: Rarity::Unique,
            ..base_config()
        };
        let item_config = ItemSearchConfig {
            item: item(Rarity::Rare, "Doom Loop", "Gold Ring", Some("rings")),
            selected_mod_indices: HashSet::from([0]),
            base_stats: BaseStatFilters::default(),
            league: "Standard".into(),
        };
        let first = persistence_store(Some(url.clone()), new_started(), None, None);
        first.add(trade_config);
        first.add_item(item_config.clone(), None, None);
        first.stop_all();

        let restored = persistence_store(Some(url.clone()), new_started(), None, None);
        assert_eq!(restored.entries().len(), 2);
        let updated_trade = TradeSearchConfig {
            name: Some("New".into()),
            r#type: Some("Stellar Amulet".into()),
            name_input: "New".into(),
            filter_states: HashMap::from([(
                "type_filters.rarity".into(),
                state(Some("unique"), "", "", ""),
            )]),
            rarity: Rarity::Unique,
            ..base_config()
        };
        let mut updated_item = item_config.clone();
        updated_item.selected_mod_indices = HashSet::from([0, 1]);
        let entries = restored.entries();
        restored.update(entries[0].id, LiveSearchConfig::Trade(updated_trade.clone()));
        restored.update(
            entries[1].id,
            LiveSearchConfig::Item(updated_item.clone()),
        );
        restored.stop_all();

        assert_eq!(
            saved_configs(&url),
            Some(vec![
                LiveSearchConfig::Trade(updated_trade.clone()),
                LiveSearchConfig::Item(updated_item.clone())
            ])
        );
        let restored_configs: Vec<LiveSearchConfig> =
            restored.entries().iter().map(|entry| entry.config()).collect();
        assert_eq!(
            restored_configs,
            vec![
                LiveSearchConfig::Trade(updated_trade),
                LiveSearchConfig::Item(updated_item)
            ]
        );
    }

    #[test]
    fn live_search_store_drops_bad_config_entries_and_loads_valid_ones() {
        let dir = TempDir::new();
        let url = dir.join("live_searches.json");

        let valid = TradeSearchConfig {
            name: Some("Valid".into()),
            r#type: Some("Stellar Amulet".into()),
            name_input: "Valid".into(),
            rarity: Rarity::Unique,
            ..base_config()
        };
        let valid_json = serde_json::to_string(&LiveSearchConfig::Trade(valid.clone())).unwrap();
        let json = format!(
            "{{\"version\":1,\"configs\":[{valid_json},{{\"broken\":true}},{{\"trade\":{{\"league\":\"Standard\"}}}}]}}"
        );
        fs::write(&url, json).unwrap();

        let started = new_started();
        let store = persistence_store(Some(url.clone()), started.clone(), None, None);
        let configs: Vec<LiveSearchConfig> =
            store.entries().iter().map(|entry| entry.config()).collect();
        assert_eq!(configs, vec![LiveSearchConfig::Trade(valid)]);
        wait_until(|| started_names(&started) == vec!["search-live"]);
    }

    #[test]
    fn live_search_store_loads_empty_from_corrupt_file() {
        let dir = TempDir::new();
        let url = dir.join("live_searches.json");
        fs::write(&url, "not json").unwrap();

        let started = new_started();
        let store = persistence_store(Some(url.clone()), started.clone(), None, None);
        assert!(store.entries().is_empty());
        assert!(started_names(&started).is_empty());
    }

    #[test]
    fn live_search_store_loads_swift_underscore_enum_payloads() {
        let dir = TempDir::new();
        let url = dir.join("live_searches.json");
        let trade = TradeSearchConfig {
            name: Some("Swift Trade".into()),
            r#type: Some("Stellar Amulet".into()),
            name_input: "Swift Trade".into(),
            rarity: Rarity::Unique,
            ..base_config()
        };
        let item_config = ItemSearchConfig {
            item: item(Rarity::Rare, "Doom Loop", "Gold Ring", Some("rings")),
            selected_mod_indices: HashSet::from([0]),
            base_stats: BaseStatFilters::default(),
            league: "Standard".into(),
        };
        let trade_json = serde_json::to_string(&trade).unwrap();
        let item_json = serde_json::to_string(&item_config).unwrap();
        let json = format!(
            "{{\"version\":1,\"configs\":[{{\"trade\":{{\"_0\":{trade_json}}}}},{{\"item\":{{\"_0\":{item_json}}}}}]}}"
        );
        fs::write(&url, json).unwrap();

        let started = new_started();
        let store = persistence_store(Some(url.clone()), started.clone(), None, None);
        let configs: Vec<LiveSearchConfig> =
            store.entries().iter().map(|entry| entry.config()).collect();
        assert_eq!(
            configs,
            vec![
                LiveSearchConfig::Trade(trade),
                LiveSearchConfig::Item(item_config)
            ]
        );
        wait_until(|| started_names(&started).len() == 2);
    }

    #[test]
    fn load_returns_before_background_search_completes() {
        let dir = TempDir::new();
        let url = dir.join("live_searches.json");
        let config = TradeSearchConfig {
            name: Some("Slow".into()),
            ..base_config()
        };
        let json = serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "configs": [LiveSearchConfig::Trade(config)],
        }))
        .unwrap();
        fs::write(&url, json).unwrap();

        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let search_calls = Arc::new(AtomicUsize::new(0));
        let started = new_started();
        let started_for_hook = started.clone();
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            {
                let search_calls = search_calls.clone();
                let release_rx = release_rx.clone();
                move |_: &str, _: &TradeTabQuery| {
                    search_calls.fetch_add(1, Ordering::SeqCst);
                    // Block until the test releases us (or the timeout expires).
                    let _ = release_rx
                        .lock()
                        .unwrap()
                        .recv_timeout(std::time::Duration::from_secs(3));
                    Ok(TradeSearchResult {
                        id: "search-live".into(),
                        total: 0,
                        result: Vec::new(),
                    })
                }
            },
            || Ok(Vec::new()),
            test_manager,
            move |_: &LiveSearchEntry, search_id: &str| {
                started_for_hook.lock().unwrap().push(search_id.to_string());
            },
        );

        let began = std::time::Instant::now();
        let store = LiveSearchStore::with_hooks(hooks, Some(url));
        assert!(
            began.elapsed() < std::time::Duration::from_secs(1),
            "constructor blocked on network"
        );
        let entries = store.entries();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].is_loading());
        assert!(started_names(&started).is_empty());

        wait_until(|| search_calls.load(Ordering::SeqCst) == 1);
        assert!(entries[0].is_loading());
        assert!(started_names(&started).is_empty());

        release_tx.send(()).unwrap();
        wait_until(|| !entries[0].is_loading());
        assert_eq!(started_names(&started), vec!["search-live"]);
    }

    // MARK: - Session invalidation (F6)

    #[test]
    fn stop_all_stops_sockets_and_clears_cached_sessions() {
        let reads = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let reads_for_factory = reads.clone();
        let connects_for_factory = connects.clone();
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            |_: &str, _: &TradeTabQuery| {
                Ok(TradeSearchResult {
                    id: "search-1".into(),
                    total: 0,
                    result: Vec::new(),
                })
            },
            || Ok(Vec::new()),
            move || {
                let dir = std::env::temp_dir().join(format!(
                    "poe2holder-live-store-session-{}",
                    Uuid::new_v4()
                ));
                let trade = Arc::new(TradeClient::new(crate::cache::CacheStore::at(
                    dir.join("trade"),
                )));
                let scout = Arc::new(Poe2ScoutClient::new(crate::cache::CacheStore::at(
                    dir.join("scout"),
                )));
                let estimator = Arc::new(PriceEstimator::new(
                    Arc::clone(&trade),
                    scout,
                    Arc::new(poe2holder_core::ModMatcher::new()),
                ));
                let reads = reads_for_factory.clone();
                let provider: SessionProvider = Arc::new(move || {
                    reads.fetch_add(1, Ordering::SeqCst);
                    Ok(Some(Zeroizing::new("abc123".to_string())))
                });
                let connects = connects_for_factory.clone();
                LiveSearchManager::with_connect_override(
                    trade,
                    estimator,
                    provider,
                    move || {
                        connects.fetch_add(1, Ordering::SeqCst);
                    },
                )
            },
            |entry: &LiveSearchEntry, search_id: &str| {
                let league = entry.config().league().to_string();
                entry.manager.start(search_id, &league);
            },
        );
        let store = LiveSearchStore::with_hooks(hooks, None);
        store.add(base_config());
        let entry = store.entries()[0].clone();
        wait_until(|| !entry.is_loading());
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert_eq!(connects.load(Ordering::SeqCst), 1);
        assert_eq!(entry.manager.status(), LiveSearchStatus::Connecting);

        store.stop_all();
        assert_eq!(store.entries().len(), 1);
        assert_eq!(entry.manager.status(), LiveSearchStatus::Idle);
        assert_eq!(entry.manager.search_id(), None);

        // The manager no longer holds the secret: starting again must re-read it.
        entry.manager.start("search-2", "Standard");
        assert_eq!(reads.load(Ordering::SeqCst), 2);
        assert_eq!(connects.load(Ordering::SeqCst), 2);
        assert_eq!(entry.manager.status(), LiveSearchStatus::Connecting);
    }

    #[test]
    fn missing_session_surfaces_not_configured_status() {
        let hooks = LiveSearchHooks::new(
            || Ok(Vec::new()),
            |_: &str, _: &TradeTabQuery| {
                Ok(TradeSearchResult {
                    id: "search-1".into(),
                    total: 0,
                    result: Vec::new(),
                })
            },
            || Ok(Vec::new()),
            test_manager,
            |entry: &LiveSearchEntry, search_id: &str| {
                let league = entry.config().league().to_string();
                entry.manager.start(search_id, &league);
            },
        );
        let store = LiveSearchStore::with_hooks(hooks, None);
        store.add(base_config());
        let entry = store.entries()[0].clone();
        wait_until(|| !entry.is_loading());
        assert_eq!(
            entry.manager.status(),
            LiveSearchStatus::Failed(MISSING_SESSION_MESSAGE.to_string())
        );
    }
}
