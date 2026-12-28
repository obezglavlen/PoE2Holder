//! Base stat filter rows and API ranges (port of `BaseStatFilter` from
//! `UI/ItemComponents.swift`, `BaseStatFilters` from `Services/PriceEstimator.swift`,
//! and the row helpers from `Services/LiveSearchStore.swift`).
//!
//! Kept in the app crate so `PriceEstimator` can depend on them without depending on the UI.

use poe2holder_core::{item::trade_equipment_upper_bound, parsed_item_derived, ParsedItem};
use serde::{Deserialize, Serialize};

use crate::trade::swift_double_string;
use crate::trade_query::RangeFilter;
use crate::trade_tab_query::parse_number;

/// One editable base-stat threshold row (min/max as typed by the user).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseStatFilter {
    pub min: String,
    pub max: String,
    pub enabled: bool,
}

impl Default for BaseStatFilter {
    fn default() -> Self {
        Self {
            min: String::new(),
            max: String::new(),
            enabled: true,
        }
    }
}

impl BaseStatFilter {
    /// Fixed row order, matching the trade API keys in `BaseStatFilters`.
    pub const LABELS: [&'static str; 11] = [
        "DPS", "pDPS", "eDPS", "Armour", "Evasion", "ES", "Crit", "APS", "Ward", "Block", "Spirit",
    ];

    pub fn range(&self) -> Option<RangeFilter> {
        if !self.enabled {
            return None;
        }
        let lo = if self.min.is_empty() {
            None
        } else {
            parse_number(&self.min)
        };
        let hi = if self.max.is_empty() {
            None
        } else {
            parse_number(&self.max)
        };
        if lo.is_none() && hi.is_none() {
            return None;
        }
        Some(RangeFilter { min: lo, max: hi })
    }

    /// Pre-fill ranges around current stats, allowing for potential 20% quality in trade.
    pub fn hydrated(from: Option<&ParsedItem>) -> Vec<BaseStatFilter> {
        let derived = from.map(parsed_item_derived);
        let stat = |value: Option<i32>| value.map(|v| v as f64);
        let values: [Option<f64>; 11] = [
            derived.as_ref().and_then(|i| i.dps),
            derived.as_ref().and_then(|i| i.physical_dps),
            derived.as_ref().and_then(|i| i.elemental_dps),
            stat(derived.as_ref().and_then(|i| i.armour)),
            stat(derived.as_ref().and_then(|i| i.evasion)),
            stat(derived.as_ref().and_then(|i| i.energy_shield)),
            derived.as_ref().and_then(|i| i.crit_chance),
            derived.as_ref().and_then(|i| i.attacks_per_second),
            stat(derived.as_ref().and_then(|i| i.ward)),
            stat(derived.as_ref().and_then(|i| i.block_chance)),
            stat(derived.as_ref().and_then(|i| i.spirit)),
        ];
        Self::LABELS
            .iter()
            .enumerate()
            .map(|(index, _)| match values[index] {
                None => BaseStatFilter::default(),
                Some(value) => BaseStatFilter {
                    min: ((value * 0.9).floor() as i64).to_string(),
                    max: ((from.map_or(value, |item| trade_equipment_upper_bound(item, index, value)) * 1.1).ceil() as i64).to_string(),
                    enabled: true,
                },
            })
            .collect()
    }
}

/// User-supplied equipment stat ranges for mod-based searches, keyed like the trade API.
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

impl BaseStatFilters {
    pub fn is_empty(&self) -> bool {
        self.dps.is_none()
            && self.pdps.is_none()
            && self.edps.is_none()
            && self.ar.is_none()
            && self.ev.is_none()
            && self.es.is_none()
            && self.crit.is_none()
            && self.aps.is_none()
            && self.ward.is_none()
            && self.block.is_none()
            && self.spirit.is_none()
    }

