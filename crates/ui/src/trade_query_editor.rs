//! Shared trade query kit (port of `UI/TradeQueryEditor.swift` + `Services/TradeTabQuery.swift`):
//! name / dynamic filter / stats panels, stat picker portal and the pure query helpers used by
//! the Trade tab and the Live Search edit sheets.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::prelude::*;
use poe2holder_core::{ParsedItem, Rarity, StatEntry};
use poe2holder_api::{
    BaseStatFilters, FetchedItem, FilterGroup, ItemTypeEntry, ItemTypeGroup, LiveSearchConfig,
    ModMatch, SortCriteria, StatCondition, StatCountValue, StatFilterGroup,
    StatRange, StatusFilter, TradeFilterDef, TradeFilterGroupDef, TradeFilterInputState,
    TradeFilterOptionDef, TradeFilterValue, TradeQueryBody, TradeSearchConfig, TradeStatRow,
    TradeTabQuery,
};
use serde::Deserialize;

use crate::controls::{ButtonKind, PoButton, PoField, PoSelect};
use crate::icons::{Icon, Icons};
use crate::item_kit::{requires_mod_selection, relevant_base_stat_indices, BaseStatFilter};
use crate::primitives::SectionRule;

/// Shared label column width for the Trade tab / Live Search edit query panels.
pub const TRADE_QUERY_LABEL_WIDTH: f64 = 120.0;

static NEXT_STAT_ROW: AtomicU64 = AtomicU64::new(1);
static NEXT_PICKER: AtomicU64 = AtomicU64::new(1);

// MARK: - Pure helpers

/// Parses a trimmed numeric field, rejecting NaN/infinity so JSON encoding cannot fail later.
pub fn parse_number(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let value = trimmed.parse::<f64>().ok()?;
    value.is_finite().then_some(value)
}

pub fn compact_number(value: f64) -> String {
    if value.is_finite() && value == value.round() && value.abs() < 1e15 {
        (value as i64).to_string()
    } else {
        format!("{value}")
    }
}

/// Swift `String.capitalized`.
pub fn capitalize_words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut new_word = true;
    for ch in text.chars() {
        if ch.is_whitespace() {
            out.push(ch);
            new_word = true;
        } else if new_word {
            out.extend(ch.to_uppercase());
            new_word = false;
        } else {
            out.extend(ch.to_lowercase());
        }
    }
    out
}

// MARK: - Filter input state / values

/// Raw filter control values from the Trade tab, keyed by `"groupID.filterID"`.
pub type FilterStates = HashMap<String, TradeFilterInputState>;

pub fn trade_filter_value_is_empty(value: &TradeFilterValue) -> bool {
    value.option.is_none() && value.min.is_none() && value.max.is_none() && value.input.is_none()
}

fn non_empty_text(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Builds a [`TradeFilterValue`] from a `/data/filters` definition plus raw UI strings.
pub fn trade_filter_value(
    def: &TradeFilterDef,
    state: &TradeFilterInputState,
) -> Option<TradeFilterValue> {
    let mut value = TradeFilterValue::default();
    if def.option.is_some() {
        value.option = non_empty_text(state.option.as_deref().unwrap_or(""));
    }
    if def.min_max == Some(true) {
        value.min = parse_number(&state.min);
        value.max = parse_number(&state.max);
    }
    if def.input.is_some() {
        value.input = non_empty_text(&state.input);
    }
    (!trade_filter_value_is_empty(&value)).then_some(value)
}

// MARK: - Stat rows

/// New stat row with a unique id (`TradeStatRow()` in Swift).
pub fn new_stat_row() -> TradeStatRow {
    TradeStatRow {
        id: format!("stat-row-{}", NEXT_STAT_ROW.fetch_add(1, Ordering::Relaxed)),
        stat: None,
        min: String::new(),
        max: String::new(),
    }
}

pub fn stat_modes() -> Vec<String> {
    vec!["and".to_string(), "or".to_string(), "count".to_string()]
}

pub fn stat_mode_title(mode: &str) -> String {
    match mode {
        "and" => "And".to_string(),
        "or" => "Or".to_string(),
        "count" => "Count".to_string(),
        other => capitalize_words(other),
    }
}

// MARK: - Query building

fn trimmed_or_nil(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Single stats group for the rows, or `None` when no row has a stat selected.
pub fn stat_filter_group(
    rows: &[TradeStatRow],
    mode: &str,
    count_min: &str,
) -> Option<StatFilterGroup> {
    let conditions: Vec<StatCondition> = rows
        .iter()
        .filter_map(|row| {
            let stat = row.stat.as_ref()?;
            let min = parse_number(&row.min);
            let max = parse_number(&row.max);
            let value = (min.is_some() || max.is_some()).then_some(StatRange {
                min,
                max,
                option: None,
            });
            Some(StatCondition {
                id: stat.id.clone(),
                value,
                disabled: false,
            })
        })
        .collect();
    if conditions.is_empty() {
        return None;
    }
    let count_value = (mode == "count").then(|| StatCountValue {
        min: count_min.trim().parse::<i64>().unwrap_or(1).max(1),
        max: None,
    });
    Some(StatFilterGroup {
        r#type: mode.to_string(),
        filters: conditions,
        value: count_value,
    })
}

/// Sort direction for Trade tab result cards (`asc` / `desc` on the wire).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
        }
    }
}

/// Active Trade tab result sort. `None` is the default normal request (price asc).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeSort {
    pub key: String,
    pub direction: SortDirection,
}

/// Click cycle: same column Desc -> Asc -> cancel (None); any other column -> Desc.
pub fn next_sort(current: Option<&TradeSort>, key: &str) -> Option<TradeSort> {
    match current {
        Some(current) if current.key == key => match current.direction {
            SortDirection::Desc => Some(TradeSort {
                key: key.to_string(),
                direction: SortDirection::Asc,
            }),
            SortDirection::Asc => None,
        },
        _ => Some(TradeSort {
            key: key.to_string(),
            direction: SortDirection::Desc,
        }),
    }
}

/// Assemble a query from raw UI input, dropping empty values and rows without a stat.
pub fn build_trade_tab_query(
    status: &str,
    name: Option<&str>,
    r#type: Option<&str>,
    stat_rows: &[TradeStatRow],
    stat_mode: &str,
    stat_count_min: &str,
    filters: &BTreeMap<String, BTreeMap<String, TradeFilterValue>>,
    sort: Option<&TradeSort>,
) -> TradeTabQuery {
    let kept: BTreeMap<String, FilterGroup> = filters
        .iter()
        .filter_map(|(group_id, values)| {
            let non_empty: BTreeMap<String, TradeFilterValue> = values
                .iter()
                .filter(|(_, value)| !trade_filter_value_is_empty(value))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            if non_empty.is_empty() {
                None
            } else {
                Some((
                    group_id.clone(),
                    FilterGroup { filters: non_empty },
                ))
            }
        })
        .collect();
    let group = stat_filter_group(stat_rows, stat_mode, stat_count_min);
    TradeTabQuery {
        query: TradeQueryBody {
            status: StatusFilter {
                option: status.to_string(),
            },
            name: trimmed_or_nil(name),
            r#type: trimmed_or_nil(r#type),
            stats: group.map(|group| vec![group]),
            filters: if kept.is_empty() { None } else { Some(kept) },
        },
        sort: match sort {
            Some(sort) => SortCriteria::field(&sort.key, sort.direction.as_str()),
            None => SortCriteria::price("asc"),
        },
    }
}

// MARK: - TradeSearchConfig helpers

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveStatSummary {
    pub label: String,
    pub range: String,
}

