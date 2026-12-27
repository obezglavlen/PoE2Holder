//! Dynamic Trade-tab query building and display helpers
//! (port of the pure parts of `Services/TradeTabQuery.swift`).

use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use poe2holder_core::{ModMatch, StatEntry};

use crate::trade::{FetchedItem, ItemProperty, ItemTypeGroup, TradeFilterDef};
use crate::trade_query::{
    SortCriteria, StatCondition, StatCountValue, StatFilterGroup, StatusFilter, TradeQuery,
    ValueRange,
};

// MARK: - Number parsing

/// CharacterSet.whitespaces: tab plus Unicode Zs (no newlines).
fn is_swift_whitespace(c: char) -> bool {
    c == '\t'
        || (c.is_whitespace()
            && !matches!(c, '\n' | '\r' | '\u{0B}' | '\u{0C}' | '\u{85}' | '\u{2028}' | '\u{2029}'))
}

fn trim_whitespaces(s: &str) -> &str {
    s.trim_matches(is_swift_whitespace)
}

/// Parses a trimmed numeric field, rejecting NaN/infinity so JSON encoding cannot fail later.
pub fn parse_number(raw: &str) -> Option<f64> {
    let trimmed = trim_whitespaces(raw);
    if trimmed.is_empty() {
        return None;
    }
    let value = trimmed.parse::<f64>().ok()?;
    if !value.is_finite() {
        return None;
    }
    Some(value)
}

// MARK: - Dynamic filter values

/// One filter value in a Trade tab search. Unset fields are omitted from JSON.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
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

impl TradeFilterValue {
    pub fn is_empty(&self) -> bool {
        self.option.is_none() && self.min.is_none() && self.max.is_none() && self.input.is_none()
    }
}

/// Raw filter control values from the Trade tab, keyed by "groupID.filterID".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TradeFilterInputState {
    pub option: Option<String>,
    pub min: String,
    pub max: String,
    pub input: String,
}

/// Builds a `TradeFilterValue` from a `/data/filters` definition plus raw UI strings.
pub struct TradeFilterBuilder;

impl TradeFilterBuilder {
    pub fn value(def: &TradeFilterDef, state: &TradeFilterInputState) -> Option<TradeFilterValue> {
        let mut value = TradeFilterValue::default();
        if def.option.is_some() {
            value.option = text(state.option.as_deref().unwrap_or(""));
        }
        if def.min_max == Some(true) {
            value.min = parse_number(&state.min);
            value.max = parse_number(&state.max);
        }
        if def.input.is_some() {
            value.input = text(&state.input);
        }
        if value.is_empty() {
            None
        } else {
            Some(value)
        }
    }
}

fn text(raw: &str) -> Option<String> {
    let trimmed = trim_whitespaces(raw);
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

// MARK: - Stat rows

/// One stat/modifier filter row in the Trade tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeStatRow {
    pub id: Uuid,
    #[serde(default)]
    pub stat: Option<StatEntry>,
    #[serde(default)]
    pub min: String,
    #[serde(default)]
    pub max: String,
}

impl Default for TradeStatRow {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            stat: None,
            min: String::new(),
            max: String::new(),
        }
    }
}

impl TradeStatRow {
    pub fn new(stat: Option<StatEntry>, min: String, max: String) -> Self {
        Self {
            id: Uuid::new_v4(),
            stat,
            min,
            max,
        }
    }

    pub const STAT_MODES: [&'static str; 3] = ["and", "or", "count"];

    pub fn stat_mode_title(mode: &str) -> String {
        match mode {
            "and" => "And".to_string(),
            "or" => "Or".to_string(),
            "count" => "Count".to_string(),
            other => {
                let mut chars = other.chars();
                match chars.next() {
                    Some(first) => {
                        first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase()
                    }
                    None => String::new(),
                }
            }
        }
    }
}

// MARK: - Query

/// Trade tab query: the wire shape of `TradeQuery`, but filters are built dynamically from `/data/filters`.
#[derive(Debug, Clone, Serialize)]
pub struct TradeTabQuery {
    pub query: QueryBody,
    pub sort: SortCriteria,
}

#[derive(Debug, Clone, Serialize)]
pub struct QueryBody {
    pub status: StatusFilter,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "type")]
    pub r#type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<Vec<StatFilterGroup>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filters: Option<BTreeMap<String, FilterGroup>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FilterGroup {
    pub filters: BTreeMap<String, TradeFilterValue>,
}