    /// Stable string for the summary cache key.
    pub fn cache_descriptor(&self) -> String {
        fn f(r: &Option<RangeFilter>) -> String {
            match r {
                None => "-".to_string(),
                Some(r) => format!(
                    "{}-{}",
                    r.min.map(swift_double_string).unwrap_or_default(),
                    r.max.map(swift_double_string).unwrap_or_default()
                ),
            }
        }
        [
            f(&self.dps),
            f(&self.pdps),
            f(&self.edps),
            f(&self.ar),
            f(&self.ev),
            f(&self.es),
            f(&self.crit),
            f(&self.aps),
            f(&self.ward),
            f(&self.block),
            f(&self.spirit),
        ]
        .join(",")
    }

    /// Maps the 11 editable rows (in `BaseStatFilter::LABELS` order) to API filters.
    pub fn from_filters(filters: &[BaseStatFilter]) -> Self {
        let range = |index: usize| filters.get(index).and_then(|filter| filter.range());
        Self {
            dps: range(0),
            pdps: range(1),
            edps: range(2),
            ar: range(3),
            ev: range(4),
            es: range(5),
            crit: range(6),
            aps: range(7),
            ward: range(8),
            block: range(9),
            spirit: range(10),
        }
    }
}

// MARK: - Editor row helpers

/// Swift `String(value)` for a Double (compact whole numbers, otherwise the plain description).
pub fn compact_number(value: f64) -> String {
    if !value.is_finite() || value != value.round() || value.abs() >= 1e15 {
        return swift_double_string(value);
    }
    format!("{}", value as i64)
}

/// Indices into `BaseStatFilter::LABELS` for the base stats that exist on this item.
pub fn relevant_base_stat_indices(item: Option<&ParsedItem>) -> Vec<usize> {
    let Some(item) = item else {
        return Vec::new();
    };
    let item = parsed_item_derived(item);
    let mut indices: Vec<usize> = Vec::new();
    // Weapons: DPS, pDPS, eDPS
    if item.dps.is_some()
        || item.physical_dps.is_some()
        || item.elemental_dps.is_some()
        || item.attacks_per_second.is_some()
    {
        indices.extend([0, 1, 2]);
    }
    if item.armour.is_some() {
        indices.push(3);
    }
    if item.evasion.is_some() {
        indices.push(4);
    }
    if item.energy_shield.is_some() {
        indices.push(5);
    }
    if item.crit_chance.is_some() {
        indices.push(6);
    }
    if item.attacks_per_second.is_some() {
        indices.push(7);
    }
    if item.ward.is_some() {
        indices.push(8);
    }
    if item.block_chance.is_some() {
        indices.push(9);
    }
    if item.spirit.is_some() {
        indices.push(10);
    }
    indices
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
                .and_then(|r| r.min)
                .map(compact_number)
                .unwrap_or_default(),
            max: range
                .as_ref()
                .and_then(|r| r.max)
                .map(compact_number)
                .unwrap_or_default(),
            enabled: true,
        })
        .collect()
}

pub fn rows_to_base_stat_filters(rows: &[BaseStatFilter]) -> BaseStatFilters {
    BaseStatFilters::from_filters(rows)
}

/// Editable rows for an item: stats present on the item plus any row with a stored bound.
pub fn editable_base_stat_indices(item: &ParsedItem, rows: &[BaseStatFilter]) -> Vec<usize> {
    let stored: Vec<usize> = (0..rows.len())
        .filter(|&index| !rows[index].min.is_empty() || !rows[index].max.is_empty())
        .collect();
    let mut indices = relevant_base_stat_indices(Some(item));
    indices.extend(stored);
    indices.sort_unstable();
    indices.dedup();
    indices
}

#[cfg(test)]
mod tests {
    use super::*;
    use poe2holder_core::Rarity;

    #[test]
    fn base_stat_filters_map_from_editor_rows() {
        let mut rows = BaseStatFilter::hydrated(None);
        rows[4].min = "400".to_string(); // Evasion, user-edited; max left blank
        let filters = BaseStatFilters::from_filters(&rows);
        assert_eq!(filters.ev.as_ref().and_then(|r| r.min), Some(400.0));
        assert_eq!(filters.ev.as_ref().and_then(|r| r.max), None);
        assert!(filters.dps.is_none());
        assert!(!filters.is_empty());
        assert!(BaseStatFilters::from_filters(&BaseStatFilter::hydrated(None)).is_empty());
    }

