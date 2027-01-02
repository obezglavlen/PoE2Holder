//! Wire DTOs for the Tauri IPC surface (see `docs/IPC_CONTRACT.md`).
//!
//! Pure `serde` types shared by the Tauri shell (`src-tauri`) and the wasm UI (`crates/ui`):
//! no I/O, no networking, no platform crates. Core domain types that already serialise in the
//! contract shape are reused from `poe2holder-core` (which is wasm-safe and pure).

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

pub use poe2holder_core::{
    CraftRecipe, CraftStep, HotkeySettings, Mod, ModType, ParsedItem, Rarity, StatEntry,
};

// MARK: - App state

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppState {
    pub controller_bindings: BTreeMap<String, poe2holder_core::controller::ControllerBinding>,
    pub controller_devices: Vec<String>,
    pub controller_error: Option<String>,
    pub is_setup_complete: bool,
    pub game_path: Option<String>,
    pub log_path: Option<String>,
    pub prefix_path: Option<String>,
    pub league: String,
    pub leagues: Vec<String>,
    pub auto_copy_enabled: bool,
    pub auto_copy_supported: bool,
    pub auto_update_enabled: bool,
    pub app_version: String,
    pub updater_available: bool,
    pub is_windows: bool,
    pub hotkey_errors: HashMap<String, String>,
    pub accessibility_trusted: bool,
    pub hotkey: HotkeySettings,
    pub quick_trade_hotkey: HotkeySettings,
    pub item_check_hotkey: HotkeySettings,
    pub waystone_check_hotkey: HotkeySettings,
    pub has_poesessid: bool,
    pub price_history_currency: String,
    #[serde(default)]
    pub settings_warning: Option<String>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            controller_bindings: BTreeMap::new(),
            controller_devices: Vec::new(),
            controller_error: None,
            is_setup_complete: false,
            game_path: None,
            log_path: None,
            prefix_path: None,
            league: "Standard".to_string(),
            leagues: vec!["Standard".to_string(), "Hardcore".to_string()],
            auto_copy_enabled: true,
            auto_copy_supported: true,
            auto_update_enabled: true,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            updater_available: false,
            is_windows: cfg!(target_os = "windows"),
            hotkey_errors: HashMap::new(),
            accessibility_trusted: false,
            hotkey: HotkeySettings::default(),
            quick_trade_hotkey: HotkeySettings::quick_trade(),
            item_check_hotkey: HotkeySettings::item_check(),
            waystone_check_hotkey: HotkeySettings::waystone_check(),
            has_poesessid: false,
            price_history_currency: "divine".to_string(),
            settings_warning: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryResult {
    pub game_path: String,
    #[serde(default)]
    pub log_path: Option<String>,
    #[serde(default)]
    pub prefix_path: Option<String>,
    #[serde(default)]
    pub config_path: Option<String>,
    #[serde(default)]
    pub executable: String,
    #[serde(default)]
    pub display_name: String,
}

// MARK: - Price check

/// Trade range filter (min/max as numbers). Unset bounds are omitted on the wire.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RangeFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

/// Equipment stat ranges keyed like the trade API.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BaseStatFilters {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dps: Option<RangeFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdps: Option<RangeFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edps: Option<RangeFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ar: Option<RangeFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ev: Option<RangeFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub es: Option<RangeFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crit: Option<RangeFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aps: Option<RangeFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ward: Option<RangeFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<RangeFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spirit: Option<RangeFilter>,
}

/// `price_check` payload, including optional modifier minimums and combined totals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceCheckPayload {
    pub item: ParsedItem,
    #[serde(default)]
    pub selected_mod_indices: Option<Vec<usize>>,
    #[serde(default)]
    pub modifier_filters: poe2holder_core::ModifierFilters,
    #[serde(default)]
    pub base_stats: BaseStatFilters,
    #[serde(default = "default_filter_by_base")]
    pub filter_by_base: bool,
    #[serde(default = "default_filter_by_base")]
    pub smart_search: bool,
    pub league: String,
}

fn default_filter_by_base() -> bool {
    true
}