impl TradeTabQuery {
    /// Assemble a query from raw UI input, dropping empty values and rows without a stat.
    pub fn build(
        status: &str,
        name: Option<&str>,
        r#type: Option<&str>,
        stat_rows: &[TradeStatRow],
        stat_mode: &str,
        stat_count_min: &str,
        filters: &BTreeMap<String, BTreeMap<String, TradeFilterValue>>,
    ) -> TradeTabQuery {
        let mut kept: BTreeMap<String, FilterGroup> = BTreeMap::new();
        for (group_id, values) in filters {
            let non_empty: BTreeMap<String, TradeFilterValue> = values
                .iter()
                .filter(|(_, value)| !value.is_empty())
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            if !non_empty.is_empty() {
                kept.insert(group_id.clone(), FilterGroup { filters: non_empty });
            }
        }
        let group = Self::stat_filter_group(stat_rows, stat_mode, stat_count_min);
        TradeTabQuery {
            query: QueryBody {
                status: StatusFilter {
                    option: status.to_string(),
                },
                name: trimmed_or_nil(name),
                r#type: trimmed_or_nil(r#type),
                stats: group.map(|group| vec![group]),
                filters: if kept.is_empty() { None } else { Some(kept) },
            },
            sort: TradeQuery::default_sort(),
        }
    }

    /// Single stats group for the rows, or nil when no row has a stat selected.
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
                let range = if min.is_some() || max.is_some() {
                    Some(ValueRange { min, max })
                } else {
                    None
                };
                Some(StatCondition {
                    id: stat.id.clone(),
                    value: range,
                    disabled: false,
                })
            })
            .collect();
        if conditions.is_empty() {
            return None;
        }
        let count_value = if mode == "count" {
            Some(StatCountValue {
                min: parse_count_min(count_min),
                max: None,
            })
        } else {
            None
        };
        Some(StatFilterGroup {
            r#type: mode.to_string(),
            filters: conditions,
            value: count_value,
        })
    }
}

fn parse_count_min(raw: &str) -> i64 {
    trim_whitespaces(raw)
        .parse::<i64>()
        .map(|value| value.max(1))
        .unwrap_or(1)
}

fn trimmed_or_nil(raw: Option<&str>) -> Option<String> {
    let trimmed = raw.map(str::trim).unwrap_or("");
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

// MARK: - Trade result display

fn markup_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[(?:[^\]|]*\|)?([^\]]*)\]").expect("valid markup regex"))
}

/// Strips PoE trade markup: `[Display|Shown]` → `Shown`, `[Word]` → `Word`.
pub fn strip_poe_trade_markup(text: &str) -> String {
    if !text.contains('[') {
        return text.to_string();
    }
    markup_regex().replace_all(text, "$1").into_owned()
}

