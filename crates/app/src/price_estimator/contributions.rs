//! Compare listings under the actual successful trade query. A single pooled
//! search can supply missing controls for all selected modifiers.

use std::collections::{BTreeMap, HashSet};

use poe2holder_core::{ModMatch, ModType, ModifierContribution, StatCondition, StatTemplates};

use crate::trade::{FetchedItem, FetchedListing};
use crate::trade_query::{StatCountValue, TradeQuery};
use crate::trade_tab_query::strip_poe_trade_markup;

use super::{PriceEstimator, PriceSummary, PricedResult};

enum Presence {
    Absent,
    Present(Option<f64>),
    Unknown,
}

impl Presence {
    fn satisfies(&self, condition: &StatCondition) -> bool {
        let Self::Present(value) = self else {
            return false;
        };
        let Some(range) = &condition.value else {
            return true;
        };
        value.is_some_and(|value| {
            range.min.is_none_or(|min| value >= min) && range.max.is_none_or(|max| value <= max)
        })
    }
}

fn presence(item: &FetchedItem, modifier: &ModMatch) -> Presence {
    let (key, group) = match modifier.r#type {
        ModType::Explicit => ("explicitMods", &item.explicit_mods),
        ModType::Implicit => ("implicitMods", &item.implicit_mods),
        ModType::Crafted => ("craftedMods", &item.crafted_mods),
        ModType::Fractured => ("fracturedMods", &item.fractured_mods),
        ModType::Enchant => ("enchantMods", &item.enchant_mods),
        ModType::Rune => ("runeMods", &item.rune_mods),
        ModType::Desecrated => ("desecratedMods", &item.desecrated_mods),
    };
    let Some(lines) = group else {
        return Presence::Unknown;
    };
    let hashes = item.mod_hashes.as_ref().and_then(|groups| groups.get(key));
    let mut found = Presence::Absent;
    let template = StatTemplates::normalize(&modifier.r#mod.text);
    for (index, line) in lines.iter().enumerate() {
        let text = strip_poe_trade_markup(line);
        if text.trim().is_empty() {
            return Presence::Unknown;
        }
        let hash = hashes
            .and_then(|list| list.get(index))
            .and_then(|hash| hash.as_deref());
        let matches = match hash {
            Some(hash) => hash.strip_prefix("stat.") == Some(modifier.result.stat_id.as_str()),
            None => StatTemplates::normalize(&text) == template,
        };
        if matches {
            if !matches!(found, Presence::Absent) {
                return Presence::Unknown;
            }
            let value = modifier.listing_value(&text);
            if value.is_none() && modifier.result.text.contains('#') {
                return Presence::Unknown;
            }
            found = Presence::Present(value);
        }
    }
    found
}

struct Target<'a> {
    modifier: &'a ModMatch,
    condition: Option<&'a StatCondition>,
    with: Vec<f64>,
    without: Vec<f64>,
}

impl Target<'_> {
    fn needs_comparison(&self) -> bool {
        self.condition.is_some()
            && self.with.len() >= ModifierContribution::MIN_LISTINGS
            && self.without.len() < ModifierContribution::MIN_LISTINGS
    }
}

fn targets<'a>(matched: &'a [ModMatch], conditions: &'a [StatCondition]) -> Vec<Target<'a>> {
    let mut targets = Vec::new();
    for modifier in matched {
        let id = &modifier.result.stat_id;
        // An aggregate or an ambiguous stat cannot isolate one clipboard row.
        if id.starts_with("pseudo.")
            || id.contains('|')
            || matched.iter().filter(|m| m.result.stat_id == *id).count() != 1
        {
            continue;
        }
        let condition = conditions.iter().find(|c| c.id == *id);
        if condition.is_some_and(|c| c.option.is_some()) {
            continue;
        }
        targets.push(Target {
            modifier,
            condition,
            with: Vec::new(),
            without: Vec::new(),
        });
    }
    targets
}