    #[test]
    fn base_stat_filter_row_conversion_round_trips() {
        let filters = BaseStatFilters {
            dps: Some(RangeFilter {
                min: Some(100.0),
                max: Some(250.0),
            }),
            es: Some(RangeFilter {
                min: Some(500.0),
                max: None,
            }),
            ..Default::default()
        };
        let rows = base_stat_filters_to_rows(&filters);
        assert_eq!(rows.len(), 11);
        assert_eq!(
            rows[0],
            BaseStatFilter {
                min: "100".to_string(),
                max: "250".to_string(),
                enabled: true,
            }
        );
        assert_eq!(
            rows[5],
            BaseStatFilter {
                min: "500".to_string(),
                max: String::new(),
                enabled: true,
            }
        );
        assert_eq!(rows_to_base_stat_filters(&rows), filters);
    }

    #[test]
    fn editable_base_stat_indices_union_relevant_and_stored() {
        let mut weapon = ParsedItem::new(Rarity::Rare, "Bow", "Bow");
        weapon.dps = Some(300.0);
        weapon.physical_dps = Some(200.0);
        weapon.elemental_dps = Some(100.0);
        let mut rows = BaseStatFilter::hydrated(None);
        rows[5].min = "500".to_string();
        assert_eq!(editable_base_stat_indices(&weapon, &rows), vec![0, 1, 2, 5]);

        let mut armour = ParsedItem::new(Rarity::Rare, "Plate", "Plate");
        armour.armour = Some(1000);
        armour.evasion = Some(200);
        armour.energy_shield = Some(100);
        assert_eq!(editable_base_stat_indices(&armour, &rows), vec![3, 4, 5]);
    }

    #[test]
    fn base_stat_filter_rejects_non_finite_and_invalid_input() {
        assert!(BaseStatFilter {
            min: "nan".to_string(),
            ..Default::default()
        }
        .range()
        .is_none());
        assert!(BaseStatFilter {
            max: "inf".to_string(),
            ..Default::default()
        }
        .range()
        .is_none());
        assert!(BaseStatFilter {
            min: "abc".to_string(),
            ..Default::default()
        }
        .range()
        .is_none());
        assert_eq!(
            BaseStatFilter {
                min: " 100 ".to_string(),
                ..Default::default()
            }
            .range(),
            Some(RangeFilter {
                min: Some(100.0),
                max: None,
            })
        );
        assert!(rows_to_base_stat_filters(&[BaseStatFilter {
            min: "nan".to_string(),
            max: "inf".to_string(),
            enabled: true,
        }])
        .is_empty());

        let non_finite = BaseStatFilters {
            dps: Some(RangeFilter {
                min: Some(f64::NAN),
                max: None,
            }),
            ..Default::default()
        };
        assert!(rows_to_base_stat_filters(&base_stat_filters_to_rows(&non_finite)).is_empty());
    }

    #[test]
    fn hydrated_rows_floor_min_and_ceil_max() {
        let mut item = ParsedItem::new(Rarity::Rare, "Plate", "Plate");
        item.quality = Some(20);
        item.dps = Some(300.0);
        item.armour = Some(487);
        let rows = BaseStatFilter::hydrated(Some(&item));
        assert_eq!(rows.len(), 11);
        // floor(300 * 0.9) / ceil(300 * 1.1)
        assert_eq!(rows[0].min, "270");
        assert_eq!(rows[0].max, "330");
        assert_eq!(rows[3].min, "438"); // floor(438.3)
        assert_eq!(rows[3].max, "536"); // ceil(535.7)
        assert_eq!(rows[1], BaseStatFilter::default());
        assert_eq!(rows[2], BaseStatFilter::default());
        assert_eq!(rows[4], BaseStatFilter::default());
        assert_eq!(rows[5], BaseStatFilter::default());
        for row in &rows[6..] {
            assert_eq!(row, &BaseStatFilter::default());
        }
    }