/// Lowercased mod text with trade markup stripped and numeric rolls collapsed to `#`, for comparing mods.
pub fn normalized_mod_text(text: &str) -> String {
    static NUMBER_RE: OnceLock<Regex> = OnceLock::new();
    let number_re =
        NUMBER_RE.get_or_init(|| Regex::new(r"\d+(?:\.\d+)?").expect("valid number regex"));
    let lowercased = strip_poe_trade_markup(text).to_lowercase();
    let replaced = number_re.replace_all(&lowercased, "#");
    replaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Listing mods not covered by the enabled search filters, for mod-filtered searches
/// (exact unique/currency/gem searches pass no matches and intentionally show none).
/// Low-confidence (< 0.5) matches are sent as disabled filters, so listing mods matching them are extra.
pub fn extra_listing_mods(item: &FetchedItem, matched: &[ModMatch]) -> Vec<String> {
    if matched.is_empty() {
        return Vec::new();
    }
    let mut selected = HashSet::new();
    for m in matched.iter().filter(|m| m.result.confidence >= 0.5) {
        selected.insert(normalized_mod_text(&m.r#mod.text));
        selected.insert(normalized_mod_text(&m.result.text));
    }
    let mut seen = HashSet::new();
    item.trade_mod_groups()
        .into_iter()
        .flat_map(|group| group.mods)
        .filter(|mod_text| {
            let normalized = normalized_mod_text(mod_text);
            if selected.contains(&normalized) {
                return false;
            }
            seen.insert(normalized)
        })
        .collect()
}

/// One property line on a fetched item card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeItemPropertyRow {
    pub label: String,
    pub value: String,
}

/// Property value pairs are `[text, valueTypeInt]`; only the first text element is shown.
pub fn trade_property_rows(properties: Option<&[ItemProperty]>) -> Vec<TradeItemPropertyRow> {
    (properties.unwrap_or(&[]))
        .iter()
        .filter_map(|property| {
            let value = property
                .values
                .iter()
                .filter_map(|pair| pair.first())
                .map(|text| strip_poe_trade_markup(text))
                .collect::<Vec<_>>()
                .join(", ");
            if value.is_empty() {
                return None;
            }
            Some(TradeItemPropertyRow {
                label: strip_poe_trade_markup(&property.name),
                value,
            })
        })
        .collect()
}

/// One group of modifiers shown on a fetched item card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeModGroup {
    pub label: Option<String>,
    pub mods: Vec<String>,
}

impl FetchedItem {
    /// Item name, falling back to the base type when the name is empty (unidentified rares).
    pub fn trade_display_name(&self) -> String {
        let trimmed_name = self.name.as_deref().map(str::trim).unwrap_or("");
        if !trimmed_name.is_empty() {
            return strip_poe_trade_markup(trimmed_name);
        }
        let trimmed_type = self.type_line.as_deref().map(str::trim).unwrap_or("");
        if trimmed_type.is_empty() {
            "Unknown".to_string()
        } else {
            strip_poe_trade_markup(trimmed_type)
        }
    }

    /// Non-empty mod groups in tooltip order; explicit mods are unlabeled, others carry a tag.
    pub fn trade_mod_groups(&self) -> Vec<TradeModGroup> {
        let groups: [(&str, &Option<Vec<String>>); 8] = [
            ("Implicit", &self.implicit_mods),
            ("Enchant", &self.enchant_mods),
            ("Rune", &self.rune_mods),
            ("", &self.explicit_mods),
            ("Fractured", &self.fractured_mods),
            ("Crafted", &self.crafted_mods),
            ("Desecrated", &self.desecrated_mods),
            ("Mutated", &self.mutated_mods),
        ];
        groups
            .into_iter()
            .filter_map(|(label, raw_mods)| {
                let mods: Vec<String> = raw_mods
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .map(|mod_text| strip_poe_trade_markup(mod_text))
                    .filter(|mod_text| !mod_text.is_empty())
                    .collect();
                if mods.is_empty() {
                    return None;
                }
                Some(TradeModGroup {
                    label: if label.is_empty() {
                        None
                    } else {
                        Some(label.to_string())
                    },
                    mods,
                })
            })
            .collect()
    }
}

// MARK: - Item name resolution

/// Maps typed item text to the trade API's `name` (unique name) and/or `type` (base/currency type).
pub struct ItemNameResolver;

impl ItemNameResolver {
    /// Exact case-insensitive match on unique name, display text ("Astramentis Stellar Amulet")
    /// or type ("Gold Ring"). Returns nil when nothing matches.
    /// Result is `(name, type)`.
    pub fn resolve(
        text: &str,
        groups: &[ItemTypeGroup],
    ) -> Option<(Option<String>, Option<String>)> {
        let query = text.trim().to_lowercase();
        if query.is_empty() {
            return None;
        }
        let entries: Vec<_> = groups.iter().flat_map(|group| &group.entries).collect();

        let named: Vec<_> = entries
            .iter()
            .copied()
            .filter(|entry| entry.name.as_deref().map(str::to_lowercase) == Some(query.clone()))
            .collect();
        if let Some(first) = named.first() {
            if let Some(name) = &first.name {
                // name-only search is accepted by trade2 and covers all base-type variants of a unique.
                let types: HashSet<&str> = named
                    .iter()
                    .filter_map(|entry| entry.r#type.as_deref())
                    .collect();
                let entry_type = if types.len() == 1 {
                    first.r#type.clone()
                } else {
                    None
                };
                return Some((Some(name.clone()), entry_type));
            }
        }
        if let Some(entry) = entries
            .iter()
            .copied()
            .find(|entry| entry.text.as_deref().map(str::to_lowercase) == Some(query.clone()))
        {
            return Some((entry.name.clone(), entry.r#type.clone()));
        }
        if let Some(entry) = entries
            .iter()
            .copied()
            .find(|entry| entry.r#type.as_deref().map(str::to_lowercase) == Some(query.clone()))
        {
            if let Some(entry_type) = &entry.r#type {
                return Some((None, Some(entry_type.clone())));
            }
        }
        None
    }
}

// MARK: - Edited trade name resolution
// TODO: port `EditedTradeName`, `EditedTradeNameResult` and `resolveEditedTradeName` once
// `TradeSearchConfig` (LiveSearchStore.swift) is ported.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trade::{FetchedItem, ItemProperty};
    use poe2holder_core::{MatchResult, Mod, ModType};
    use serde_json::{json, Value};

    fn make_def(id: &str, min_max: Option<bool>, option: bool, input: bool) -> TradeFilterDef {
        TradeFilterDef {
            id: id.to_string(),
            text: None,
            full_span: None,
            min_max,
            input: input.then(|| crate::trade::TradeFilterInputDef {
                placeholder: Some("Enter account name...".into()),
            }),
            option: option.then(|| crate::trade::TradeFilterOptionDef {
                options: vec![
                    crate::trade::TradeFilterOption {
                        id: None,
                        text: Some("Any".into()),
                    },
                    crate::trade::TradeFilterOption {
                        id: Some("rare".into()),
                        text: Some("Rare".into()),
                    },
                    crate::trade::TradeFilterOption {
                        id: Some("divine".into()),
                        text: Some("Divine Orb".into()),
                    },
                ],
            }),
        }
    }

    fn stat(id: &str, text: &str) -> StatEntry {
        StatEntry::new(id, text, Some("explicit"))
    }

    fn state(option: Option<&str>, min: &str, max: &str, input: &str) -> TradeFilterInputState {
        TradeFilterInputState {
            option: option.map(str::to_string),
            min: min.to_string(),
            max: max.to_string(),
            input: input.to_string(),
        }
    }

    fn filter_value() -> TradeFilterValue {
        TradeFilterValue::default()
    }

    #[test]
    fn trade_tab_query_encodes_all_filter_kinds() {
        let rows = vec![
            TradeStatRow::new(Some(stat("explicit.stat_1", "+# to maximum Life")), "50".into(), String::new()),
            TradeStatRow::new(None, "10".into(), "20".into()),
        ];
        let mut filters: BTreeMap<String, BTreeMap<String, TradeFilterValue>> = BTreeMap::new();
        filters.insert(
            "type_filters".into(),
            BTreeMap::from([
                ("rarity".into(), TradeFilterValue { option: Some("unique".into()), ..filter_value() }),
                ("ilvl".into(), TradeFilterValue { min: Some(80.0), ..filter_value() }),
            ]),
        );
        filters.insert(
            "trade_filters".into(),
            BTreeMap::from([
                (
                    "price".into(),
                    TradeFilterValue {
                        option: Some("divine".into()),
                        min: Some(1.0),
                        max: Some(5.0),
                        ..filter_value()
                    },
                ),
                ("account".into(), TradeFilterValue { input: Some("seller#1234".into()), ..filter_value() }),
            ]),
        );
        let query = TradeTabQuery::build(
            "online",
            Some("Astramentis"),
            Some("Stellar Amulet"),
            &rows,
            "and",
            "",
            &filters,
        );
        let root: Value = serde_json::to_value(&query).unwrap();
        let body = &root["query"];
        assert_eq!(body["status"]["option"], "online");
        assert_eq!(body["name"], "Astramentis");
        assert_eq!(body["type"], "Stellar Amulet");
        assert_eq!(root["sort"]["price"], "asc");

        let stats = body["stats"].as_array().unwrap();
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0]["type"], "and");
        assert!(stats[0].get("value").is_none());
        let conditions = stats[0]["filters"].as_array().unwrap();
        assert_eq!(conditions.len(), 1);
        assert_eq!(conditions[0]["id"], "explicit.stat_1");
        assert_eq!(conditions[0]["disabled"], false);
        assert_eq!(conditions[0]["value"]["min"], 50.0);
        assert!(conditions[0]["value"].get("max").is_none());

        let groups = &body["filters"];
        let type_filters = &groups["type_filters"]["filters"];
        assert_eq!(type_filters["rarity"], json!({"option": "unique"}));
        assert_eq!(type_filters["ilvl"], json!({"min": 80.0}));
        let trade_filters = &groups["trade_filters"]["filters"];
        assert_eq!(
            trade_filters["price"],
            json!({"option": "divine", "min": 1.0, "max": 5.0})
        );
        assert_eq!(trade_filters["account"], json!({"input": "seller#1234"}));

        let raw = serde_json::to_string(&query).unwrap();
        assert!(!raw.contains("null"));
    }

    #[test]
    fn trade_tab_query_count_mode_stats() {
        let rows = vec![
            TradeStatRow::new(Some(stat("a", "Stat A")), String::new(), String::new()),
            TradeStatRow::new(Some(stat("b", "Stat B")), String::new(), "5".into()),
        ];
        let query = TradeTabQuery::build(
            "online",
            None,
            Some("Gold Ring"),
            &rows,
            "count",
            "2",
            &BTreeMap::new(),
        );
        let root: Value = serde_json::to_value(&query).unwrap();
        let body = &root["query"];
        assert!(body.get("name").is_none());
        let stats = &body["stats"];
        assert_eq!(stats[0]["type"], "count");
        assert_eq!(stats[0]["value"]["min"], 2);
        let conditions = stats[0]["filters"].as_array().unwrap();
        assert_eq!(conditions.len(), 2);
        assert!(conditions[0].get("value").is_none());
        assert_eq!(conditions[1]["value"]["max"], 5.0);
    }

    #[test]
    fn trade_tab_query_omits_unset_fields_and_empty_filters() {
        let rows = vec![
            TradeStatRow::default(),
            TradeStatRow::new(None, "10".into(), "20".into()),
        ];
        let filters = BTreeMap::from([
            ("type_filters".into(), BTreeMap::new()),
            (
                "trade_filters".into(),
                BTreeMap::from([("price".into(), TradeFilterValue::default())]),
            ),
            (
                "misc_filters".into(),
                BTreeMap::from([(
                    "corrupted".into(),
                    TradeFilterValue { option: Some("true".into()), ..filter_value() },
                )]),
            ),
        ]);
        let query = TradeTabQuery::build(
            "online",
            Some("   "),
            None,
            &rows,
            "and",
            "",
            &filters,
        );
        let root: Value = serde_json::to_value(&query).unwrap();
        let body = &root["query"];
        assert!(body.get("name").is_none());
        assert!(body.get("type").is_none());
        assert!(body.get("stats").is_none());
        let groups = body["filters"].as_object().unwrap();
        assert_eq!(groups.len(), 1);
        assert!(groups.contains_key("misc_filters"));
        assert!(!groups.contains_key("type_filters"));
        assert!(!groups.contains_key("trade_filters"));
    }

    #[test]
    fn filter_value_builder_for_all_kinds() {
        let option_def = make_def("rarity", None, true, false);
        assert_eq!(
            TradeFilterBuilder::value(&option_def, &state(Some("rare"), "", "", "")),
            Some(TradeFilterValue { option: Some("rare".into()), ..filter_value() })
        );
        assert_eq!(
            TradeFilterBuilder::value(&option_def, &state(None, "", "", "")),
            None
        );

        let range_def = make_def("ilvl", Some(true), false, false);
        assert_eq!(
            TradeFilterBuilder::value(&range_def, &state(None, " 80 ", "", "")),
            Some(TradeFilterValue { min: Some(80.0), ..filter_value() })
        );
        assert_eq!(
            TradeFilterBuilder::value(&range_def, &state(None, "1", " 5.5 ", "")),
            Some(TradeFilterValue { min: Some(1.0), max: Some(5.5), ..filter_value() })
        );
        assert_eq!(
            TradeFilterBuilder::value(&range_def, &state(None, "abc", "", "")),
            None
        );

        let price_def = make_def("price", Some(true), true, false);
        assert_eq!(
            TradeFilterBuilder::value(&price_def, &state(Some("divine"), "1", "5", "")),
            Some(TradeFilterValue {
                option: Some("divine".into()),
                min: Some(1.0),
                max: Some(5.0),
                ..filter_value()
            })
        );
        assert_eq!(
            TradeFilterBuilder::value(&price_def, &state(Some("divine"), "", "5", "")),
            Some(TradeFilterValue {
                option: Some("divine".into()),
                max: Some(5.0),
                ..filter_value()
            })
        );
        assert_eq!(
            TradeFilterBuilder::value(&price_def, &state(None, "2", "", "")),
            Some(TradeFilterValue { min: Some(2.0), ..filter_value() })
        );
        assert_eq!(
            TradeFilterBuilder::value(&price_def, &state(Some("divine"), "", "", "")),
            Some(TradeFilterValue { option: Some("divine".into()), ..filter_value() })
        );
        assert_eq!(
            TradeFilterBuilder::value(&price_def, &state(None, "", "", "")),
            None
        );

        // Non-finite or unparseable numbers are ignored rather than reaching JSON encoding.
        for bad in ["nan", "NaN", "inf", "-inf", "Infinity", "1,5", "abc"] {
            assert_eq!(
                TradeFilterBuilder::value(&range_def, &state(None, bad, bad, "")),
                None,
                "{bad}"
            );
        }

        let input_def = make_def("account", None, false, true);
        assert_eq!(
            TradeFilterBuilder::value(&input_def, &state(None, "", "", "  seller#1234 ")),
            Some(TradeFilterValue { input: Some("seller#1234".into()), ..filter_value() })
        );
        assert_eq!(
            TradeFilterBuilder::value(&input_def, &state(None, "", "", "   ")),
            None
        );
    }

    #[test]
    fn stat_filter_group_builder() {
        let rows = vec![
            TradeStatRow::new(Some(stat("a", "Stat A")), String::new(), String::new()),
            TradeStatRow::new(Some(stat("b", "Stat B")), "10".into(), "20".into()),
            TradeStatRow::new(None, "1".into(), "2".into()),
        ];

        let and_group = TradeTabQuery::stat_filter_group(&rows, "and", "").unwrap();
        assert_eq!(and_group.r#type, "and");
        assert_eq!(
            and_group.filters.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["a", "b"]
        );
        assert_eq!(and_group.filters[0].value, None);
        assert_eq!(and_group.filters[1].value.as_ref().unwrap().min, Some(10.0));
        assert_eq!(and_group.filters[1].value.as_ref().unwrap().max, Some(20.0));
        assert_eq!(and_group.value, None);

        let or_group = TradeTabQuery::stat_filter_group(&rows, "or", "").unwrap();
        assert_eq!(or_group.r#type, "or");
        assert_eq!(or_group.value, None);

        let count_group = TradeTabQuery::stat_filter_group(&rows, "count", "3").unwrap();
        assert_eq!(count_group.r#type, "count");
        assert_eq!(count_group.value.as_ref().unwrap().min, 3);

        let default_count = TradeTabQuery::stat_filter_group(&rows, "count", "").unwrap();
        assert_eq!(default_count.value.as_ref().unwrap().min, 1);

        assert!(TradeTabQuery::stat_filter_group(&[TradeStatRow::default()], "and", "").is_none());
        assert!(TradeTabQuery::stat_filter_group(&[], "count", "2").is_none());

        // Non-finite stat bounds are ignored and never break encoding.
        let bad_row = TradeStatRow::new(Some(stat("c", "Stat C")), "nan".into(), "inf".into());
        let bad_group =
            TradeTabQuery::stat_filter_group(std::slice::from_ref(&bad_row), "and", "").unwrap();
        assert_eq!(bad_group.filters[0].value, None);
        let bad_query = TradeTabQuery::build(
            "online",
            None,
            Some("Gold Ring"),
            &[bad_row],
            "and",
            "",
            &BTreeMap::new(),
        );
        assert!(serde_json::to_vec(&bad_query).is_ok());
    }

    #[test]
    fn item_name_resolver() {
        let groups = vec![
            ItemTypeGroup {
                id: "currency".into(),
                label: "Currency".into(),
                entries: vec![crate::trade::ItemTypeEntry {
                    r#type: Some("Exalted Orb".into()),
                    text: None,
                    name: None,
                }],
            },
            ItemTypeGroup {
                id: "accessory".into(),
                label: "Accessories".into(),
                entries: vec![
                    crate::trade::ItemTypeEntry {
                        r#type: Some("Gold Ring".into()),
                        text: None,
                        name: None,
                    },
                    crate::trade::ItemTypeEntry {
                        r#type: Some("Stellar Amulet".into()),
                        text: Some("Astramentis Stellar Amulet".into()),
                        name: Some("Astramentis".into()),
                    },
                    crate::trade::ItemTypeEntry {
                        r#type: Some("Heavy Belt".into()),
                        text: Some("Waistgate Heavy Belt".into()),
                        name: Some("Waistgate".into()),
                    },
                    crate::trade::ItemTypeEntry {
                        r#type: Some("Runemastered Heavy Belt".into()),
                        text: Some("Waistgate Runemastered Heavy Belt".into()),
                        name: Some("Waistgate".into()),
                    },
                ],
            },
        ];

        let exalt = ItemNameResolver::resolve("  exalted orb  ", &groups).unwrap();
        assert_eq!(exalt, (None, Some("Exalted Orb".into())));

        let astra = ItemNameResolver::resolve("Astramentis", &groups).unwrap();
        assert_eq!(astra, (Some("Astramentis".into()), Some("Stellar Amulet".into())));

        let astra_full = ItemNameResolver::resolve("Astramentis Stellar Amulet", &groups).unwrap();
        assert_eq!(astra_full, (Some("Astramentis".into()), Some("Stellar Amulet".into())));

        // Ambiguous unique (multiple base types): name only, so the API returns every variant.
        let waistgate = ItemNameResolver::resolve("waistgate", &groups).unwrap();
        assert_eq!(waistgate, (Some("Waistgate".into()), None));

        // Full display names still resolve to a specific variant via the text branch.
        let waistgate_full =
            ItemNameResolver::resolve("Waistgate Runemastered Heavy Belt", &groups).unwrap();
        assert_eq!(
            waistgate_full,
            (Some("Waistgate".into()), Some("Runemastered Heavy Belt".into()))
        );

        let ring = ItemNameResolver::resolve("Gold Ring", &groups).unwrap();
        assert_eq!(ring, (None, Some("Gold Ring".into())));

        assert_eq!(ItemNameResolver::resolve("foo", &groups), None);
        assert_eq!(ItemNameResolver::resolve("   ", &groups), None);
        assert_eq!(ItemNameResolver::resolve("Gold", &groups), None);
    }

    #[test]
    fn decode_filter_groups_fixture() {
        let json = r#"
        {
          "result": [
            {
              "id": "status_filters",
              "filters": [
                {"id": "status", "option": {"options": [{"id": "online", "text": "In Person (Online)"}, {"id": "any", "text": "Any"}]}}
              ]
            },
            {
              "id": "type_filters",
              "title": "Type Filters",
              "filters": [
                {"id": "rarity", "text": "Item Rarity", "fullSpan": true, "option": {"options": [{"id": null, "text": "Any"}, {"id": "rare", "text": "Rare"}]}},
                {"id": "ilvl", "text": "Item Level", "minMax": true}
              ]
            },
            {
              "id": "trade_filters",
              "title": "Trade Filters",
              "hidden": false,
              "filters": [
                {"id": "account", "text": "Seller Account", "fullSpan": true, "input": {"placeholder": "Enter account name..."}},
                {"id": "price", "text": "Buyout Price", "fullSpan": true, "minMax": true, "option": {"options": [{"id": null, "text": "Exalted Orb Equivalent"}, {"id": "divine", "text": "Divine Orb"}]}}
              ]
            }
          ]
        }
        "#;
        let decoded: crate::trade::TradeFilterData = serde_json::from_str(json).unwrap();
        assert_eq!(
            decoded.result.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(),
            vec!["status_filters", "type_filters", "trade_filters"]
        );
        let status = &decoded.result[0];
        assert_eq!(status.title, None);
        let status_filter = &status.filters[0];
        assert_eq!(status_filter.id, "status");
        let ids: Vec<_> = status_filter
            .option
            .as_ref()
            .unwrap()
            .options
            .iter()
            .map(|o| o.id.clone())
            .collect();
        assert_eq!(ids, vec![Some("online".into()), Some("any".into())]);

        let type_group = &decoded.result[1];
        assert_eq!(type_group.title.as_deref(), Some("Type Filters"));
        let rarity = type_group.filters.iter().find(|f| f.id == "rarity").unwrap();
        assert_eq!(rarity.text.as_deref(), Some("Item Rarity"));
        assert_eq!(rarity.full_span, Some(true));
        assert_eq!(rarity.min_max, None);
        assert_eq!(rarity.option.as_ref().unwrap().options[0].id, None);
        assert_eq!(
            rarity.option.as_ref().unwrap().options[0].text.as_deref(),
            Some("Any")
        );
        assert_eq!(
            rarity.option.as_ref().unwrap().options[1].id.as_deref(),
            Some("rare")
        );
        let ilvl = type_group.filters.iter().find(|f| f.id == "ilvl").unwrap();
        assert_eq!(ilvl.min_max, Some(true));
        assert_eq!(ilvl.option, None);
        assert_eq!(ilvl.input, None);

        let trade_group = &decoded.result[2];
        assert_eq!(trade_group.hidden, Some(false));
        let account = trade_group.filters.iter().find(|f| f.id == "account").unwrap();
        assert_eq!(
            account.input.as_ref().unwrap().placeholder.as_deref(),
            Some("Enter account name...")
        );
        assert_eq!(account.option, None);
        assert_eq!(account.min_max, None);
        let price = trade_group.filters.iter().find(|f| f.id == "price").unwrap();
        assert_eq!(price.min_max, Some(true));
        assert_eq!(
            price
                .option
                .as_ref()
                .unwrap()
                .options
                .iter()
                .map(|o| o.id.clone())
                .collect::<Vec<_>>(),
            vec![None, Some("divine".into())]
        );
    }

    #[test]
    fn strip_poe_trade_markup_cases() {
        assert_eq!(strip_poe_trade_markup("[Bow]"), "Bow");
        assert_eq!(strip_poe_trade_markup("[Physical] Damage"), "Physical Damage");
        assert_eq!(
            strip_poe_trade_markup("[Critical|Critical Hit] Chance"),
            "Critical Hit Chance"
        );
        assert_eq!(strip_poe_trade_markup("[Dexterity|Dex]"), "Dex");
        assert_eq!(strip_poe_trade_markup("[Display|Shown]"), "Shown");
        assert_eq!(
            strip_poe_trade_markup("30% increased [Physical] Damage"),
            "30% increased Physical Damage"
        );
        assert_eq!(
            strip_poe_trade_markup("Bow [Attack|Attacks] have +50% [Surpassing] chance to fire an additional [Projectile]"),
            "Bow Attacks have +50% Surpassing chance to fire an additional Projectile"
        );
        assert_eq!(
            strip_poe_trade_markup("10% increased [ItemRarity|Rarity of Items] found"),
            "10% increased Rarity of Items found"
        );
        assert_eq!(strip_poe_trade_markup("+13 to maximum Life"), "+13 to maximum Life");
        assert_eq!(strip_poe_trade_markup(""), "");
    }

    fn decode_property(json: &str) -> ItemProperty {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn trade_property_rows_use_first_value_text_and_skip_empty() {
        let damage = decode_property(
            r#"{"name": "[Physical] Damage", "values": [["27-51", 1]], "displayMode": 0, "type": 10}"#,
        );
        let bow = decode_property(r#"{"name":"[Bow]","values":[]}"#);
        let multi = decode_property(
            r#"{"name":"Quality","values":[["+20%",1],["Extra",1]]}"#,
        );

        let rows = trade_property_rows(Some(&[bow, damage, multi]));
        assert_eq!(
            rows,
            vec![
                TradeItemPropertyRow {
                    label: "Physical Damage".into(),
                    value: "27-51".into(),
                },
                TradeItemPropertyRow {
                    label: "Quality".into(),
                    value: "+20%, Extra".into(),
                },
            ]
        );
        assert_eq!(trade_property_rows(None), Vec::new());
    }

    fn decode_item(json: &str) -> FetchedItem {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn trade_mod_groups_order_labels_and_markup() {
        let item = decode_item(
            r#"
        {
          "name": "Ventor's Gamble",
          "typeLine": "Gold Ring",
          "implicitMods": [{"description": "10% increased [ItemRarity|Rarity of Items] found"}],
          "explicitMods": [{"description": "+13 to maximum Life"}],
          "runeMods": [{"description": "Rune mod"}],
          "desecratedMods": [{"description": "Desecrated mod"}],
          "mutatedMods": [{"description": "Mutated mod"}]
        }
        "#,
        );
        assert_eq!(
            item.trade_mod_groups(),
            vec![
                TradeModGroup {
                    label: Some("Implicit".into()),
                    mods: vec!["10% increased Rarity of Items found".into()],
                },
                TradeModGroup {
                    label: Some("Rune".into()),
                    mods: vec!["Rune mod".into()],
                },
                TradeModGroup {
                    label: None,
                    mods: vec!["+13 to maximum Life".into()],
                },
                TradeModGroup {
                    label: Some("Desecrated".into()),
                    mods: vec!["Desecrated mod".into()],
                },
                TradeModGroup {
                    label: Some("Mutated".into()),
                    mods: vec!["Mutated mod".into()],
                },
            ]
        );
    }

    fn mod_match(mod_text: &str, template: &str, confidence: f64) -> ModMatch {
        ModMatch {
            r#mod: Mod {
                text: mod_text.to_string(),
                tier: None,
                values: vec![],
            },
            result: MatchResult {
                stat_id: "explicit.stat_1".into(),
                confidence,
                text: template.to_string(),
            },
            r#type: ModType::Explicit,
        }
    }

    #[test]
    fn normalized_mod_text_cases() {
        assert_eq!(
            normalized_mod_text("  +13   to [maximum|Maximum] Life "),
            "+# to maximum life"
        );
        assert_eq!(
            normalized_mod_text("12.5% increased [Attack|Attack] Speed"),
            "#% increased attack speed"
        );
        assert_eq!(normalized_mod_text("+13 to maximum Life"), "+# to maximum life");
    }

    #[test]
    fn extra_listing_mods_detects_unselected_and_strips_markup() {
        let item = decode_item(
            r#"
        {
          "name": "Ventor's Gamble",
          "typeLine": "Gold Ring",
          "implicitMods": [{"description": "10% increased [ItemRarity|Rarity of Items] found"}],
          "explicitMods": [
            {"description": "+13 to maximum Life"},
            {"description": "+23% to [Fire|Fire] Resistance"},
            {"description": "12% increased [Attack|Attack] Speed"}
          ]
        }
        "#,
        );
        let matched = vec![mod_match("+13 to maximum Life", "+# to maximum Life", 1.0)];
        assert_eq!(
            extra_listing_mods(&item, &matched),
            vec![
                "10% increased Rarity of Items found",
                "+23% to Fire Resistance",
                "12% increased Attack Speed",
            ]
        );
    }

    #[test]
    fn extra_listing_mods_matches_actual_text_and_template_with_different_roll() {
        let item = decode_item(
            r#"
        {
          "explicitMods": [
            {"description": "+82 to maximum Life"},
            {"description": "25% increased Movement Speed"}
          ]
        }
        "#,
        );
        let by_template = vec![mod_match("+50 to maximum Life", "+# to maximum Life", 1.0)];
        assert_eq!(
            extra_listing_mods(&item, &by_template),
            vec!["25% increased Movement Speed"]
        );
        let by_actual_text = vec![mod_match(
            "25% increased Movement Speed",
            "#% increased Movement Speed",
            1.0,
        )];
        assert_eq!(
            extra_listing_mods(&item, &by_actual_text),
            vec!["+82 to maximum Life"]
        );
    }

    #[test]
    fn extra_listing_mods_empty_when_no_mod_filters() {
        let item = decode_item(r#"{"explicitMods": [{"description": "+13 to maximum Life"}]}"#);
        assert_eq!(extra_listing_mods(&item, &[]), Vec::<String>::new());
    }

    #[test]
    fn extra_listing_mods_treats_low_confidence_matches_as_extra() {
        let item = decode_item(
            r#"
        {
          "explicitMods": [
            {"description": "+82 to maximum Life"},
            {"description": "+42% to Fire Resistance"},
            {"description": "25% increased Movement Speed"}
          ]
        }
        "#,
        );
        let matched = vec![
            mod_match("+50 to maximum Life", "+# to maximum Life", 1.0),
            mod_match("+30% to Fire Resistance", "+#% to Fire Resistance", 0.3),
        ];
        assert_eq!(
            extra_listing_mods(&item, &matched),
            vec!["+42% to Fire Resistance", "25% increased Movement Speed"]
        );
    }

    #[test]
    fn extra_listing_mods_excludes_pseudo_folded_selected_mods() {
        let item = decode_item(
            r#"
        {
          "explicitMods": [
            {"description": "+82 to maximum Life"},
            {"description": "+45% to Fire Resistance"},
            {"description": "25% increased Movement Speed"}
          ]
        }
        "#,
        );
        let matched = vec![
            mod_match("+40 to maximum Life", "+# to maximum Life", 1.0),
            mod_match("+35% to Fire Resistance", "+#% to Fire Resistance", 1.0),
        ];
        assert_eq!(
            extra_listing_mods(&item, &matched),
            vec!["25% increased Movement Speed"]
        );
    }

    #[test]
    fn extra_listing_mods_dedupes_repeated_listing_mods() {
        let item = decode_item(
            r#"
        {
          "explicitMods": [
            {"description": "+13 to maximum Life"},
            {"description": "25% increased Movement Speed"},
            {"description": "25% increased [Movement|Movement] Speed"}
          ]
        }
        "#,
        );
        let matched = vec![mod_match("+13 to maximum Life", "+# to maximum Life", 1.0)];
        assert_eq!(
            extra_listing_mods(&item, &matched),
            vec!["25% increased Movement Speed"]
        );
    }

    #[test]
    fn stat_mode_title() {
        assert_eq!(TradeStatRow::stat_mode_title("and"), "And");
        assert_eq!(TradeStatRow::stat_mode_title("or"), "Or");
        assert_eq!(TradeStatRow::stat_mode_title("count"), "Count");
        assert_eq!(TradeStatRow::stat_mode_title("not"), "Not");
    }
}