fn collect(
    targets: &mut [Target<'_>],
    listings: &[PricedResult],
    currency: &str,
    seen: &mut HashSet<String>,
    require_all: bool,
) {
    for result in listings {
        let FetchedListing { id, item, listing } = &result.listing;
        let Some(price) = &listing.price else {
            continue;
        };
        let Some(amount) = price.amount.filter(|v| v.is_finite() && *v > 0.0) else {
            continue;
        };
        if id.is_empty()
            || currency.is_empty()
            || price.currency.as_deref() != Some(currency)
            || item.identified == Some(false)
            || !seen.insert(id.clone())
        {
            continue;
        }
        let values: Vec<_> = targets
            .iter()
            .map(|target| presence(item, target.modifier))
            .collect();
        // A relaxed result may miss several selected filters. Only the target
        // may differ, and a low roll is neither an absent nor a qualifying mod.
        let missing: Vec<_> = targets
            .iter()
            .zip(&values)
            .enumerate()
            .filter(|(_, (target, value))| target.condition.is_some_and(|c| !value.satisfies(c)))
            .map(|(index, _)| index)
            .collect();
        if require_all && !missing.is_empty() {
            continue;
        }
        for (index, (target, value)) in targets.iter_mut().zip(values).enumerate() {
            if !missing.is_empty() && missing.as_slice() != [index] {
                continue;
            }
            match value {
                Presence::Absent => target.without.push(amount),
                Presence::Present(_) if missing.is_empty() => target.with.push(amount),
                _ => {}
            }
        }
    }
}

fn compare(
    matched: &[ModMatch],
    query: &TradeQuery,
    listings: &[PricedResult],
    currency: &str,
    fetch_pool: impl FnOnce(&TradeQuery) -> Option<Vec<PricedResult>>,
) -> BTreeMap<usize, ModifierContribution> {
    let groups = query.query.stats.as_deref().unwrap_or_default();
    let group = groups.first();
    let conditions = group.map_or(&[][..], |group| group.filters.as_slice());
    let mut targets = targets(matched, conditions);
    let all_known = conditions
        .iter()
        .all(|condition| targets.iter().any(|t| t.condition == Some(condition)));
    if groups.len() > 1 || group.is_some_and(|g| g.r#type != "and" && !all_known) {
        return BTreeMap::new();
    }
    let mut seen = HashSet::new();
    let strict = group.is_some_and(|g| g.r#type == "and");
    collect(&mut targets, listings, currency, &mut seen, strict);
    if all_known && strict && targets.iter().any(Target::needs_comparison) {
        // Keep every non-stat filter intact. The original AND results already
        // supply the matching side, so request only listings missing one stat.
        let mut pool = query.clone();
        if conditions.len() == 1 {
            pool.query.stats = None;
        } else if let Some(groups) = &mut pool.query.stats {
            let count = conditions.len() as i64 - 1;
            groups[0].r#type = "count".into();
            groups[0].value = Some(StatCountValue {
                min: count,
                max: Some(count),
            });
        }
        if let Some(extra) = fetch_pool(&pool) {
            collect(&mut targets, &extra, currency, &mut seen, false);
        }
    }
    targets
        .into_iter()
        .filter_map(|mut target| {
            let estimate = ModifierContribution::compare(&mut target.with, &mut target.without)?;
            Some((target.modifier.index, estimate))
        })
        .collect()
}

impl PriceEstimator {
    pub(super) fn add_contributions(&self, summary: &mut PriceSummary) {
        let (Some(item), Some(query)) = (&summary.source_item, &summary.trade_query) else {
            return;
        };
        if !item.identified
            || !self.mod_matcher.is_loaded()
            || summary.failed_fetch_batches > 0
            || !summary.omitted_trade_filters.is_empty()
            || summary.results.len() < ModifierContribution::MIN_LISTINGS
        {
            return;
        }
        let (matched, _) = self.mod_matcher.match_all(item, None);
        summary.modifier_contributions = compare(
            &matched,
            query,
            &summary.results,
            &summary.currency,
            |pool| {
                let market = self.search_and_fetch(pool, &summary.league).ok()?;
                (market.failed_fetch_batches == 0).then_some(market.results)
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trade_query::{
        QueryBody, RangeFilter, StatFilterGroup, TradeFilters, TypeFilterValues, TypeFilters,
    };
    use poe2holder_core::{ItemParser, ModMatcher, StatEntry, ValueRange};

    fn modifiers() -> Vec<ModMatch> {
        let item = ItemParser::parse("Item Class: Rings\nRarity: Rare\nTest\nGold Ring\n--------\n+70 to maximum Life\n+25% to Cold Resistance\n+50 to maximum Mana").unwrap();
        let matcher = ModMatcher::new();
        matcher.load_stats(&[
            StatEntry::new("explicit.life", "# to maximum Life", Some("explicit")),
            StatEntry::new("explicit.cold", "#% to Cold Resistance", Some("explicit")),
            StatEntry::new("explicit.mana", "# to maximum Mana", Some("explicit")),
        ]);
        matcher.match_all(&item, None).0
    }

    fn query(conditions: &[(&str, f64)]) -> TradeQuery {
        let filters = conditions
            .iter()
            .map(|(id, min)| StatCondition {
                id: id.to_string(),
                value: Some(ValueRange {
                    min: Some(*min),
                    max: None,
                }),
                option: None,
                disabled: false,
            })
            .collect();
        TradeQuery {
            query: QueryBody {
                r#type: Some("Gold Ring".into()),
                stats: Some(vec![StatFilterGroup {
                    r#type: "and".into(),
                    filters,
                    value: None,
                }]),
                filters: Some(TradeFilters {
                    type_filters: Some(TypeFilters {
                        filters: TypeFilterValues {
                            ilvl: Some(RangeFilter {
                                min: Some(75.0),
                                max: None,
                            }),
                            ..Default::default()
                        },
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            },
            sort: TradeQuery::default_sort(),
        }
    }

    fn listings(prefix: &str, price: f64, mods: &[&str]) -> Vec<PricedResult> {
        (0..3)
            .map(|index| PricedResult {
                id: uuid::Uuid::new_v4(),
                listing: serde_json::from_value(serde_json::json!({
                    "id": format!("{prefix}-{index}"),
                    "item": {"explicitMods": mods, "identified": true},
                    "listing": {"price": {"amount": price, "currency": "divine"}}
                }))
                .unwrap(),
                chaos_value: None,
                whisper: None,
            })
            .collect()
    }

    #[test]
    fn selected_modifiers_share_one_pool_and_keep_the_other_filters() {
        let query = query(&[("explicit.life", 70.0), ("explicit.cold", 25.0)]);
        let primary = listings(
            "both",
            10.0,
            &["+80 to maximum Life", "+30% to Cold Resistance"],
        );
        let mut extra = listings("no-cold", 5.0, &["+80 to maximum Life"]);
        extra.extend(listings("no-life", 8.0, &["+30% to Cold Resistance"]));
        extra.extend(listings("low-life", 2.0, &["+10 to maximum Life"]));
        extra.extend(listings("neither", 1.0, &["+1 to maximum Mana"]));
        extra.extend(primary.clone());
        let estimates = compare(&modifiers(), &query, &primary, "divine", |pool| {
            let main = serde_json::to_value(&query).unwrap();
            let pooled = serde_json::to_value(pool).unwrap();
            assert_eq!(main["query"]["filters"], pooled["query"]["filters"]);
            assert_eq!(main["query"]["type"], pooled["query"]["type"]);
            assert_eq!(pooled["query"]["stats"][0]["type"], "count");
            assert_eq!(
                pooled["query"]["stats"][0]["value"],
                serde_json::json!({"min":1,"max":1})
            );
            assert_eq!(
                pooled["query"]["stats"][0]["filters"],
                main["query"]["stats"][0]["filters"]
            );
            Some(extra)
        });
        assert_eq!(estimates[&0].without_median, 8.0);
        assert_eq!(estimates[&1].percent(), 50.0);
        assert_eq!(estimates[&1].with_count, 3);
        assert_eq!(estimates[&1].without_count, 3);
        assert!(!estimates.contains_key(&2));
    }

    #[test]
    fn unchecked_modifiers_reuse_existing_results_without_an_extra_search() {
        let mut query = query(&[]);
        query.query.stats = None;
        let mut results = listings("with", 10.0, &["+80 to maximum [Life|Life]"]);
        results.extend(listings("without", 5.0, &["+50 to maximum Mana"]));
        let estimates = compare(&modifiers(), &query, &results, "divine", |_| {
            panic!("unexpected search")
        });
        assert_eq!(estimates[&0].percent(), 50.0);
        assert_eq!(estimates[&2].percent(), -100.0);
        assert!(!estimates.contains_key(&1));
    }

    #[test]
    fn relaxed_results_recheck_other_minimums_after_a_filter_change() {
        let mut query = query(&[("explicit.life", 70.0), ("explicit.cold", 25.0)]);
        let group = &mut query.query.stats.as_mut().unwrap()[0];
        group.r#type = "count".into();
        group.value = Some(StatCountValue { min: 1, max: None });
        let mut results = listings(
            "both",
            10.0,
            &["+80 to maximum Life", "+30% to Cold Resistance"],
        );
        results.extend(listings("no-cold", 5.0, &["+75 to maximum Life"]));
        let compare_results = |query: &TradeQuery| {
            compare(&modifiers(), query, &results, "divine", |_| {
                panic!("unexpected search")
            })
        };
        assert_eq!(compare_results(&query)[&1].percent(), 50.0);
        query.query.stats.as_mut().unwrap()[0].filters[0]
            .value
            .as_mut()
            .unwrap()
            .min = Some(80.0);
        assert!(compare_results(&query).is_empty());
    }

    #[test]
    fn missing_details_duplicate_ids_and_other_currencies_do_not_fill_a_sparse_sample() {
        let mut query = query(&[]);
        query.query.stats = None;
        let mut results = listings("with", 10.0, &["+80 to maximum Life"]);
        let mut absent = listings("without", 5.0, &["+25% to Cold Resistance"]);
        absent[1].listing.id = absent[0].listing.id.clone();
        absent[2].listing.listing.price.as_mut().unwrap().currency = Some("exalted".into());
        results.extend(absent);
        let mut unknown = listings("unknown", 2.0, &[]);
        for listing in &mut unknown {
            listing.listing.item.explicit_mods = None;
        }
        results.extend(unknown);
        assert!(
            compare(&modifiers(), &query, &results, "divine", |_| panic!(
                "unexpected search"
            ))
            .is_empty()
        );
    }

    #[test]
    fn failed_comparison_keeps_estimates_from_the_original_listings() {
        let query = query(&[("explicit.life", 70.0)]);
        let mut results = listings(
            "with",
            10.0,
            &["+80 to maximum Life", "+50 to maximum Mana"],
        );
        results.extend(listings("without", 5.0, &["+80 to maximum Life"]));
        let estimates = compare(&modifiers(), &query, &results, "divine", |_| None);
        assert_eq!(estimates.len(), 1);
        assert_eq!(estimates[&2].percent(), 50.0);
    }

    #[test]
    fn trade_hashes_distinguish_similar_modifier_text() {
        let matched = modifiers();
        let mut item = FetchedItem {
            explicit_mods: Some(vec!["+85 to maximum Life".into()]),
            mod_hashes: Some(BTreeMap::from([(
                "explicitMods".into(),
                vec![Some("stat.explicit.other".into())],
            )])),
            ..Default::default()
        };
        assert!(matches!(presence(&item, &matched[0]), Presence::Absent));
        item.mod_hashes
            .as_mut()
            .unwrap()
            .get_mut("explicitMods")
            .unwrap()[0] = Some("stat.explicit.life".into());
        assert!(matches!(
            presence(&item, &matched[0]),
            Presence::Present(Some(85.0))
        ));
    }
}
