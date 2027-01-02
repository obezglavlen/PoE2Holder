//! Wire query model for the trade API
//! (port of `TradeQuery` and its nested structs in `Services/TradeClient.swift`).

use serde::{Serialize, Serializer};

// Core owns the pseudo-filter model; the trade query reuses its condition/range types.
pub use poe2holder_core::{StatCondition, ValueRange};

#[derive(Debug, Clone, Serialize)]
pub struct TradeQuery {
    pub query: QueryBody,
    pub sort: SortCriteria,
}

impl TradeQuery {
    /// Default sort: cheapest first.
    /// Estimated trade-site cost for a price check, based on the fields sent on the wire.
    pub(crate) fn complexity(&self) -> usize {
        let body = &self.query;
        let identities = usize::from(body.name.is_some()) + usize::from(body.r#type.is_some());
        let stats: usize = body
            .stats
            .iter()
            .flatten()
            .map(|group| 10 + 5 * group.filters.len())
            .sum();
        let filters = body.filters.as_ref().map_or(0, |filters| {
            let wire = serde_json::to_value(filters).expect("trade filters serialize to JSON");
            let groups = wire.as_object().expect("trade filters are an object");
            let fields: usize = groups
                .values()
                .filter_map(|group| group["filters"].as_object())
                .map(|group| group.len())
                .sum();
            5 * (1 + groups.len() + fields)
        });
        10 + identities * 5 + stats + filters
    }

    pub fn default_sort() -> SortCriteria {
        SortCriteria::price("asc")
    }

    pub fn empty_status() -> StatusFilter {
        StatusFilter {
            option: "any".to_string(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct QueryBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<StatusFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "type")]
    pub r#type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<Vec<StatFilterGroup>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filters: Option<TradeFilters>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatusFilter {
    pub option: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatFilterGroup {
    #[serde(rename = "type")]
    pub r#type: String,
    #[serde(serialize_with = "serialize_conditions")]
    pub filters: Vec<StatCondition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<StatCountValue>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatCountValue {
    pub min: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
}

// Core's StatCondition/ValueRange serialize unset fields as `null`; Swift's
// JSONEncoder omits them, so encode through this wire shape instead.
#[derive(Serialize)]
struct WireRange {
    #[serde(skip_serializing_if = "Option::is_none")]
    option: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<f64>,
}

#[derive(Serialize)]
struct WireCondition<'a> {
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<WireRange>,
    disabled: bool,
}

pub(crate) fn serialize_conditions<S: Serializer>(
    conditions: &[StatCondition],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(conditions.iter().map(|condition| WireCondition {
        id: &condition.id,
        value: (condition.value.is_some() || condition.option.is_some()).then(|| WireRange {
            option: condition.option,
            min: condition.value.as_ref().and_then(|range| range.min),
            max: condition.value.as_ref().and_then(|range| range.max),
        }),
        disabled: condition.disabled,
    }))
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TradeFilters {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_filters: Option<TypeFilters>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub equipment_filters: Option<EquipmentFilters>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub req_filters: Option<ReqFilters>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_filters: Option<MapFilters>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub misc_filters: Option<MiscFilters>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trade_filters: Option<TradePriceFilters>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TypeFilters {
    pub filters: TypeFilterValues,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TypeFilterValues {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<OptionFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rarity: Option<OptionFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ilvl: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<RangeFilter>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct EquipmentFilters {
    pub filters: EquipmentFilterValues,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct EquipmentFilterValues {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub damage: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aps: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crit: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dps: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdps: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edps: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ar: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ev: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub es: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ward: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spirit: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rune_sockets: Option<RangeFilter>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ReqFilters {
    pub filters: ReqFilterValues,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ReqFilterValues {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lvl: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub str: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dex: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub int: Option<RangeFilter>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MapFilters {
    pub filters: MapFilterValues,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MapFilterValues {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_tier: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_packsize: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_iir: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_bonus: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_magic_monsters: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_rare_monsters: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_revives: Option<RangeFilter>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MiscFilters {
    pub filters: MiscFilterValues,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MiscFilterValues {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identified: Option<OptionFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corrupted: Option<OptionFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crafted: Option<OptionFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fractured_item: Option<OptionFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desecrated: Option<OptionFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gem_level: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gem_sockets: Option<RangeFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stack_size: Option<RangeFilter>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TradePriceFilters {
    pub filters: TradePriceFilterValues,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TradePriceFilterValues {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<PriceFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indexed: Option<OptionFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sale_type: Option<OptionFilter>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PriceFilter {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub option: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct OptionFilter {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub option: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, serde::Deserialize)]
pub struct RangeFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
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
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry(&self.key, &self.direction)?;
        map.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn query_omits_unset_option_fields_and_null_range_bounds() {
        let query = TradeQuery {
            query: QueryBody {
                status: Some(TradeQuery::empty_status()),
                name: None,
                r#type: Some("Gold Ring".into()),
                stats: Some(vec![StatFilterGroup {
                    r#type: "and".into(),
                    filters: vec![
                        StatCondition {
                            id: "explicit.stat_1".into(),
                            option: None,
                            value: Some(ValueRange {
                                min: Some(10.0),
                                max: None,
                            }),
                            disabled: false,
                        },
                        StatCondition {
                            id: "explicit.stat_2".into(),
                            option: None,
                            value: None,
                            disabled: true,
                        },
                    ],
                    value: None,
                }]),
                filters: Some(TradeFilters {
                    type_filters: Some(TypeFilters {
                        filters: TypeFilterValues {
                            rarity: Some(OptionFilter {
                                option: Some("unique".into()),
                            }),
                            ilvl: Some(RangeFilter {
                                min: Some(80.0),
                                max: None,
                            }),
                            ..Default::default()
                        },
                    }),
                    ..Default::default()
                }),
            },
            sort: TradeQuery::default_sort(),
        };

        let value = serde_json::to_value(&query).unwrap();
        assert_eq!(
            value,
            json!({
                "query": {
                    "status": {"option": "any"},
                    "type": "Gold Ring",
                    "stats": [{
                        "type": "and",
                        "filters": [
                            {"id": "explicit.stat_1", "value": {"min": 10.0}, "disabled": false},
                            {"id": "explicit.stat_2", "disabled": true}
                        ]
                    }],
                    "filters": {
                        "type_filters": {
                            "filters": {
                                "rarity": {"option": "unique"},
                                "ilvl": {"min": 80.0}
                            }
                        }
                    }
                },
                "sort": {"price": "asc"}
            })
        );

        let raw = serde_json::to_string(&value).unwrap();
        assert!(!raw.contains("null"));
    }

    #[test]
    fn stat_sort_serializes_as_a_single_key_map() {
        let query = TradeQuery {
            query: QueryBody {
                status: Some(TradeQuery::empty_status()),
                ..Default::default()
            },
            sort: SortCriteria::field("stat.explicit.stat_3299347043", "desc"),
        };
        let value = serde_json::to_value(&query).unwrap();
        assert_eq!(
            value["sort"],
            json!({"stat.explicit.stat_3299347043": "desc"})
        );
    }
}