/// `/data/filters` equipment filter labels, in definition order.
pub const EQUIPMENT_FILTER_LABELS: [(&str, &str); 15] = [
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

fn humanized_stat_label(id: &str) -> String {
    let text = id
        .split('_')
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

fn bound_rows(label: &str, min: Option<f64>, max: Option<f64>) -> Vec<LiveStatSummary> {
    let mut rows = Vec::new();
    if let Some(value) = min.filter(|value| value.is_finite()) {
        rows.push(LiveStatSummary {
            label: label.to_string(),
            range: format!("Min: {}", compact_number(value)),
        });
    }
    if let Some(value) = max.filter(|value| value.is_finite()) {
        rows.push(LiveStatSummary {
            label: label.to_string(),
            range: format!("Max: {}", compact_number(value)),
        });
    }
    rows
}

/// Query helpers on the wire [`TradeSearchConfig`] DTO.
pub trait TradeSearchConfigExt {
    /// Stat rows that have a selected modifier.
    fn modifier_rows(&self) -> Vec<&TradeStatRow>;
    fn display_title(&self) -> String;
    /// Item card stand-in for this search (name/type/rarity only, no roll data).
    fn display_item(&self) -> ParsedItem;
    /// Selected/changed base stat bounds from `equipment_filters.*`.
    fn base_stat_rows(&self) -> Vec<LiveStatSummary>;
    /// Build the same query the Trade tab sends, using dynamic filter definitions.
    fn build_query(
        &self,
        filter_groups: &[TradeFilterGroupDef],
        seller_account: Option<&str>,
        status_override: Option<&str>,
        sort: Option<&TradeSort>,
    ) -> TradeTabQuery;
}

impl TradeSearchConfigExt for TradeSearchConfig {
    fn modifier_rows(&self) -> Vec<&TradeStatRow> {
        self.stat_rows
            .iter()
            .filter(|row| row.stat.is_some())
            .collect()
    }

    fn display_title(&self) -> String {
        if let Some(name) = self.name.as_deref().filter(|name| !name.is_empty()) {
            return name.to_string();
        }
        if let Some(r#type) = self.r#type.as_deref().filter(|value| !value.is_empty()) {
            return r#type.to_string();
        }
        let trimmed = self.name_input.trim();
        if trimmed.is_empty() {
            "Custom search".to_string()
        } else {
            trimmed.to_string()
        }
    }

    fn display_item(&self) -> ParsedItem {
        let title = self.display_title();
        let base_type = match (&self.name, &self.r#type) {
            (Some(_), Some(r#type)) => r#type.clone(),
            _ => title.clone(),
        };
        ParsedItem::new(self.rarity, title, base_type)
    }

    fn base_stat_rows(&self) -> Vec<LiveStatSummary> {
        let prefix = "equipment_filters.";
        let mut ordered: Vec<(String, String)> = EQUIPMENT_FILTER_LABELS
            .iter()
            .filter(|(key, _)| self.filter_states.contains_key(&format!("{prefix}{key}")))
            .map(|(key, label)| (key.to_string(), label.to_string()))
            .collect();
        let known: HashSet<&str> = EQUIPMENT_FILTER_LABELS
            .iter()
            .map(|(key, _)| *key)
            .collect();
        let mut extras: Vec<String> = self
            .filter_states
            .keys()
            .filter_map(|key| key.strip_prefix(prefix))
            .filter(|key| !known.contains(*key))
            .map(str::to_string)
            .collect();
        extras.sort();
        for id in extras {
            ordered.push((id.clone(), humanized_stat_label(&id)));
        }
        ordered
            .into_iter()
            .flat_map(|(label_key, label)| {
                let Some(state) = self.filter_states.get(&format!("{prefix}{label_key}")) else {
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

    fn build_query(
        &self,
        filter_groups: &[TradeFilterGroupDef],
        seller_account: Option<&str>,
        status_override: Option<&str>,
        sort: Option<&TradeSort>,
    ) -> TradeTabQuery {
        let mut filters: BTreeMap<String, BTreeMap<String, TradeFilterValue>> = BTreeMap::new();
        for group in filter_groups.iter().filter(|group| group.id != "status_filters") {
            let mut values: BTreeMap<String, TradeFilterValue> = BTreeMap::new();
            for def in &group.filters {
                let key = format!("{}.{}", group.id, def.id);
                if let Some(state) = self.filter_states.get(&key) {
                    if let Some(value) = trade_filter_value(def, state) {
                        values.insert(def.id.clone(), value);
                    }
                }
            }
            if !values.is_empty() {
                filters.insert(group.id.clone(), values);
            }
        }
        if let Some(seller) = seller_account
            .map(str::trim)
            .filter(|seller| !seller.is_empty())
        {
            filters
                .entry("trade_filters".to_string())
                .or_default()
                .insert(
                    "account".to_string(),
                    TradeFilterValue {
                        input: Some(seller.to_string()),
                        ..Default::default()
                    },
                );
        }
        build_trade_tab_query(
            status_override.unwrap_or(&self.status),
            self.name.as_deref(),
            self.r#type.as_deref(),
            &self.stat_rows,
            &self.stat_mode,
            &self.stat_count_min,
            &filters,
            sort,
        )
    }
}

/// Reconstruct a Trade search config from a query built by `live_search_import_config`.
pub fn trade_search_config_from_query(
    query: &TradeTabQuery,
    stats_entries: &[StatEntry],
) -> TradeSearchConfig {
    let mut filter_states: FilterStates = HashMap::new();
    if let Some(filters) = &query.query.filters {
        for (group_id, group) in filters {
            for (filter_id, value) in &group.filters {
                filter_states.insert(
                    format!("{group_id}.{filter_id}"),
                    TradeFilterInputState {
                        option: value.option.clone(),
                        min: value.min.map(compact_number).unwrap_or_default(),
                        max: value.max.map(compact_number).unwrap_or_default(),
                        input: value.input.clone().unwrap_or_default(),
                    },
                );
            }
        }
    }
    let mut stat_rows = Vec::new();
    let mut stat_mode = "and".to_string();
    let mut stat_count_min = String::new();
    if let Some(groups) = &query.query.stats {
        if let Some(group) = groups.first() {
            if matches!(group.r#type.as_str(), "and" | "or" | "count") {
                stat_mode = group.r#type.clone();
            }
            if group.r#type == "count" {
                if let Some(value) = &group.value {
                    stat_count_min = value.min.to_string();
                }
            }
            for condition in group.filters.iter().filter(|condition| !condition.disabled) {
                let id = condition.value.as_ref().and_then(|v| v.option).map_or_else(
                    || condition.id.clone(),
                    |option| format!("{}|{option}", condition.id),
                );
                let stat = stats_entries
                    .iter()
                    .find(|entry| entry.id == id)
                    .cloned()
                    .unwrap_or_else(|| StatEntry::new(id.clone(), id, None));
                let mut row = new_stat_row();
                row.stat = Some(stat);
                row.min = condition
                    .value
                    .as_ref()
                    .and_then(|value| value.min)
                    .map(compact_number)
                    .unwrap_or_default();
                row.max = condition
                    .value
                    .as_ref()
                    .and_then(|value| value.max)
                    .map(compact_number)
                    .unwrap_or_default();
                stat_rows.push(row);
            }
        }
    }
    let name_input = query
        .query
        .name
        .clone()
        .or_else(|| query.query.r#type.clone())
        .unwrap_or_default();
    let rarity = if query.query.name.is_some() {
        Rarity::Unique
    } else {
        match filter_states
            .get("type_filters.rarity")
            .and_then(|state| state.option.as_deref())
        {
            Some("magic") => Rarity::Magic,
            Some("rare") => Rarity::Rare,
            Some("unique") => Rarity::Unique,
            Some("gem") => Rarity::Gem,
            _ => Rarity::Normal,
        }
    };
    TradeSearchConfig {
        league: String::new(),
        status: query.query.status.option.clone(),
        name: query.query.name.clone(),
        r#type: query.query.r#type.clone(),
        name_input,
        filter_states,
        stat_rows,
        stat_mode,
        stat_count_min,
        rarity,
    }
}

// MARK: - LiveSearchConfig helpers

/// Shared helpers on the wire [`LiveSearchConfig`] DTO.
pub trait LiveSearchConfigExt {
    fn league(&self) -> &str;
    fn display_title(&self) -> String;
    fn display_item(&self) -> ParsedItem;
    /// Selected/changed base stat bounds (item plan for item entries, equipment filters for trade).
    fn base_stat_rows(&self) -> Vec<LiveStatSummary>;
}

impl LiveSearchConfigExt for LiveSearchConfig {
    fn league(&self) -> &str {
        match self {
            LiveSearchConfig::Trade(config) => &config.league,
            LiveSearchConfig::Item(config) => &config.league,
        }
    }

    fn display_title(&self) -> String {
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

    fn display_item(&self) -> ParsedItem {
        match self {
            LiveSearchConfig::Trade(config) => config.display_item(),
            LiveSearchConfig::Item(config) => config.item.clone(),
        }
    }

    fn base_stat_rows(&self) -> Vec<LiveStatSummary> {
        match self {
            LiveSearchConfig::Trade(config) => config.base_stat_rows(),
            LiveSearchConfig::Item(config) => {
                if !requires_mod_selection(&config.item) {
                    return Vec::new();
                }
                let fields: [(&str, Option<&poe2holder_api::RangeFilter>); 11] = [
                    (BaseStatFilter::LABELS[0], config.base_stats.dps.as_ref()),
                    (BaseStatFilter::LABELS[1], config.base_stats.pdps.as_ref()),
                    (BaseStatFilter::LABELS[2], config.base_stats.edps.as_ref()),
                    (BaseStatFilter::LABELS[3], config.base_stats.ar.as_ref()),
                    (BaseStatFilter::LABELS[4], config.base_stats.ev.as_ref()),
                    (BaseStatFilter::LABELS[5], config.base_stats.es.as_ref()),
                    (BaseStatFilter::LABELS[6], config.base_stats.crit.as_ref()),
                    (BaseStatFilter::LABELS[7], config.base_stats.aps.as_ref()),
                    (BaseStatFilter::LABELS[8], config.base_stats.ward.as_ref()),
                    (BaseStatFilter::LABELS[9], config.base_stats.block.as_ref()),
                    (BaseStatFilter::LABELS[10], config.base_stats.spirit.as_ref()),
                ];
                fields
                    .into_iter()
                    .flat_map(|(label, range)| {
                        bound_rows(
                            label,
                            range.and_then(|range| range.min),
                            range.and_then(|range| range.max),
                        )
                    })
                    .collect()
            }
        }
    }
}

/// Maps stored base-stat filters to the 11 editable rows in `BaseStatFilter::LABELS` order.
pub fn base_stat_filters_to_rows(filters: &BaseStatFilters) -> Vec<BaseStatFilter> {
    let ranges = [
        &filters.dps,
        &filters.pdps,
        &filters.edps,
        &filters.ar,
        &filters.ev,
        &filters.es,
        &filters.crit,
        &filters.aps,
        &filters.ward,
        &filters.block,
        &filters.spirit,
    ];
    ranges
        .into_iter()
        .map(|range| BaseStatFilter {
            min: range
                .as_ref()
                .and_then(|range| range.min)
                .map(compact_number)
                .unwrap_or_default(),
            max: range
                .as_ref()
                .and_then(|range| range.max)
                .map(compact_number)
                .unwrap_or_default(),
            enabled: true,
        })
        .collect()
}

/// Editable rows for an item: stats present on the item plus any row with a stored bound.
pub fn editable_base_stat_indices(item: &ParsedItem, rows: &[BaseStatFilter]) -> Vec<usize> {
    let mut indices: BTreeSet<usize> = relevant_base_stat_indices(Some(item)).into_iter().collect();
    for (index, row) in rows.iter().enumerate() {
        if !row.min.is_empty() || !row.max.is_empty() {
            indices.insert(index);
        }
    }
    indices.into_iter().collect()
}

// MARK: - Trade result display (TradeTabQuery.swift)

/// Strips PoE trade markup: `[Display|Shown]` → `Shown`, `[Word]` → `Word`.
pub fn strip_poe_trade_markup(text: &str) -> String {
    if !text.contains('[') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text.as_bytes()[i] == b'[' {
            if let Some(rel_end) = text[i + 1..].find(']') {
                let end = i + 1 + rel_end;
                let content = &text[i + 1..end];
                let shown = match content.find('|') {
                    Some(pipe) => &content[pipe + 1..],
                    None => content,
                };
                out.push_str(shown);
                i = end + 1;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Lowercased mod text with trade markup stripped and numeric rolls collapsed to `#`.
pub fn normalized_mod_text(text: &str) -> String {
    let stripped = strip_poe_trade_markup(text).to_lowercase();
    let mut replaced = String::with_capacity(stripped.len());
    let mut i = 0;
    while i < stripped.len() {
        let byte = stripped.as_bytes()[i];
        if byte.is_ascii_digit() {
            while i < stripped.len() && stripped.as_bytes()[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < stripped.len()
                && stripped.as_bytes()[i] == b'.'
                && stripped.as_bytes()[i + 1].is_ascii_digit()
            {
                i += 1;
                while i < stripped.len() && stripped.as_bytes()[i].is_ascii_digit() {
                    i += 1;
                }
            }
            replaced.push('#');
        } else {
            let ch = stripped[i..].chars().next().unwrap();
            replaced.push(ch);
            i += ch.len_utf8();
        }
    }
    replaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One group of modifiers shown on a fetched item card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeModGroup {
    pub label: Option<&'static str>,
    pub mods: Vec<String>,
    /// Tier per mod, aligned with `mods` (`None` when the listing carries no tier).
    pub tiers: Vec<Option<i32>>,
    /// Trade sort hash per mod, aligned with `mods` (`None` when the listing carries no hash).
    pub hashes: Vec<Option<String>>,
}

/// Item name, falling back to type line then base type when the name is empty.
pub fn trade_display_name(item: &FetchedItem) -> String {
    let trimmed_name = item.name.as_deref().map(str::trim).unwrap_or("");
    if !trimmed_name.is_empty() {
        return strip_poe_trade_markup(trimmed_name);
    }
    for fallback in [item.type_line.as_deref(), item.base_type.as_deref()]
        .into_iter()
        .flatten()
    {
        let trimmed = fallback.trim();
        if !trimmed.is_empty() {
            return strip_poe_trade_markup(trimmed);
        }
    }
    "Unknown".to_string()
}

/// Non-empty mod groups in tooltip order; explicit mods are unlabeled, others carry a tag.
pub fn trade_mod_groups(item: &FetchedItem) -> Vec<TradeModGroup> {
    let groups: [(Option<&'static str>, &str, &Option<Vec<String>>); 8] = [
        (Some("Implicit"), "implicitMods", &item.implicit_mods),
        (Some("Enchant"), "enchantMods", &item.enchant_mods),
        (Some("Rune"), "runeMods", &item.rune_mods),
        (None, "explicitMods", &item.explicit_mods),
        (Some("Fractured"), "fracturedMods", &item.fractured_mods),
        (Some("Crafted"), "craftedMods", &item.crafted_mods),
        (Some("Desecrated"), "desecratedMods", &item.desecrated_mods),
        (Some("Mutated"), "mutatedMods", &item.mutated_mods),
    ];
    groups
        .into_iter()
        .filter_map(|(label, key, raw_mods)| {
            let tiers = item.mod_tiers.as_ref().and_then(|map| map.get(key));
            let hashes = item.mod_hashes.as_ref().and_then(|map| map.get(key));
            let mut mods = Vec::new();
            let mut aligned_tiers = Vec::new();
            let mut aligned_hashes = Vec::new();
            for (index, line) in raw_mods.iter().flatten().enumerate() {
                let line = strip_poe_trade_markup(line);
                if line.is_empty() {
                    continue;
                }
                mods.push(line);
                aligned_tiers.push(tiers.and_then(|tiers| tiers.get(index).copied().flatten()));
                aligned_hashes.push(
                    hashes
                        .and_then(|hashes| hashes.get(index))
                        .cloned()
                        .flatten(),
                );
            }
            (!mods.is_empty()).then_some(TradeModGroup {
                label,
                mods,
                tiers: aligned_tiers,
                hashes: aligned_hashes,
            })
        })
        .collect()
}

/// Listing mods not covered by the enabled search filters, for mod-filtered searches
/// (exact unique/currency/gem searches pass no matches and intentionally show none).
pub fn extra_listing_mods(item: &FetchedItem, matched: &[ModMatch]) -> Vec<String> {
    if matched.is_empty() {
        return Vec::new();
    }
    let mut selected = HashSet::new();
    for matched in matched.iter().filter(|matched| matched.result.confidence >= 0.5) {
        selected.insert(normalized_mod_text(&matched.r#mod.text));
        selected.insert(normalized_mod_text(&matched.result.text));
    }
    let mut seen = HashSet::new();
    let mut extra = Vec::new();
    for group in trade_mod_groups(item) {
        for line in group.mods {
            let normalized = normalized_mod_text(&line);
            if selected.contains(&normalized) {
                continue;
            }
            if seen.insert(normalized) {
                extra.push(line);
            }
        }
    }
    extra
}

// MARK: - Item name resolution

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedItemName {
    pub name: Option<String>,
    pub r#type: Option<String>,
}

/// Maps typed item text to the trade API's `name` (unique name) and/or `type`
/// (base/currency type). Exact case-insensitive match on unique name, display text or type.
pub fn resolve_item_name(text: &str, groups: &[ItemTypeGroup]) -> Option<ResolvedItemName> {
    let query = text.trim().to_lowercase();
    if query.is_empty() {
        return None;
    }
    let entries: Vec<&ItemTypeEntry> = groups.iter().flat_map(|group| group.entries.iter()).collect();
    let lower = |value: &Option<String>| value.as_deref().unwrap_or("").to_lowercase();

    let named: Vec<&&ItemTypeEntry> = entries
        .iter()
        .filter(|entry| lower(&entry.name) == query)
        .collect();
    if let Some(first) = named.first() {
        if let Some(name) = first.name.clone() {
            // name-only search is accepted by trade2 and covers all base-type variants of a unique.
            let types: HashSet<Option<String>> = named
                .iter()
                .filter_map(|entry| entry.r#type.clone())
                .map(Some)
                .collect();
            let r#type = if types.len() == 1 {
                first.r#type.clone()
            } else {
                None
            };
            return Some(ResolvedItemName {
                name: Some(name),
                r#type,
            });
        }
    }
    if let Some(entry) = entries.iter().find(|entry| lower(&entry.text) == query) {
        return Some(ResolvedItemName {
            name: entry.name.clone(),
            r#type: entry.r#type.clone(),
        });
    }
    if let Some(entry) = entries.iter().find(|entry| lower(&entry.r#type) == query) {
        if let Some(r#type) = entry.r#type.clone() {
            return Some(ResolvedItemName {
                name: None,
                r#type: Some(r#type),
            });
        }
    }
    None
}

pub fn item_name_error(input: &str) -> String {
    format!(
        "No item named \"{input}\". Enter an exact item name or base type (e.g. Exalted Orb, Gold Ring)."
    )
}

/// Card rarity for a typed item name/type: uniques by resolved name, currency by group, else normal.
pub fn display_rarity(input: &str, groups: &[ItemTypeGroup]) -> Rarity {
    let Some(resolved) = resolve_item_name(input, groups) else {
        return Rarity::Normal;
    };
    if resolved.name.is_some() {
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
            [entry.text.as_deref(), entry.r#type.as_deref(), entry.name.as_deref()]
                .into_iter()
                .flatten()
                .map(str::to_lowercase)
                .any(|value| value == query)
        });
        if matched {
            return Rarity::Currency;
        }
    }
    Rarity::Normal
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

// MARK: - Edited trade name resolution

/// Resolved name/type fields after editing a Live Search trade entry's Name / Type field.
#[derive(Debug, Clone, PartialEq)]
pub struct EditedTradeName {
    pub name: Option<String>,
    pub r#type: Option<String>,
    pub name_input: String,
    pub rarity: Rarity,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EditedTradeNameResult {
    Success(EditedTradeName),
    Failure(String),
}

/// Keeps stored name/type/rarity while the input is unchanged (imported waystone/magic/gem
/// configs); otherwise re-resolves the typed item via `/data/items` like the Trade tab.
pub fn resolve_edited_trade_name(
    original: &TradeSearchConfig,
    input: &str,
    groups: &[ItemTypeGroup],
) -> EditedTradeNameResult {
    let trimmed = input.trim();
    if trimmed == original.name_input.trim() {
        return EditedTradeNameResult::Success(EditedTradeName {
            name: original.name.clone(),
            r#type: original.r#type.clone(),
            name_input: trimmed.to_string(),
            rarity: original.rarity,
        });
    }
    if trimmed.is_empty() {
        return EditedTradeNameResult::Success(EditedTradeName {
            name: None,
            r#type: None,
            name_input: String::new(),
            rarity: display_rarity(trimmed, groups),
        });
    }
    match resolve_item_name(trimmed, groups) {
        None => EditedTradeNameResult::Failure(item_name_error(trimmed)),
        Some(resolved) => EditedTradeNameResult::Success(EditedTradeName {
            name: resolved.name,
            r#type: resolved.r#type,
            name_input: trimmed.to_string(),
            rarity: display_rarity(trimmed, groups),
        }),
    }
}

// MARK: - Status filter helpers

pub fn trade_status_def(groups: &[TradeFilterGroupDef]) -> Option<&TradeFilterDef> {
    groups
        .iter()
        .find(|group| group.id == "status_filters")
        .and_then(|group| group.filters.iter().find(|def| def.id == "status"))
}

pub fn trade_status_options(groups: &[TradeFilterGroupDef]) -> Vec<String> {
    let ids: Vec<String> = trade_status_def(groups)
        .and_then(|def| def.option.as_ref())
        .map(|option| {
            option
                .options
                .iter()
                .filter_map(|option| option.id.clone())
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() {
        vec!["online".to_string(), "any".to_string()]
    } else {
        ids
    }
}

pub fn trade_status_title(id: &str, groups: &[TradeFilterGroupDef]) -> String {
    trade_status_def(groups)
        .and_then(|def| def.option.as_ref())
        .and_then(|option| {
            option
                .options
                .iter()
                .find(|option| option.id.as_deref() == Some(id))
        })
        .and_then(|option| option.text.clone())
        .unwrap_or_else(|| capitalize_words(id))
}

fn filter_option_values(option: &TradeFilterOptionDef) -> (Vec<String>, Vec<String>) {
    let mut seen = HashSet::new();
    let mut values = Vec::new();
    let mut labels = Vec::new();
    for entry in &option.options {
        let value = entry.id.clone().unwrap_or_default();
        if seen.insert(value.clone()) {
            let label = entry
                .text
                .clone()
                .or_else(|| entry.id.clone())
                .unwrap_or_else(|| "Any".to_string());
            values.push(value);
            labels.push(label);
        }
    }
    (values, labels)
}

fn option_title(selection: Option<&String>, option: &TradeFilterOptionDef) -> String {
    option
        .options
        .iter()
        .find(|entry| entry.id.as_ref() == selection)
        .and_then(|entry| entry.text.clone())
        .or_else(|| selection.cloned())
        .unwrap_or_else(|| "Any".to_string())
}

// MARK: - Name / type panel

#[component]
pub fn TradeNamePanel(item_name: String, on_input: EventHandler<String>) -> Element {
    rsx! {
        div { class: "po-panel trade-query-panel",
            SectionRule { title: "Item" }
            div { class: "trade-query-row",
                span { class: "trade-query-label", "Name or type" }
                PoField {
                    class: "trade-query-name-field".to_string(),
                    aria_label: "Item name or base type".to_string(),
                    placeholder: "Exalted Orb, Astramentis, Gold Ring".to_string(),
                    value: item_name,
                    oninput: move |value| on_input.call(value),
                }
            }
            span {
                class: "trade-query-hint",
                "Enter the exact item name or base type"
            }
        }
    }
}

// MARK: - Dynamic filter group panel

fn trade_filter_min_max_fields(
    key: &str,
    state: &TradeFilterInputState,
    on_state_change: EventHandler<(String, TradeFilterInputState)>,
) -> (Element, Element) {
    let min_key = key.to_string();
    let min_state = state.clone();
    let min_field = rsx! {
        PoField {
            class: "trade-query-minmax-field".to_string(),
            aria_label: "Min".to_string(),
            placeholder: "Min".to_string(),
            numeric: true,
            value: state.min.clone(),
            oninput: move |value: String| {
                let mut next = min_state.clone();
                next.min = value;
                on_state_change.call((min_key.clone(), next));
            },
        }
    };
    let max_key = key.to_string();
    let max_state = state.clone();
    let max_field = rsx! {
        PoField {
            class: "trade-query-minmax-field".to_string(),
            aria_label: "Max".to_string(),
            placeholder: "Max".to_string(),
            numeric: true,
            value: state.max.clone(),
            oninput: move |value: String| {
                let mut next = max_state.clone();
                next.max = value;
                on_state_change.call((max_key.clone(), next));
            },
        }
    };
    (min_field, max_field)
}

fn trade_filter_row(
    def: &TradeFilterDef,
    key: String,
    state: TradeFilterInputState,
    on_state_change: EventHandler<(String, TradeFilterInputState)>,
) -> Element {
    let label = def.text.clone().unwrap_or_else(|| def.id.clone());
    let mut controls: Vec<Element> = Vec::new();
    if let Some(input) = &def.input {
        let input_key = key.clone();
        let input_state = state.clone();
        controls.push(rsx! {
            PoField {
                class: "trade-query-field".to_string(),
                aria_label: label.clone(),
                placeholder: input.placeholder.clone().unwrap_or_default(),
                value: state.input.clone(),
                oninput: move |value: String| {
                    let mut next = input_state.clone();
                    next.input = value;
                    on_state_change.call((input_key.clone(), next));
                },
            }
        });
    } else if let Some(option) = &def.option {
        let (values, labels) = filter_option_values(option);
        let selected_value = state.option.clone().unwrap_or_default();
        let display = option_title(state.option.as_ref(), option);
        let select_key = key.clone();
        let select_state = state.clone();
        controls.push(rsx! {
            PoSelect {
                class: "trade-query-option-select".to_string(),
                options: values,
                labels,
                display,
                value: selected_value,
                aria_label: label.clone(),
                onchange: move |value: String| {
                    let mut next = select_state.clone();
                    next.option = if value.is_empty() { None } else { Some(value.clone()) };
                    on_state_change.call((select_key.clone(), next));
                },
            }
        });
        if def.min_max == Some(true) {
            let (min_field, max_field) = trade_filter_min_max_fields(&key, &state, on_state_change);
            controls.push(min_field);
            controls.push(max_field);
        }
    } else if def.min_max == Some(true) {
        let (min_field, max_field) = trade_filter_min_max_fields(&key, &state, on_state_change);
        controls.push(min_field);
        controls.push(max_field);
    }
    rsx! {
        div { class: "trade-query-row",
            span { class: "trade-query-label", "{label}" }
            for control in controls {
                {control}
            }
        }
    }
}

#[component]
pub fn TradeFilterPanel(
    group: TradeFilterGroupDef,
    filter_states: FilterStates,
    on_state_change: EventHandler<(String, TradeFilterInputState)>,
) -> Element {
    let title = group.title.clone().unwrap_or_else(|| group.id.clone());
    let rows: Vec<Element> = group
        .filters
        .iter()
        .map(|def| {
            let key = format!("{}.{}", group.id, def.id);
            let state = filter_states.get(&key).cloned().unwrap_or_default();
            trade_filter_row(def, key, state, on_state_change)
        })
        .collect();
    rsx! {
        div { class: "po-panel trade-query-panel",
            SectionRule { title }
            for row in rows {
                {row}
            }
        }
    }
}

// MARK: - Stats / modifiers panel

/// Small muted tag naming a stat's source type (Explicit / Implicit / Pseudo / ...).
#[component]
pub fn StatTypeTag(#[props(default)] r#type: Option<String>) -> Element {
    let Some(text) = r#type
        .filter(|value| !value.is_empty())
        .map(|value| capitalize_words(&value))
    else {
        return rsx! {};
    };
    rsx! {
        span { class: "stat-type-tag", "{text}" }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PickerRect {
    left: f64,
    top: f64,
    bottom: f64,
    #[allow(dead_code)]
    width: f64,
    viewport_height: f64,
    viewport_width: f64,
}

fn search_stats(stats: &[StatEntry], query: &str) -> Vec<StatEntry> {
    let query = poe2holder_core::StatTemplates::normalize(query);
    if query.is_empty() {
        return stats.iter().take(50).cloned().collect();
    }
    let mut results = Vec::new();
    for stat in stats {
        let text = poe2holder_core::StatTemplates::normalize(&stat.text);
        let group = stat.r#type.as_deref().unwrap_or_default();
        if query
            .split_whitespace()
            .all(|term| text.contains(term) || group.contains(term))
        {
            results.push((text != query, !text.contains(&query), stat));
        }
    }
    results.sort_by_key(|(different, partial, _)| (*different, *partial));
    results
        .into_iter()
        .take(100)
        .map(|(_, _, stat)| stat.clone())
        .collect()
}

/// Searchable list of trade stats shown in the stat row's portal popover (`StatPickerView`).
#[component]
fn StatPickerView(
    trigger_id: String,
    stats: Vec<StatEntry>,
    on_select: EventHandler<StatEntry>,
    on_close: EventHandler<()>,
) -> Element {
    let mut query = use_signal(String::new);
    let mut rect = use_signal(|| None::<PickerRect>);

    {
        let trigger_id = trigger_id.clone();
        use_effect(move || {
            let target = trigger_id.clone();
            spawn(async move {
                let js = format!(
                    r#"const el = document.getElementById("{target}");
if (el) {{
  const r = el.getBoundingClientRect();
  dioxus.send({{ left: r.left, top: r.top, bottom: r.bottom, width: r.width, viewportWidth: window.innerWidth, viewportHeight: window.innerHeight }});
}}"#
                );
                let mut eval = document::eval(&js);
                if let Ok(measured) = eval.recv::<PickerRect>().await {
                    rect.set(Some(measured));
                }
            });
        });
    }

    // Escape closes the portal (the selector stays mounted for this popover lifetime).
    use_effect(move || {
        spawn(async move {
            let js = r#"const onKey = (e) => { try { dioxus.send(e.key); } catch (err) {} };
window.addEventListener('keydown', onKey);
for (;;) {
  try { await dioxus.recv(); } catch (e) { window.removeEventListener('keydown', onKey); break; }
}
"#;
            let mut eval = document::eval(js);
            while let Ok(key) = eval.recv::<String>().await {
                if key == "Escape" {
                    on_close.call(());
                    break;
                }
            }
        });
    });

    let list = search_stats(&stats, &query());

    let (left, top) = match rect() {
        Some(r) => {
            let est_h = 316.0;
            let left = r.left.clamp(8.0, (r.viewport_width - 328.0).max(8.0));
            let top = if r.bottom + 2.0 + est_h <= r.viewport_height - 4.0 {
                r.bottom + 2.0
            } else {
                (r.top - 2.0 - est_h).max(4.0)
            };
            (left, top)
        }
        None => (8.0, 40.0),
    };
    let style = format!("left: {left}px; top: {top}px;");
    let rows: Vec<Element> = list
        .iter()
        .enumerate()
        .map(|(index, stat)| {
            let stat_for_click = stat.clone();
            rsx! {
                button {
                    key: "{index}",
                    r#type: "button",
                    class: "stat-picker__row",
                    onclick: move |_| on_select.call(stat_for_click.clone()),
                    span { class: "stat-picker__text", "{stat.text}" }
                    StatTypeTag { r#type: stat.r#type.clone() }
                }
            }
        })
        .collect();

    rsx! {
        div { class: "stat-picker-backdrop", onclick: move |_| on_close.call(()) }
        div {
            class: "stat-picker",
            style: "{style}",
            role: "dialog",
            "aria-label": "Choose stat",
            PoField {
                aria_label: "Search stats".to_string(),
                placeholder: "Search stats".to_string(),
                value: query(),
                oninput: move |value| query.set(value),
            }
            div { class: "po-well stat-picker__list",
                if list.is_empty() {
                    span { class: "stat-picker__empty", "No matching stats" }
                } else {
                    for row in rows {
                        {row}
                    }
                }
            }
        }
    }
}

/// One stat filter row: picker button (portal with search), min/max fields and remove button.
#[component]
pub fn StatRowView(
    row: TradeStatRow,
    stats: Vec<StatEntry>,
    on_change: EventHandler<TradeStatRow>,
    on_remove: EventHandler<()>,
) -> Element {
    let mut showing_picker = use_signal(|| false);
    let picker_id = use_hook(|| format!("stat-picker-{}", NEXT_PICKER.fetch_add(1, Ordering::Relaxed)));
    let has_stat = row.stat.is_some();
    let stat_text = row
        .stat
        .as_ref()
        .map(|stat| stat.text.clone())
        .unwrap_or_else(|| "Choose stat".to_string());
    let stat_type = row.stat.as_ref().and_then(|stat| stat.r#type.clone());
    let text_class = if has_stat {
        "stat-row__stat-text"
    } else {
        "stat-row__stat-text stat-row__stat-text--placeholder"
    };
    let row_for_min = row.clone();
    let row_for_max = row.clone();
    let row_for_pick = row.clone();
    let on_pick = move |stat: StatEntry| {
        let mut next = row_for_pick.clone();
        next.stat = Some(stat);
        on_change.call(next);
        showing_picker.set(false);
    };
    let picker_id_for_view = picker_id.clone();

    rsx! {
        div { class: "po-well stat-row",
            div { class: "stat-row__top",
                button {
                    id: "{picker_id}",
                    r#type: "button",
                    class: "po-well stat-row__picker",
                    "aria-label": "Choose stat",
                    "aria-haspopup": "dialog",
                    "aria-expanded": if showing_picker() { "true" } else { "false" },
                    onclick: move |_| showing_picker.set(!showing_picker()),
                    span { class: "{text_class}", "{stat_text}" }
                    StatTypeTag { r#type: stat_type }
                    Icon {
                        name: Icons::ChevronDown,
                        size: 16,
                        class: "stat-row__chevron".to_string(),
                    }
                }
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
                    class: "stat-row__remove".to_string(),
                    aria_label: Some("Remove stat".to_string()),
                    onclick: move |_| on_remove.call(()),
                    Icon { name: Icons::Xmark, size: 16 }
                }
            }
            div { class: "stat-row__range",
                PoField {
                    class: "stat-row__field".to_string(),
                    aria_label: "Min".to_string(),
                    placeholder: "Min".to_string(),
                    numeric: true,
                    value: row.min.clone(),
                    oninput: move |value: String| {
                        let mut next = row_for_min.clone();
                        next.min = value;
                        on_change.call(next);
                    },
                }
                PoField {
                    class: "stat-row__field".to_string(),
                    aria_label: "Max".to_string(),
                    placeholder: "Max".to_string(),
                    numeric: true,
                    value: row.max.clone(),
                    oninput: move |value: String| {
                        let mut next = row_for_max.clone();
                        next.max = value;
                        on_change.call(next);
                    },
                }
            }
            if showing_picker() {
                StatPickerView {
                    trigger_id: picker_id_for_view,
                    stats,
                    on_select: on_pick,
                    on_close: move |_| showing_picker.set(false),
                }
            }
        }
    }
}

#[component]
pub fn TradeStatsPanel(
    stats: Vec<StatEntry>,
    stat_rows: Vec<TradeStatRow>,
    stat_mode: String,
    stat_count_min: String,
    on_rows_change: EventHandler<Vec<TradeStatRow>>,
    on_mode_change: EventHandler<String>,
    on_count_min_change: EventHandler<String>,
) -> Element {
    let is_count = stat_mode == "count";
    let mode_display = stat_mode_title(&stat_mode);
    let row_nodes: Vec<Element> = stat_rows
        .iter()
        .map(|row| {
            let row_key = row.id.clone();
            let remove_id = row.id.clone();
            let rows_for_change = stat_rows.clone();
            let rows_for_remove = stat_rows.clone();
            rsx! {
                StatRowView {
                    key: "{row_key}",
                    row: row.clone(),
                    stats: stats.clone(),
                    on_change: move |updated: TradeStatRow| {
                        let next = rows_for_change
                            .iter()
                            .map(|candidate| {
                                if candidate.id == updated.id {
                                    updated.clone()
                                } else {
                                    candidate.clone()
                                }
                            })
                            .collect();
                        on_rows_change.call(next);
                    },
                    on_remove: move |_| {
                        let next = rows_for_remove
                            .iter()
                            .filter(|candidate| candidate.id != remove_id)
                            .cloned()
                            .collect();
                        on_rows_change.call(next);
                    },
                }
            }
        })
        .collect();
    let rows_for_add = stat_rows.clone();
    let add_stat = move |_| {
        let mut next = rows_for_add.clone();
        next.push(new_stat_row());
        on_rows_change.call(next);
    };

    rsx! {
        div { class: "po-panel trade-query-panel",
            SectionRule { title: "Stats / modifiers" }
            div { class: "trade-query-row",
                span { class: "trade-query-label", "Match" }
                div { class: "trade-stats__mode",
                    PoSelect {
                        options: stat_modes(),
                        labels: vec![
                            "And".to_string(),
                            "Or".to_string(),
                            "Count".to_string(),
                        ],
                        display: mode_display,
                        value: stat_mode.clone(),
                        aria_label: "Stat match mode".to_string(),
                        onchange: move |value| on_mode_change.call(value),
                    }
                }
                if is_count {
                    span { class: "trade-stats__count-label", "Min" }
                    PoField {
                        class: "trade-stats__count-field".to_string(),
                        aria_label: "Minimum matching stats".to_string(),
                        placeholder: "1".to_string(),
                        numeric: true,
                        value: stat_count_min,
                        oninput: move |value| on_count_min_change.call(value),
                    }
                }
                span { class: "trade-query-spacer" }
            }
            for node in row_nodes {
                {node}
            }
            PoButton {
                kind: ButtonKind::Secondary,
                compact: true,
                class: "trade-stats__add".to_string(),
                onclick: add_stat,
                Icon { name: Icons::Plus, size: 16 }
                "Add stat"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use poe2holder_core::{Mod, ModType};
    use poe2holder_api::{ModMatchResult, TradeFilterOption};

    fn stat(id: &str, text: &str, r#type: Option<&str>) -> StatEntry {
        StatEntry::new(id, text, r#type)
    }

    fn groups() -> Vec<ItemTypeGroup> {
        vec![
            ItemTypeGroup {
                id: "currency".to_string(),
                label: "Currency".to_string(),
                entries: vec![ItemTypeEntry {
                    r#type: Some("Exalted Orb".to_string()),
                    text: Some("Exalted Orb".to_string()),
                    name: None,
                }],
            },
            ItemTypeGroup {
                id: "unique".to_string(),
                label: "Unique".to_string(),
                entries: vec![ItemTypeEntry {
                    r#type: Some("Stellar Amulet".to_string()),
                    text: Some("Astramentis Stellar Amulet".to_string()),
                    name: Some("Astramentis".to_string()),
                }],
            },
            ItemTypeGroup {
                id: "accessory".to_string(),
                label: "Accessory".to_string(),
                entries: vec![ItemTypeEntry {
                    r#type: Some("Gold Ring".to_string()),
                    text: Some("Gold Ring".to_string()),
                    name: None,
                }],
            },
        ]
    }

    #[test]
    fn strip_trade_markup_matches_swift_examples() {
        assert_eq!(strip_poe_trade_markup("no markup"), "no markup");
        assert_eq!(strip_poe_trade_markup("[Cold|Cold] Damage"), "Cold Damage");
        assert_eq!(
            strip_poe_trade_markup("Adds [1|5] to [10|20] [Fire|Fire] Damage"),
            "Adds 5 to 20 Fire Damage"
        );
        assert_eq!(strip_poe_trade_markup("[Word]"), "Word");
        // Unclosed brackets and pipes outside brackets stay untouched.
        assert_eq!(strip_poe_trade_markup("[unclosed"), "[unclosed");
        assert_eq!(strip_poe_trade_markup("a|b"), "a|b");
        // Unicode around the markup survives (byte-safe scanning).
        assert_eq!(strip_poe_trade_markup("é [x|y] ø"), "é y ø");
    }

    #[test]
    fn normalized_mod_text_strips_markup_lowercases_and_collapses_rolls() {
        assert_eq!(
            normalized_mod_text("+[5|10]% to [Fire|Fire] Resistance"),
            "+#% to fire resistance"
        );
        assert_eq!(normalized_mod_text("  Adds  10.5 to 20  Physical Damage "), "adds # to # physical damage");
        assert_eq!(normalized_mod_text("+80 to maximum Life"), "+# to maximum life");
        assert_eq!(normalized_mod_text("no numbers"), "no numbers");
    }

    #[test]
    fn item_name_resolution_handles_name_text_type_and_errors() {
        let groups = groups();
        let resolved = resolve_item_name("astramentis", &groups).unwrap();
        assert_eq!(resolved.name.as_deref(), Some("Astramentis"));
        assert_eq!(resolved.r#type.as_deref(), Some("Stellar Amulet"));

        let by_text = resolve_item_name("Astramentis Stellar Amulet", &groups).unwrap();
        assert_eq!(by_text.name.as_deref(), Some("Astramentis"));
        assert_eq!(by_text.r#type.as_deref(), Some("Stellar Amulet"));

        let by_type = resolve_item_name("  gold ring ", &groups).unwrap();
        assert_eq!(by_type.name, None);
        assert_eq!(by_type.r#type.as_deref(), Some("Gold Ring"));

        assert!(resolve_item_name("", &groups).is_none());
        assert!(resolve_item_name("Nope", &groups).is_none());
        assert_eq!(
            item_name_error("Nope"),
            "No item named \"Nope\". Enter an exact item name or base type (e.g. Exalted Orb, Gold Ring)."
        );
    }

    #[test]
    fn display_rarity_matches_resolution_groups() {
        let groups = groups();
        assert_eq!(display_rarity("Astramentis", &groups), Rarity::Unique);
        assert_eq!(display_rarity("Exalted Orb", &groups), Rarity::Currency);
        assert_eq!(display_rarity("Gold Ring", &groups), Rarity::Normal);
        assert_eq!(display_rarity("Unknown", &groups), Rarity::Normal);
    }

    #[test]
    fn edited_trade_name_keeps_stored_fields_while_unchanged() {
        let groups = groups();
        let original = TradeSearchConfig {
            league: "Standard".to_string(),
            status: "any".to_string(),
            name: None,
            r#type: None,
            name_input: "Tier 15 Waystone".to_string(),
            filter_states: HashMap::new(),
            stat_rows: Vec::new(),
            stat_mode: "and".to_string(),
            stat_count_min: String::new(),
            rarity: Rarity::Waystone,
        };
        match resolve_edited_trade_name(&original, "  Tier 15 Waystone  ", &groups) {
            EditedTradeNameResult::Success(result) => {
                assert_eq!(result.name, None);
                assert_eq!(result.r#type, None);
                assert_eq!(result.name_input, "Tier 15 Waystone");
                assert_eq!(result.rarity, Rarity::Waystone);
            }
            EditedTradeNameResult::Failure(_) => panic!("unchanged input should keep stored fields"),
        }
        match resolve_edited_trade_name(&original, "Astramentis", &groups) {
            EditedTradeNameResult::Success(result) => {
                assert_eq!(result.name.as_deref(), Some("Astramentis"));
                assert_eq!(result.rarity, Rarity::Unique);
            }
            EditedTradeNameResult::Failure(_) => panic!("known item should resolve"),
        }
        match resolve_edited_trade_name(&original, "", &groups) {
            EditedTradeNameResult::Success(result) => {
                assert_eq!(result.name_input, "");
                assert_eq!(result.rarity, Rarity::Normal);
            }
            EditedTradeNameResult::Failure(_) => panic!("empty input clears the name"),
        }
        assert_eq!(
            resolve_edited_trade_name(&original, "Nope", &groups),
            EditedTradeNameResult::Failure(item_name_error("Nope"))
        );
    }

    #[test]
    fn extra_listing_mods_diffs_matched_against_listing_mods() {
        let item = FetchedItem {
            explicit_mods: Some(vec![
                "+10 to maximum Life".to_string(),
                "+25% to Fire Resistance".to_string(),
                "+10 to maximum Life".to_string(),
            ]),
            implicit_mods: Some(vec!["+5 to all Attributes".to_string()]),
            ..Default::default()
        };
        // No matches → exact searches show nothing.
        assert!(extra_listing_mods(&item, &[]).is_empty());

        let matched = vec![
            ModMatch {
                r#mod: Mod {
                    text: "+80 to maximum Life".to_string(),
                    tier: Some(1),
                    roll_range: None,
                    values: vec![80.0],
                },
                result: ModMatchResult {
                    stat_id: "explicit.stat_1".to_string(),
                    confidence: 1.0,
                    text: "+# to maximum Life".to_string(),
                },
                r#type: ModType::Explicit,
            },
            // Low-confidence matches are sent disabled, so their mods stay "extra".
            ModMatch {
                r#mod: Mod {
                    text: "+25% to Fire Resistance".to_string(),
                    tier: None,
                    roll_range: None,
                    values: vec![25.0],
                },
                result: ModMatchResult {
                    stat_id: "explicit.stat_2".to_string(),
                    confidence: 0.4,
                    text: "+#% to Fire Resistance".to_string(),
                },
                r#type: ModType::Explicit,
            },
        ];
        let extra = extra_listing_mods(&item, &matched);
        // Maximum Life is covered (normalized), Fire Resistance is low-confidence → extra,
        // the duplicate Life line is deduped and the implicit contributes once.
        assert_eq!(
            extra,
            vec![
                "+5 to all Attributes".to_string(),
                "+25% to Fire Resistance".to_string(),
            ]
        );
    }

    #[test]
    fn trade_name_and_mod_groups_follow_swift_order() {
        let item = FetchedItem {
            name: Some("[Doom|Doom] Fang".to_string()),
            type_line: Some("Vaal Blade".to_string()),
            item_level: Some(80),
            implicit_mods: Some(vec!["[Cold|Cold] Damage".to_string()]),
            explicit_mods: Some(vec!["+10 to maximum Life".to_string(), "".to_string()]),
            mod_hashes: Some(std::collections::BTreeMap::from([
                (
                    "implicitMods".to_string(),
                    vec![Some("stat.implicit.stat_1".to_string())],
                ),
                (
                    "explicitMods".to_string(),
                    vec![
                        Some("stat.explicit.stat_2".to_string()),
                        Some("stat.explicit.stat_skipped".to_string()),
                    ],
                ),
            ])),
            ..Default::default()
        };
        assert_eq!(trade_display_name(&item), "Doom Fang");
        let mod_groups = trade_mod_groups(&item);
        assert_eq!(mod_groups.len(), 2);
        assert_eq!(mod_groups[0].label, Some("Implicit"));
        assert_eq!(mod_groups[0].mods, vec!["Cold Damage".to_string()]);
        assert_eq!(mod_groups[0].hashes, vec![Some("stat.implicit.stat_1".to_string())]);
        assert_eq!(mod_groups[1].label, None);
        assert_eq!(mod_groups[1].mods, vec!["+10 to maximum Life".to_string()]);
        assert_eq!(mod_groups[1].hashes, vec![Some("stat.explicit.stat_2".to_string())]);

        let empty = FetchedItem::default();
        assert_eq!(trade_display_name(&empty), "Unknown");
        assert!(trade_mod_groups(&empty).is_empty());
    }

    #[test]
    fn stat_picker_matches_copied_rolls_and_group_terms() {
        let stats = vec![
            stat(
                "explicit.conditional",
                "#% to Cold Resistance per Socket",
                Some("explicit"),
            ),
            stat("implicit.cold", "#% to Cold Resistance", Some("implicit")),
            stat("explicit.cold", "#% to Cold Resistance", Some("explicit")),
        ];
        assert_eq!(
            search_stats(&stats, "+24% to Cold Resistance")[0].id,
            "implicit.cold"
        );
        let result = search_stats(&stats, "explicit resistance cold");
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].id, "explicit.conditional");
    }

    #[test]
    fn stat_row_mode_titles_match_swift() {
        assert_eq!(stat_mode_title("and"), "And");
        assert_eq!(stat_mode_title("or"), "Or");
        assert_eq!(stat_mode_title("count"), "Count");
        assert_eq!(stat_mode_title("foo"), "Foo");
        assert_eq!(stat_modes(), vec!["and", "or", "count"]);
    }

    #[test]
    fn range_summary_matches_swift_cases() {
        assert_eq!(range_summary("", ""), "any");
        assert_eq!(range_summary(" 5 ", ""), "min 5");
        assert_eq!(range_summary("", " 80 "), "max 80");
        assert_eq!(range_summary("50", "80"), "50–80");
    }

    #[test]
    fn next_sort_cycles_and_switches_columns() {
        assert_eq!(next_sort(None, "price"), Some(TradeSort { key: "price".into(), direction: SortDirection::Desc }));
        let desc = TradeSort { key: "stat.explicit.stat_1".into(), direction: SortDirection::Desc };
        assert_eq!(
            next_sort(Some(&desc), "stat.explicit.stat_1"),
            Some(TradeSort { key: "stat.explicit.stat_1".into(), direction: SortDirection::Asc })
        );
        assert_eq!(next_sort(Some(&desc), "dps"), Some(TradeSort { key: "dps".into(), direction: SortDirection::Desc }));
        let asc = TradeSort { key: "stat.explicit.stat_1".into(), direction: SortDirection::Asc };
        assert_eq!(next_sort(Some(&asc), "stat.explicit.stat_1"), None);
        assert_eq!(next_sort(None, "stat.explicit.stat_1"), Some(desc));
    }

    #[test]
    fn build_trade_tab_query_uses_trade_sort_key() {
        let sort = TradeSort {
            key: "stat.explicit.stat_1".to_string(),
            direction: SortDirection::Desc,
        };
        let query = build_trade_tab_query(
            "online",
            None,
            None,
            &[],
            "and",
            "",
            &Default::default(),
            Some(&sort),
        );
        let value = serde_json::to_value(&query).unwrap();
        assert_eq!(value["sort"], serde_json::json!({"stat.explicit.stat_1": "desc"}));
        assert!(value["sort"].get("price").is_none());

        let default = build_trade_tab_query(
            "online",
            None,
            None,
            &[],
            "and",
            "",
            &Default::default(),
            None,
        );
        let value = serde_json::to_value(&default).unwrap();
        assert_eq!(value["sort"], serde_json::json!({"price": "asc"}));
    }

    #[test]
    fn trade_tab_query_build_drops_empty_groups_and_rows() {
        let mut filters: BTreeMap<String, BTreeMap<String, TradeFilterValue>> = BTreeMap::new();
        filters.insert(
            "type_filters".to_string(),
            BTreeMap::from([
                (
                    "rarity".to_string(),
                    TradeFilterValue {
                        option: Some("rare".to_string()),
                        ..Default::default()
                    },
                ),
                ("ilvl".to_string(), TradeFilterValue::default()),
            ]),
        );
        filters.insert(
            "empty_filters".to_string(),
            BTreeMap::from([("x".to_string(), TradeFilterValue::default())]),
        );
        let mut rows = vec![new_stat_row()];
        rows.push(TradeStatRow {
            id: "row-1".to_string(),
            stat: Some(stat("explicit.stat_1", "+# to maximum Life", Some("explicit"))),
            min: "10".to_string(),
            max: String::new(),
        });
        let query = build_trade_tab_query(
            "online",
            Some("  "),
            Some("Gold Ring"),
            &rows,
            "count",
            "3",
            &filters,
            None,
        );
        assert_eq!(query.query.status.option, "online");
        assert_eq!(query.query.name, None);
        assert_eq!(query.query.r#type.as_deref(), Some("Gold Ring"));
        assert_eq!(query.sort, SortCriteria::price("asc"));
        let stats = query.query.stats.as_ref().expect("stat group");
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].r#type, "count");
        assert_eq!(stats[0].value.as_ref().unwrap().min, 3);
        assert_eq!(stats[0].filters.len(), 1);
        assert_eq!(stats[0].filters[0].id, "explicit.stat_1");
        assert_eq!(stats[0].filters[0].value.as_ref().unwrap().min, Some(10.0));
        assert_eq!(stats[0].filters[0].value.as_ref().unwrap().max, None);
        let filters = query.query.filters.as_ref().expect("filters");
        assert!(!filters.contains_key("empty_filters"));
        assert_eq!(
            filters["type_filters"].filters["rarity"].option.as_deref(),
            Some("rare")
        );
        assert!(!filters["type_filters"].filters.contains_key("ilvl"));

        // Count mode defaults to at least 1, and rows without a stat are skipped.
        let group = stat_filter_group(&rows, "count", "0").unwrap();
        assert_eq!(group.value.unwrap().min, 1);
        assert!(stat_filter_group(&[new_stat_row()], "and", "").is_none());
    }

    #[test]
    fn config_build_query_uses_definitions_and_seller_override() {
        let groups = vec![
            TradeFilterGroupDef {
                id: "status_filters".to_string(),
                title: None,
                hidden: None,
                filters: vec![TradeFilterDef {
                    id: "status".to_string(),
                    text: None,
                    full_span: None,
                    min_max: None,
                    input: None,
                    option: Some(TradeFilterOptionDef {
                        options: vec![TradeFilterOption {
                            id: Some("online".to_string()),
                            text: Some("Online".to_string()),
                        }],
                    }),
                }],
            },
            TradeFilterGroupDef {
                id: "equipment_filters".to_string(),
                title: None,
                hidden: None,
                filters: vec![TradeFilterDef {
                    id: "dps".to_string(),
                    text: Some("DPS".to_string()),
                    full_span: None,
                    min_max: Some(true),
                    input: None,
                    option: None,
                }],
            },
            TradeFilterGroupDef {
                id: "trade_filters".to_string(),
                title: None,
                hidden: None,
                filters: vec![TradeFilterDef {
                    id: "price".to_string(),
                    text: Some("Price".to_string()),
                    full_span: None,
                    min_max: Some(true),
                    input: None,
                    option: None,
                }],
            },
        ];
        let config = TradeSearchConfig {
            league: "Standard".to_string(),
            status: "online".to_string(),
            name: Some("Astramentis".to_string()),
            r#type: Some("Stellar Amulet".to_string()),
            name_input: "Astramentis".to_string(),
            filter_states: HashMap::from([
                (
                    "equipment_filters.dps".to_string(),
                    TradeFilterInputState {
                        option: None,
                        min: " 100 ".to_string(),
                        max: "140".to_string(),
                        input: String::new(),
                    },
                ),
                (
                    "trade_filters.price".to_string(),
                    TradeFilterInputState {
                        option: None,
                        min: String::new(),
                        max: "10".to_string(),
                        input: String::new(),
                    },
                ),
                (
                    "type_filters.rarity".to_string(),
                    TradeFilterInputState {
                        option: Some("unique".to_string()),
                        min: String::new(),
                        max: String::new(),
                        input: String::new(),
                    },
                ),
            ]),
            stat_rows: vec![TradeStatRow {
                id: "row-1".to_string(),
                stat: Some(stat("explicit.stat_1", "+# to maximum Life", Some("explicit"))),
                min: "10".to_string(),
                max: "20".to_string(),
            }],
            stat_mode: "and".to_string(),
            stat_count_min: String::new(),
            rarity: Rarity::Unique,
        };
        let query = config.build_query(&groups, Some(" Seller#1234 "), Some("any"), None);
        assert_eq!(query.query.status.option, "any");
        assert_eq!(query.query.name.as_deref(), Some("Astramentis"));
        assert_eq!(query.query.r#type.as_deref(), Some("Stellar Amulet"));
        let filters = query.query.filters.as_ref().unwrap();
        // type_filters.rarity is not defined by a group → dropped.
        assert!(!filters.contains_key("type_filters"));
        let equipment = &filters["equipment_filters"].filters;
        assert_eq!(equipment["dps"].min, Some(100.0));
        assert_eq!(equipment["dps"].max, Some(140.0));
        let trade_filters = &filters["trade_filters"].filters;
        assert_eq!(trade_filters["price"].max, Some(10.0));
        assert_eq!(
            trade_filters["account"].input.as_deref(),
            Some("Seller#1234")
        );
        // No seller override keeps the trade filter map without an account entry.
        let plain = config.build_query(&groups, None, None, None);
        assert!(!plain.query.filters.unwrap()["trade_filters"]
            .filters
            .contains_key("account"));

        assert_eq!(config.display_title(), "Astramentis");
        let display_item = config.display_item();
        assert_eq!(display_item.name, "Astramentis");
        assert_eq!(display_item.base_type, "Stellar Amulet");
        assert_eq!(display_item.rarity, Rarity::Unique);

        let rows = config.base_stat_rows();
        assert_eq!(
            rows,
            vec![
                LiveStatSummary {
                    label: "Damage per Second".to_string(),
                    range: "Min: 100".to_string(),
                },
                LiveStatSummary {
                    label: "Damage per Second".to_string(),
                    range: "Max: 140".to_string(),
                },
            ]
        );
    }

    #[test]
    fn trade_search_config_round_trips_from_query() {
        let query = TradeTabQuery {
            query: TradeQueryBody {
                status: StatusFilter {
                    option: "any".to_string(),
                },
                name: Some("Astramentis".to_string()),
                r#type: Some("Stellar Amulet".to_string()),
                stats: Some(vec![StatFilterGroup {
                    r#type: "count".to_string(),
                    filters: vec![
                        StatCondition {
                            id: "explicit.stat_1".to_string(),
                            value: Some(StatRange {
                                option: None,
                                min: Some(10.0),
                                max: Some(20.0),
                            }),
                            disabled: false,
                        },
                        StatCondition {
                            id: "explicit.stat_2".to_string(),
                            value: None,
                            disabled: true,
                        },
                    ],
                    value: Some(StatCountValue {
                        min: 2,
                        max: None,
                    }),
                }]),
                filters: Some(BTreeMap::from([(
                    "type_filters".to_string(),
                    FilterGroup {
                        filters: BTreeMap::from([(
                            "rarity".to_string(),
                            TradeFilterValue {
                                option: Some("unique".to_string()),
                                ..Default::default()
                            },
                        )]),
                    },
                )])),
            },
            sort: SortCriteria::price("asc"),
        };
        let stats = vec![stat(
            "explicit.stat_1",
            "+# to maximum Life",
            Some("explicit"),
        )];
        let config = trade_search_config_from_query(&query, &stats);
        assert_eq!(config.status, "any");
        assert_eq!(config.name.as_deref(), Some("Astramentis"));
        assert_eq!(config.name_input, "Astramentis");
        assert_eq!(config.stat_mode, "count");
        assert_eq!(config.stat_count_min, "2");
        assert_eq!(config.stat_rows.len(), 1);
        assert_eq!(config.stat_rows[0].stat.as_ref().unwrap().text, "+# to maximum Life");
        assert_eq!(config.stat_rows[0].min, "10");
        assert_eq!(config.stat_rows[0].max, "20");
        assert_eq!(
            config.filter_states["type_filters.rarity"].option.as_deref(),
            Some("unique")
        );
        assert_eq!(config.rarity, Rarity::Unique);
    }

    #[test]
    fn live_search_config_base_stats_and_titles() {
        let trade_config = TradeSearchConfig {
            league: "Standard".to_string(),
            status: "any".to_string(),
            name: None,
            r#type: Some("Gold Ring".to_string()),
            name_input: "Gold Ring".to_string(),
            filter_states: HashMap::from([
                (
                    "equipment_filters.dps".to_string(),
                    TradeFilterInputState {
                        option: None,
                        min: "100".to_string(),
                        max: String::new(),
                        input: String::new(),
                    },
                ),
                (
                    "equipment_filters.custom_key".to_string(),
                    TradeFilterInputState {
                        option: None,
                        min: String::new(),
                        max: "5".to_string(),
                        input: String::new(),
                    },
                ),
            ]),
            stat_rows: Vec::new(),
            stat_mode: "and".to_string(),
            stat_count_min: String::new(),
            rarity: Rarity::Rare,
        };
        let config = LiveSearchConfig::Trade(trade_config);
        assert_eq!(config.league(), "Standard");
        assert_eq!(config.display_title(), "Gold Ring");
        assert_eq!(
            config.base_stat_rows(),
            vec![
                LiveStatSummary {
                    label: "Damage per Second".to_string(),
                    range: "Min: 100".to_string(),
                },
                LiveStatSummary {
                    label: "Custom Key".to_string(),
                    range: "Max: 5".to_string(),
                },
            ]
        );

        let mut item = ParsedItem::new(Rarity::Rare, "Doom Fang", "Vaal Blade");
        item.dps = Some(300.0);
        let item_config = LiveSearchConfig::Item(poe2holder_api::ItemSearchConfig {
            item,
            selected_mod_indices: HashSet::new(),
            base_stats: BaseStatFilters {
                dps: Some(poe2holder_api::RangeFilter {
                    min: Some(250.0),
                    max: None,
                }),
                pdps: Some(poe2holder_api::RangeFilter {
                    min: Some(200.0),
                    max: None,
                }),
                edps: Some(poe2holder_api::RangeFilter {
                    min: Some(50.0),
                    max: None,
                }),
                ar: Some(poe2holder_api::RangeFilter {
                    min: Some(400.0),
                    max: None,
                }),
                ev: Some(poe2holder_api::RangeFilter {
                    min: Some(300.0),
                    max: None,
                }),
                es: Some(poe2holder_api::RangeFilter {
                    min: Some(100.0),
                    max: None,
                }),
                crit: Some(poe2holder_api::RangeFilter {
                    min: Some(5.0),
                    max: None,
                }),
                aps: Some(poe2holder_api::RangeFilter {
                    min: Some(1.2),
                    max: None,
                }),
                ward: Some(poe2holder_api::RangeFilter {
                    min: Some(40.0),
                    max: None,
                }),
                block: Some(poe2holder_api::RangeFilter {
                    min: Some(20.0),
                    max: None,
                }),
                spirit: Some(poe2holder_api::RangeFilter {
                    min: Some(100.0),
                    max: None,
                }),
            },
            league: "Hardcore".to_string(),
        });
        assert_eq!(item_config.league(), "Hardcore");
        assert_eq!(item_config.display_title(), "Doom Fang");
        let rows: Vec<(String, String)> = item_config
            .base_stat_rows()
            .into_iter()
            .map(|row| (row.label, row.range))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("DPS".to_string(), "Min: 250".to_string()),
                ("pDPS".to_string(), "Min: 200".to_string()),
                ("eDPS".to_string(), "Min: 50".to_string()),
                ("Armour".to_string(), "Min: 400".to_string()),
                ("Evasion".to_string(), "Min: 300".to_string()),
                ("ES".to_string(), "Min: 100".to_string()),
                ("Crit".to_string(), "Min: 5".to_string()),
                ("APS".to_string(), "Min: 1.2".to_string()),
                ("Ward".to_string(), "Min: 40".to_string()),
                ("Block".to_string(), "Min: 20".to_string()),
                ("Spirit".to_string(), "Min: 100".to_string()),
            ]
        );

        // Exact item types suppress base-stat rows entirely.
        let unique = LiveSearchConfig::Item(poe2holder_api::ItemSearchConfig {
            item: ParsedItem::new(Rarity::Unique, "Astramentis", "Stellar Amulet"),
            selected_mod_indices: HashSet::new(),
            base_stats: BaseStatFilters {
                ar: Some(poe2holder_api::RangeFilter {
                    min: Some(500.0),
                    max: None,
                }),
                ..Default::default()
            },
            league: "Standard".to_string(),
        });
        assert!(unique.base_stat_rows().is_empty());
    }

    #[test]
    fn status_options_and_titles_fall_back_when_missing() {
        assert_eq!(trade_status_options(&[]), vec!["online", "any"]);
        assert_eq!(trade_status_title("online", &[]), "Online");

        let groups = vec![TradeFilterGroupDef {
            id: "status_filters".to_string(),
            title: None,
            hidden: None,
            filters: vec![TradeFilterDef {
                id: "status".to_string(),
                text: None,
                full_span: None,
                min_max: None,
                input: None,
                option: Some(TradeFilterOptionDef {
                    options: vec![
                        TradeFilterOption {
                            id: Some("online".to_string()),
                            text: Some("Available".to_string()),
                        },
                        TradeFilterOption {
                            id: Some("any".to_string()),
                            text: None,
                        },
                    ],
                }),
            }],
        }];
        assert_eq!(trade_status_options(&groups), vec!["online", "any"]);
        assert_eq!(trade_status_title("online", &groups), "Available");
        assert_eq!(trade_status_title("any", &groups), "Any");
    }

    #[test]
    fn base_stat_rows_round_trip_with_editor_rows() {
        let filters = BaseStatFilters {
            es: Some(poe2holder_api::RangeFilter {
                min: Some(100.0),
                max: Some(200.5),
            }),
            ..Default::default()
        };
        let rows = base_stat_filters_to_rows(&filters);
        assert_eq!(rows.len(), 11);
        assert_eq!(rows[5].min, "100");
        assert_eq!(rows[5].max, "200.5");
        assert!(rows[0].min.is_empty());

        let extra = BaseStatFilters {
            crit: Some(poe2holder_api::RangeFilter {
                min: Some(5.0),
                max: None,
            }),
            aps: Some(poe2holder_api::RangeFilter {
                min: Some(1.2),
                max: None,
            }),
            ward: Some(poe2holder_api::RangeFilter {
                min: Some(40.0),
                max: None,
            }),
            block: Some(poe2holder_api::RangeFilter {
                min: Some(20.0),
                max: None,
            }),
            spirit: Some(poe2holder_api::RangeFilter {
                min: Some(100.0),
                max: None,
            }),
            ..Default::default()
        };
        let extra_rows = base_stat_filters_to_rows(&extra);
        assert_eq!(extra_rows[6].min, "5");
        assert_eq!(extra_rows[7].min, "1.2");
        assert_eq!(extra_rows[8].min, "40");
        assert_eq!(extra_rows[9].min, "20");
        assert_eq!(extra_rows[10].min, "100");

        let mut item = ParsedItem::new(Rarity::Rare, "Garb", "Garb");
        item.armour = Some(100);
        item.energy_shield = Some(50);
        assert_eq!(editable_base_stat_indices(&item, &rows), vec![3, 5]);
        let mut rows2 = base_stat_filters_to_rows(&BaseStatFilters::default());
        rows2[0].min = "10".to_string();
        assert_eq!(editable_base_stat_indices(&item, &rows2), vec![0, 3, 5]);
    }

    #[test]
    fn filter_value_builder_drops_empty_and_honours_definition_shape() {
        let option_def = TradeFilterDef {
            id: "rarity".to_string(),
            text: None,
            full_span: None,
            min_max: None,
            input: None,
            option: Some(TradeFilterOptionDef {
                options: Vec::new(),
            }),
        };
        let state = TradeFilterInputState {
            option: Some(" rare ".to_string()),
            min: "10".to_string(),
            max: "  ".to_string(),
            input: " x ".to_string(),
        };
        let value = trade_filter_value(&option_def, &state).unwrap();
        assert_eq!(value.option.as_deref(), Some("rare"));
        assert_eq!(value.min, None);
        assert_eq!(value.max, None);
        assert_eq!(value.input, None);

        let minmax_def = TradeFilterDef {
            id: "ilvl".to_string(),
            text: None,
            full_span: None,
            min_max: Some(true),
            input: None,
            option: None,
        };
        let value = trade_filter_value(
            &minmax_def,
            &TradeFilterInputState {
                option: Some("ignored".to_string()),
                min: "70".to_string(),
                max: "80.5".to_string(),
                input: String::new(),
            },
        )
        .unwrap();
        assert_eq!(value.option, None);
        assert_eq!(value.min, Some(70.0));
        assert_eq!(value.max, Some(80.5));
        assert!(trade_filter_value(
            &minmax_def,
            &TradeFilterInputState {
                min: "NaN".to_string(),
                max: "inf".to_string(),
                ..Default::default()
            }
        )
        .is_none());
    }
}