    #[test]
    fn hydrated_ranges_include_trade_quality_projection() {
        let mut item = ParsedItem::new(Rarity::Rare, "Test", "Test");
        item.quality = Some(0);
        item.armour = Some(1000);
        item.evasion = Some(500);
        item.energy_shield = Some(250);
        item.dps = Some(300.0);
        item.physical_dps = Some(100.0);
        item.elemental_dps = Some(200.0);
        let rows = BaseStatFilter::hydrated(Some(&item));
        assert_eq!((&*rows[0].min, &*rows[0].max), ("270", "352"));
        assert_eq!((&*rows[2].min, &*rows[2].max), ("180", "221"));
        assert_eq!((&*rows[3].min, &*rows[3].max), ("900", "1320"));
        assert!(rows[4].max.parse::<i32>().unwrap() >= 600);
        assert!(rows[5].max.parse::<i32>().unwrap() >= 300);
    }


    #[test]
    fn hydrated_rows_cover_crit_aps_ward_block_and_spirit() {
        let mut item = ParsedItem::new(Rarity::Rare, "Plate", "Plate");
        item.crit_chance = Some(6.5);
        item.attacks_per_second = Some(1.5);
        item.ward = Some(40);
        item.block_chance = Some(30);
        item.spirit = Some(80);
        let rows = BaseStatFilter::hydrated(Some(&item));
        assert_eq!(rows[6].min, "5"); // floor(5.85)
        assert_eq!(rows[6].max, "8"); // ceil(7.15)
        assert_eq!(rows[7].min, "1"); // floor(1.35)
        assert_eq!(rows[7].max, "2"); // ceil(1.65)
        assert_eq!(rows[8].min, "36");
        assert_eq!(rows[8].max, "44");
        assert_eq!(rows[9].min, "27");
        assert_eq!(rows[9].max, "33");
        assert_eq!(rows[10].min, "72");
        assert_eq!(rows[10].max, "88");
    }

    #[test]
    fn relevant_indices_include_crit_aps_ward_block_and_spirit() {
        let mut item = ParsedItem::new(Rarity::Rare, "Plate", "Plate");
        item.crit_chance = Some(5.0);
        item.ward = Some(50);
        item.block_chance = Some(20);
        item.spirit = Some(100);
        assert_eq!(relevant_base_stat_indices(Some(&item)), vec![6, 8, 9, 10]);

        let mut weapon = ParsedItem::new(Rarity::Rare, "Bow", "Bow");
        weapon.attacks_per_second = Some(1.2);
        assert_eq!(relevant_base_stat_indices(Some(&weapon)), vec![0, 1, 2, 7]);
    }

    #[test]
    fn property_crit_chance_reaches_relevant_and_hydrated() {
        let mut item = ParsedItem::new(Rarity::Rare, "Test Blade", "Vaal Blade");
        item.properties = vec![poe2holder_core::ItemProperty {
            name: "Critical Strike Chance".to_string(),
            values: vec![vec!["6.5%".to_string()]],
            display_mode: None,
            r#type: None,
        }];
        assert!(item.crit_chance.is_none());
        assert_eq!(relevant_base_stat_indices(Some(&item)), vec![6]);
        let rows = BaseStatFilter::hydrated(Some(&item));
        assert_eq!(rows[6].min, "5");
        assert_eq!(rows[6].max, "8");
    }

    #[test]
    fn cache_descriptor_is_stable_and_positional() {
        let empty = BaseStatFilters::default();
        assert_eq!(empty.cache_descriptor(), "-,-,-,-,-,-,-,-,-,-,-");

        let filters = BaseStatFilters {
            dps: Some(RangeFilter {
                min: Some(100.0),
                max: Some(250.0),
            }),
            ev: Some(RangeFilter {
                min: Some(400.0),
                max: None,
            }),
            es: Some(RangeFilter {
                min: None,
                max: Some(500.0),
            }),
            ..Default::default()
        };
        assert_eq!(
            filters.cache_descriptor(),
            "100.0-250.0,-,-,-,400.0-,-500.0,-,-,-,-,-"
        );
    }
}