/// `PriceSummary.queryMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueryMode {
    #[default]
    Exact,
    Similar,
    Relaxed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModMatch {
    #[serde(rename = "mod")]
    pub r#mod: Mod,
    pub result: ModMatchResult,
    #[serde(rename = "type")]
    pub r#type: ModType,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModMatchResult {
    pub stat_id: String,
    pub confidence: f64,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PricedResult {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub listing: FetchedListing,
    #[serde(default)]
    pub chaos_value: Option<f64>,
    #[serde(default)]
    pub whisper: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PriceSummary {
    pub id: String,
    pub query_mode: QueryMode,
    pub results: Vec<PricedResult>,
    pub min_price: Option<f64>,
    pub max_price: Option<f64>,
    pub median_price: Option<f64>,
    pub mean_price: Option<f64>,
    pub total_listings: i64,
    pub matched_mods: usize,
    pub unmatched_mods: usize,
    pub search_id: Option<String>,
    pub currency: String,
    pub currency_label: String,
    pub league: String,
    pub source_item: Option<ParsedItem>,
    pub matched: Vec<ModMatch>,
    pub unmatched: Vec<Mod>,
    pub listings: Vec<FetchedListing>,
    pub is_cached: bool,
    pub failed_fetch_batches: usize,
    pub omitted_trade_filters: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trade_query: Option<TradeTabQuery>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub modifier_contributions: BTreeMap<usize, poe2holder_core::ModifierContribution>,
}

// MARK: - Fetched listings

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FetchedListing {
    pub id: String,
    pub item: FetchedItem,
    pub listing: ListingInfo,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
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
    /// Tier numbers per API mod key, aligned with the mod lists above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_tiers: Option<BTreeMap<String, Vec<Option<i32>>>>,
    /// Trade sort hashes (`stat.<domain>.<id>`) per API mod key, aligned with the mod lists above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_hashes: Option<BTreeMap<String, Vec<Option<String>>>>,
    pub sockets: Option<Vec<ItemSocket>>,
    pub stack_size: Option<i64>,
    pub max_stack_size: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ItemProperty {
    pub name: String,
    pub values: Vec<Vec<String>>,
    pub display_mode: Option<i64>,
    #[serde(rename = "type")]
    pub r#type: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ItemSocket {
    pub group: Option<i64>,
    pub s_colour: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ListingInfo {
    pub indexed: Option<String>,
    pub price: Option<ListingPrice>,
    pub whisper: Option<String>,
    pub account: Option<ListingAccount>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ListingPrice {
    #[serde(rename = "type")]
    pub r#type: Option<String>,
    pub amount: Option<f64>,
    pub currency: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ListingAccount {
    pub name: Option<String>,
    pub last_character_name: Option<String>,
}

// MARK: - Trade metadata

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeMetadata {
    pub filter_groups: Vec<TradeFilterGroupDef>,
    pub stats: Vec<StatEntry>,
    pub item_types: Vec<ItemTypeGroup>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeFilterGroupDef {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub hidden: Option<bool>,
    #[serde(default)]
    pub filters: Vec<TradeFilterDef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeFilterDef {
    pub id: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub full_span: Option<bool>,
    #[serde(default)]
    pub min_max: Option<bool>,
    #[serde(default)]
    pub input: Option<TradeFilterInputDef>,
    #[serde(default)]
    pub option: Option<TradeFilterOptionDef>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TradeFilterInputDef {
    pub placeholder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeFilterOptionDef {
    pub options: Vec<TradeFilterOption>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TradeFilterOption {
    pub id: Option<String>,
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemTypeGroup {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub entries: Vec<ItemTypeEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ItemTypeEntry {
    #[serde(rename = "type")]
    pub r#type: Option<String>,
    pub text: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeSearchResult {
    pub id: String,
    pub total: i64,
    pub result: Vec<String>,
}

// MARK: - Trade tab query (mirrors the trade API's snake_case wire shape)

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeTabQuery {
    pub query: TradeQueryBody,
    pub sort: SortCriteria,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeQueryBody {
    pub status: StatusFilter,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "type")]
    pub r#type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<Vec<StatFilterGroup>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filters: Option<BTreeMap<String, FilterGroup>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusFilter {
    pub option: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatFilterGroup {
    #[serde(rename = "type")]
    pub r#type: String,
    pub filters: Vec<StatCondition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<StatCountValue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatCondition {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<StatRange>,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatRange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatCountValue {
    pub min: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilterGroup {
    pub filters: BTreeMap<String, TradeFilterValue>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TradeFilterValue {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub option: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortCriteria {
    pub key: String,
    pub direction: String,
}

impl SortCriteria {
    pub fn price(dir: &str) -> Self {
        Self::field("price", dir)
    }

    pub fn field(key: &str, dir: &str) -> Self {
        Self {
            key: key.to_string(),
            direction: dir.to_string(),
        }
    }
}

impl Serialize for SortCriteria {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry(&self.key, &self.direction)?;
        map.end()
    }
}

impl<'de> Deserialize<'de> for SortCriteria {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SortVisitor;
        impl<'de> serde::de::Visitor<'de> for SortVisitor {
            type Value = SortCriteria;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a single-entry object { key: direction }")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let (key, direction) = map
                    .next_entry::<String, String>()?
                    .ok_or_else(|| serde::de::Error::custom("sort must have one entry"))?;
                while map
                    .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                    .is_some()
                {}
                Ok(SortCriteria { key, direction })
            }
        }
        deserializer.deserialize_map(SortVisitor)
    }
}

// MARK: - Live search

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSearchEntryView {
    pub id: String,
    pub config: LiveSearchConfig,
    pub status: String,
    #[serde(default)]
    pub new_results: Vec<PricedResult>,
    #[serde(default)]
    pub failed_message: Option<String>,
}

/// Externally tagged: `{ "trade": ... }` or `{ "item": ... }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LiveSearchConfig {
    Trade(TradeSearchConfig),
    Item(ItemSearchConfig),
}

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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TradeFilterInputState {
    pub option: Option<String>,
    pub min: String,
    pub max: String,
    pub input: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeStatRow {
    pub id: String,
    #[serde(default)]
    pub stat: Option<StatEntry>,
    #[serde(default)]
    pub min: String,
    #[serde(default)]
    pub max: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemSearchConfig {
    pub item: ParsedItem,
    #[serde(default)]
    pub selected_mod_indices: HashSet<usize>,
    #[serde(default)]
    pub base_stats: BaseStatFilters,
    pub league: String,
}

// MARK: - Scout

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Poe2ScoutCurrency {
    #[serde(rename = "ApiId", default)]
    pub api_id: String,
    #[serde(rename = "Text", default)]
    pub text: String,
}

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

/// One price-history point; `time` is Unix epoch seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Poe2ScoutPricePoint {
    pub price: f64,
    pub time: f64,
    #[serde(default)]
    pub quantity: Option<i64>,
}

// MARK: - Craft

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CraftCostEstimate {
    pub chaos: f64,
    #[serde(default)]
    pub unpriced_actions: Vec<String>,
}

// MARK: - Event payloads

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelShowPayload {
    pub kind: String,
    #[serde(default)]
    pub item: Option<ParsedItem>,
    #[serde(default)]
    pub error: Option<String>,
    pub needs_accessibility_permission: bool,
    pub auto_search: bool,
    pub league: String,
    #[serde(default)]
    pub leagues: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelCheckShowPayload {
    pub kind: String,
    #[serde(default)]
    pub item: Option<ParsedItem>,
    #[serde(default)]
    pub error: Option<String>,
    pub needs_accessibility_permission: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenSettingsPayload {
    pub section: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigatePayload {
    pub tab: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_state_uses_contract_camel_case_keys() {
        let value = serde_json::to_value(AppState::default()).unwrap();
        for key in [
            "isSetupComplete",
            "gamePath",
            "autoCopyEnabled",
            "autoCopySupported",
            "autoUpdateEnabled",
            "appVersion",
            "updaterAvailable",
            "isWindows",
            "hotkeyErrors",
            "controllerBindings",
            "accessibilityTrusted",
            "hotkey",
            "quickTradeHotkey",
            "itemCheckHotkey",
            "waystoneCheckHotkey",
            "hasPoesessid",
            "priceHistoryCurrency",
        ] {
            assert!(value.get(key).is_some(), "missing {key}");
        }
        assert_eq!(value["hotkey"]["key"], "d");
        assert_eq!(value["quickTradeHotkey"]["key"], "s");
    }

    #[test]
    fn older_app_state_defaults_update_fields() {
        let state: AppState = serde_json::from_str(r#"{"league":"Hardcore"}"#).unwrap();
        assert!(state.auto_update_enabled);
        assert!(!state.updater_available);
        assert_eq!(state.app_version, env!("CARGO_PKG_VERSION"));
        assert!(state.controller_bindings.is_empty());
    }

    #[test]
    fn price_check_payload_accepts_null_and_omitted_selected_mods() {
        let item =
            serde_json::to_string(&ParsedItem::new(Rarity::Rare, "Ring", "Gold Ring")).unwrap();
        let omitted: PriceCheckPayload = serde_json::from_str(&format!(
            r#"{{"item":{item},"baseStats":{{"dps":{{"min":10.0}}}},"league":"Standard"}}"#
        ))
        .unwrap();
        assert!(omitted.selected_mod_indices.is_none());
        assert!(omitted.filter_by_base);
        assert!(omitted.smart_search);
        let mut value = serde_json::to_value(&omitted).unwrap();
        value["filterByBase"] = false.into();
        value["smartSearch"] = false.into();
        value["modifierFilters"] = serde_json::json!({
            "minimums": {"0": 42, "1": null}, "totalAttributes": 60
        });
        let decoded = serde_json::from_value::<PriceCheckPayload>(value).unwrap();
        assert!(!decoded.filter_by_base);
        assert!(!decoded.smart_search);
        assert_eq!(decoded.modifier_filters.minimums[&0], Some(42.0));
        assert_eq!(decoded.modifier_filters.minimums[&1], None);
        assert_eq!(decoded.modifier_filters.total_attributes, Some(60.0));
        let base = serde_json::to_value(&omitted.base_stats).unwrap();
        assert_eq!(base["dps"]["min"], 10.0);
        assert!(base["dps"].get("max").is_none());
        assert!(base.get("ar").is_none());
    }

    #[test]
    fn modifier_contributions_round_trip_by_clipboard_index() {
        let summary: PriceSummary = serde_json::from_value(serde_json::json!({
            "modifierContributions": {"2": {"withMedian": 10.0, "withoutMedian": 5.0, "withCount": 4, "withoutCount": 3}}
        })).unwrap();
        assert_eq!(summary.modifier_contributions[&2].percent(), 50.0);
        let value = serde_json::to_value(summary).unwrap();
        assert_eq!(value["modifierContributions"]["2"]["withCount"], 4);
    }

    #[test]
    fn listing_and_summary_round_trip_contract_shape() {
        let summary: PriceSummary = serde_json::from_str(
            r#"{"id":"uuid","queryMode":"similar","results":[{"id":"r1","listing":{"id":"l1","item":{"name":"Ring","frameType":2,"explicitMods":["+10 Life"]},"listing":{"price":{"type":null,"amount":2.0,"currency":"divine"},"account":{"name":"a","lastCharacterName":"b"}}},"chaosValue":null,"whisper":null}],"minPrice":1.0,"maxPrice":5.0,"medianPrice":2.0,"meanPrice":2.2,"totalListings":1,"matchedMods":1,"unmatchedMods":0,"searchId":null,"currency":"divine","currencyLabel":"Divine","league":"Standard","sourceItem":null,"matched":[{"mod":{"text":"+10 Life","tier":1,"values":[10.0]},"result":{"statId":"explicit.stat_1","confidence":1.0,"text":"+10"},"type":"explicit"}],"unmatched":[],"listings":[],"isCached":false}"#,
        )
        .unwrap();
        assert_eq!(summary.query_mode, QueryMode::Similar);
        assert!(summary.omitted_trade_filters.is_empty());
        assert_eq!(summary.matched[0].r#type, ModType::Explicit);
        let value = serde_json::to_value(&summary).unwrap();
        assert_eq!(value["currencyLabel"], "Divine");
        assert_eq!(value["omittedTradeFilters"], serde_json::json!([]));
        assert_eq!(value["results"][0]["listing"]["item"]["frameType"], 2);
        assert_eq!(
            value["results"][0]["listing"]["listing"]["price"]["amount"],
            2.0
        );
    }

    #[test]
    fn discovery_result_accepts_legacy_three_field_json() {
        let legacy: DiscoveryResult = serde_json::from_str(
            r#"{"gamePath":"/games/PoE2","logPath":"/games/PoE2/logs/Client.txt","prefixPath":"/prefix"}"#,
        )
        .unwrap();
        assert_eq!(legacy.game_path, "/games/PoE2");
        assert_eq!(
            legacy.log_path.as_deref(),
            Some("/games/PoE2/logs/Client.txt")
        );
        assert_eq!(legacy.prefix_path.as_deref(), Some("/prefix"));
        assert!(legacy.config_path.is_none());
        assert_eq!(legacy.executable, "");
        assert_eq!(legacy.display_name, "");
    }

    #[test]
    fn discovery_result_round_trips_full_camel_case_shape() {
        let result = DiscoveryResult {
            game_path: "/games/PoE2".to_string(),
            log_path: Some("/games/PoE2/logs/Client.txt".to_string()),
            prefix_path: Some("/prefix".to_string()),
            config_path: Some("/prefix/drive_c/config.ini".to_string()),
            executable: "PathOfExile2.exe".to_string(),
            display_name: "PoE2 (PathOfExile2.exe) — prefix".to_string(),
        };
        let value = serde_json::to_value(&result).unwrap();
        assert_eq!(value["gamePath"], "/games/PoE2");
        assert_eq!(value["prefixPath"], "/prefix");
        assert_eq!(value["configPath"], "/prefix/drive_c/config.ini");
        assert_eq!(value["executable"], "PathOfExile2.exe");
        assert_eq!(value["displayName"], "PoE2 (PathOfExile2.exe) — prefix");
        assert!(value.get("config_path").is_none());
        assert!(value.get("display_name").is_none());
        let back: DiscoveryResult = serde_json::from_value(value).unwrap();
        assert_eq!(back, result);
    }

    #[test]
    fn live_search_config_is_externally_tagged() {
        let config = LiveSearchConfig::Item(ItemSearchConfig {
            item: ParsedItem::new(Rarity::Unique, "Ring", "Gold Ring"),
            selected_mod_indices: HashSet::from([0]),
            base_stats: BaseStatFilters::default(),
            league: "Standard".to_string(),
        });
        let value = serde_json::to_value(&config).unwrap();
        assert!(value.get("item").is_some());
        assert_eq!(value["item"]["selectedModIndices"], serde_json::json!([0]));
        let back: LiveSearchConfig = serde_json::from_value(value).unwrap();
        assert_eq!(back, config);
    }

    #[test]
    fn trade_tab_query_serialises_wire_shape() {
        let query: TradeTabQuery = serde_json::from_str(
            r#"{"query":{"status":{"option":"online"},"type":"Gold Ring","stats":[{"type":"and","filters":[{"id":"explicit.stat_1","value":{"min":10.0},"disabled":false}]}],"filters":{"type_filters":{"filters":{"rarity":{"option":"rare"}}}}},"sort":{"price":"asc"}}"#,
        )
        .unwrap();
        let value = serde_json::to_value(&query).unwrap();
        assert_eq!(value["query"]["type"], "Gold Ring");
        assert!(value["query"]["stats"][0]["filters"][0]["value"]
            .get("max")
            .is_none());
        assert!(value["query"].get("name").is_none());
        assert_eq!(
            value["query"]["filters"]["type_filters"]["filters"]["rarity"]["option"],
            "rare"
        );
    }

    #[test]
    fn sort_criteria_round_trips_single_key_maps() {
        let stat: SortCriteria =
            serde_json::from_str(r#"{"stat.explicit.stat_3299347043":"desc"}"#).unwrap();
        assert_eq!(stat.key, "stat.explicit.stat_3299347043");
        assert_eq!(stat.direction, "desc");
        assert_eq!(
            serde_json::to_string(&stat).unwrap(),
            r#"{"stat.explicit.stat_3299347043":"desc"}"#
        );

        let price: SortCriteria = serde_json::from_str(r#"{"price":"asc"}"#).unwrap();
        assert_eq!(price, SortCriteria::price("asc"));
        assert!(serde_json::from_str::<SortCriteria>("{}").is_err());
    }
}
