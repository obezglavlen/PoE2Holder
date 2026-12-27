//! Price estimation: parse → match → search → fetch → price
//! (port of `Services/PriceEstimator.swift`).
//!
//! Sync facade over the async Swift actor; the summary cache is in-memory only.
//! In-flight coalescing / generation guarding lives in the app shell, not here.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use poe2holder_core::{
    Mod, ModMatcher, ModMatch, ParsedItem, PseudoConversion, PseudoConverter, Rarity,
    StatCondition, ValueRange,
};
use uuid::Uuid;

use crate::base_stats::BaseStatFilters;
use crate::cache;
use crate::logger::log;
use crate::scout::Poe2ScoutClient;
use crate::trade::{FetchedListing, TradeClient, TradeError, TradeSearchResult};
use crate::trade_query::{
    EquipmentFilterValues, EquipmentFilters, MapFilterValues, MapFilters, MiscFilterValues,
    MiscFilters, OptionFilter, QueryBody, RangeFilter, StatCountValue, StatFilterGroup,
    TradeFilters, TradeQuery, TypeFilterValues, TypeFilters,
};

// MARK: - Price Summary

/// Query strategy used to build a summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryMode {
    /// Unique/currency: exact name match.
    Exact,
    /// Rare/waystone/magic: all matched mods ANDed.
    Similar,
    /// Fallback: count of matched mods.
    Relaxed,
}

impl QueryMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            QueryMode::Exact => "exact",
            QueryMode::Similar => "similar",
            QueryMode::Relaxed => "relaxed",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PricedResult {
    pub id: Uuid,
    pub listing: FetchedListing,
    pub chaos_value: Option<f64>,
    pub whisper: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PriceSummary {
    pub id: Uuid,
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
    pub league: String,
    pub source_item: Option<ParsedItem>,
    pub matched: Vec<ModMatch>,
    pub unmatched: Vec<Mod>,
    pub listings: Vec<FetchedListing>,
    pub is_cached: bool,
}

impl PriceSummary {
    /// Human-readable label for the dominant listing currency id.
    pub fn currency_label(&self) -> String {
        match self.currency.to_lowercase().as_str() {
            "divine" => "Divine".to_string(),
            "chaos" => "Chaos".to_string(),
            "exalted" => "Exalted".to_string(),
            "alch" => "Alchemy".to_string(),
            "regal" => "Regal".to_string(),
            "vaal" => "Vaal".to_string(),
            "annul" => "Annulment".to_string(),
            "mirror" => "Mirror".to_string(),
            "aug" => "Augmentation".to_string(),
            "transmute" => "Transmutation".to_string(),
            _ => self.currency.clone(),
        }
    }

    /// Merge live-search listings into this summary (deduped by listing id) and re-aggregate prices.
    pub fn appending(&self, new_results: &[PricedResult]) -> PriceSummary {
        let known: HashSet<&str> = self
            .results
            .iter()
            .map(|result| result.listing.id.as_str())
            .collect();
        let fresh: Vec<PricedResult> = new_results
            .iter()
            .filter(|result| !known.contains(result.listing.id.as_str()))
            .cloned()
            .collect();
        if fresh.is_empty() {
            return self.clone();
        }
        let fresh_count = fresh.len() as i64;
        let mut combined = fresh;
        combined.extend(self.results.iter().cloned());
        let aggregate = {
            let entries: Vec<(f64, &str)> = combined
                .iter()
                .filter_map(|result| {
                    let price = result.listing.listing.price.as_ref()?;
                    Some((price.amount?, price.currency.as_deref()?))
                })
                .collect();
            PriceMath::aggregate(&entries)
        };
        let listings = combined
            .iter()
            .map(|result| result.listing.clone())
            .collect();
        PriceSummary {
            id: Uuid::new_v4(),
            query_mode: self.query_mode,
            results: combined,
            min_price: aggregate.min,
            max_price: aggregate.max,
            median_price: aggregate.median,
            mean_price: aggregate.mean,
            total_listings: self.total_listings + fresh_count,
            matched_mods: self.matched_mods,
            unmatched_mods: self.unmatched_mods,
            search_id: self.search_id.clone(),
            currency: aggregate.currency.unwrap_or_else(|| self.currency.clone()),
            league: self.league.clone(),
            source_item: self.source_item.clone(),
            matched: self.matched.clone(),
            unmatched: self.unmatched.clone(),
            listings,
            is_cached: false,
        }
    }
}

/// Lightweight result of a search-only plan (search id + matched mods, no listing fetch/pricing).
#[derive(Debug, Clone)]
pub struct ItemSearchPlanResult {
    pub search_id: Option<String>,
    pub matched: Vec<ModMatch>,
    pub query_mode: QueryMode,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PriceError {
    NoClipboardText,
    ParseFailed,
    NotEnoughMods,
    SearchFailed(TradeError),
    NoResults,
    TooFewResults(usize),
    NetworkUnavailable,
}

impl fmt::Display for PriceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PriceError::NoClipboardText => f.write_str("Clipboard empty"),
            PriceError::ParseFailed => f.write_str("Not a valid PoE2 item"),
            PriceError::NotEnoughMods => f.write_str("No mods to search"),
            PriceError::SearchFailed(error) => write!(f, "{error}"),
            PriceError::NoResults => f.write_str("No matching listings"),
            PriceError::TooFewResults(count) => write!(f, "Only {count} results found"),
            PriceError::NetworkUnavailable => f.write_str("No network connection"),
        }
    }
}

impl std::error::Error for PriceError {}

// MARK: - Price math

/// Port of `PriceMath.Aggregate`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PriceAggregate {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub median: Option<f64>,
    pub mean: Option<f64>,
    /// The currency label for the dominant currency, or none if no priced entries.
    pub currency: Option<String>,
}

/// Pure price aggregation, kept outside the estimator so it can be unit tested directly.
pub struct PriceMath;

impl PriceMath {
    /// Given (amount, currency) pairs, aggregate by dominant currency.
    pub fn aggregate<S: AsRef<str>>(entries: &[(f64, S)]) -> PriceAggregate {
        if entries.is_empty() {
            return PriceAggregate::default();
        }
        let mut by_currency: HashMap<String, Vec<f64>> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for (amount, currency) in entries {
            let currency = currency.as_ref();
            let values = by_currency.entry(currency.to_string()).or_insert_with(|| {
                order.push(currency.to_string());
                Vec::new()
            });
            values.push(*amount);
        }
        let mut dominant = order.first().cloned().unwrap();
        let mut best: isize = -1;
        for currency in &order {
            let count = by_currency[currency].len() as isize;
            if count > best {
                best = count;
                dominant = currency.clone();
            }
        }
        let mut sorted = by_currency.remove(&dominant).unwrap();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
        let median = {
            let m = sorted.len() / 2;
            if sorted.len() % 2 == 0 {
                (sorted[m - 1] + sorted[m]) / 2.0
            } else {
                sorted[m]
            }
        };
        PriceAggregate {
            min: sorted.first().copied(),
            max: sorted.last().copied(),
            median: Some(median),
            mean: Some(mean),
            currency: Some(dominant),
        }
    }

    /// Widens each mod value by ±20% in both directions and returns an overall [min,max],
    /// guaranteeing min <= max even for negative values. Returns none for an empty input.
    pub fn padded_range(values: &[f64]) -> Option<(f64, f64)> {
        if values.is_empty() {
            return None;
        }
        let mut candidates: Vec<f64> = Vec::with_capacity(values.len() * 2);
        for value in values {
            candidates.push(value * 0.8);
            candidates.push(value * 1.2);
        }
        let min = candidates
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        let max = candidates
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        Some((min, max))
    }
}

// MARK: - Service

struct SummaryCacheEntry {
    summary: PriceSummary,
    expires_at: Instant,
}

/// Orchestrates price checking: parse → match → search → fetch → price.
/// Shared app-wide; clients and the mod matcher are injected so stats are fetched once.
pub struct PriceEstimator {
    trade_client: Arc<TradeClient>,
    scout_client: Arc<Poe2ScoutClient>,
    mod_matcher: Arc<ModMatcher>,
    // PriceSummary holds non-persistable API models, so summaries live in memory with the same TTLs.
    summary_cache: Mutex<HashMap<String, SummaryCacheEntry>>,
}

const MAX_SEARCH_RESULTS: usize = 20;
const MIN_RESULTS_FOR_SUMMARY: i64 = 3;
const MAX_FETCH_BATCH_SIZE: usize = 10;
const MAX_SUMMARY_CACHE_ENTRIES: usize = 200;

/// Port of the private `ModSearchPlan` struct in `PriceEstimator.swift`.
struct ModSearchPlan {
    matched: Vec<ModMatch>,
    unmatched: Vec<Mod>,
    conversion: PseudoConversion,
    cache_key: String,
    all_stat_filters: Vec<StatCondition>,
    active_count: usize,
    stat_group: StatFilterGroup,
    category: Option<String>,
    search_type: Option<String>,
    type_filters: TradeFilters,
}

impl ModSearchPlan {
    fn and_query(&self) -> TradeQuery {
        TradeQuery {
            query: QueryBody {
                status: Some(TradeQuery::empty_status()),
                name: None,
                r#type: self.search_type.clone(),
                stats: Some(vec![self.stat_group.clone()]),
                filters: Some(self.type_filters.clone()),
            },
            sort: TradeQuery::default_sort(),
        }
    }

    fn relaxed_query(&self) -> TradeQuery {
        let relaxed_group = StatFilterGroup {
            r#type: "count".to_string(),
            filters: self.all_stat_filters.clone(),
            value: Some(StatCountValue {
                min: (self.active_count as i64 - 2).max(1),
                max: None,
            }),
        };
        TradeQuery {
            query: QueryBody {
                status: Some(TradeQuery::empty_status()),
                name: None,
                r#type: self.search_type.clone(),
                stats: Some(vec![relaxed_group]),
                filters: Some(self.type_filters.clone()),
            },
            sort: TradeQuery::default_sort(),
        }
    }
}

struct SearchAndFetchResult {
    results: Vec<PricedResult>,
    total: i64,
    search_id: String,
}

impl PriceEstimator {
    pub fn new(
        trade_client: Arc<TradeClient>,
        scout_client: Arc<Poe2ScoutClient>,
        mod_matcher: Arc<ModMatcher>,
    ) -> Self {
        Self {
            trade_client,
            scout_client,
            mod_matcher,
            summary_cache: Mutex::new(HashMap::new()),
        }
    }

    /// Price check a parsed item against the given league using every mod.
    pub fn estimate(&self, item: &ParsedItem, league: &str) -> Result<PriceSummary, PriceError> {
        self.estimate_with_mods(item, league, None, &BaseStatFilters::default())
    }

    /// Price check using only the mods at `selected_mod_indices` (indices into `item.all_mods()`).
    /// Pass `None` to use every mod. Exact-match items (uniques, currency, gems) ignore the selection.
    /// `base_stats` adds user-supplied DPS/armour/evasion/ES ranges for mod-based searches.
    pub fn estimate_with_mods(
        &self,
        item: &ParsedItem,
        league: &str,
        selected_mod_indices: Option<&HashSet<usize>>,
        base_stats: &BaseStatFilters,
    ) -> Result<PriceSummary, PriceError> {
        match item.rarity {
            Rarity::Currency | Rarity::Gem | Rarity::Unique => {
                self.estimate_exact(item, league)
            }
            Rarity::Rare | Rarity::Waystone | Rarity::Magic => {
                self.estimate_mod_search(item, league, selected_mod_indices, base_stats)
            }
            _ => Err(PriceError::NotEnoughMods),
        }
    }

    // MARK: - Exact match (uniques, currency, gems)

    /// Query shared by exact price checks and search-only plans.
    /// Gems/currency are type-only: the trade API rejects gem/currency display names in `name`.
    pub fn exact_query(item: &ParsedItem) -> TradeQuery {
        let mut name: Option<String> = None;
        let mut filters: Option<TradeFilters> = None;

        if item.rarity == Rarity::Unique {
            name = Some(item.name.clone());
            filters = Some(TradeFilters {
                type_filters: Some(TypeFilters {
                    filters: TypeFilterValues {
                        category: None,
                        rarity: Some(option_filter("unique")),
                        ilvl: None,
                        quality: None,
                    },
                }),
                ..Default::default()
            });
        } else if item.rarity == Rarity::Gem {
            let mut misc_values = MiscFilterValues::default();
            if let Some(gem_level) = item.gem_level {
                misc_values.gem_level = Some(RangeFilter {
                    min: Some(gem_level as f64),
                    max: Some(gem_level as f64),
                });
            }
            if item.corrupted {
                misc_values.corrupted = Some(option_filter("true"));
            }
            filters = Some(TradeFilters {
                misc_filters: Some(MiscFilters {
                    filters: misc_values,
                }),
                ..Default::default()
            });
        }

        TradeQuery {
            query: QueryBody {
                status: Some(TradeQuery::empty_status()),
                name,
                r#type: Some(item.base_type.clone()),
                stats: None,
                filters,
            },
            sort: TradeQuery::default_sort(),
        }
    }

    fn estimate_exact(&self, item: &ParsedItem, league: &str) -> Result<PriceSummary, PriceError> {
        let cache_key = Self::cache_key_for(item, league, "exact");
        if let Some(cached) = self.cached_summary(&cache_key) {
            return Ok(cached);
        }

        log(&format!(
            "Exact search: {} ({}) league={league}",
            item.name,
            item.rarity.as_str()
        ));

        let query = Self::exact_query(item);
        let results = self.search_and_fetch(&query, league)?;
        let search_id = Some(results.search_id.clone());
        let summary = Self::build_summary(
            results,
            QueryMode::Exact,
            league,
            item,
            Vec::new(),
            Vec::new(),
            search_id,
        );

        self.store_summary(&summary, &cache_key, cache::ttl::PRICE_CHECK);
        Ok(summary)
    }

    // MARK: - Mod-based search (rares, waystones, magic)

    fn build_mod_search_plan(
        &self,
        item: &ParsedItem,
        league: &str,
        selected_mod_indices: Option<&HashSet<usize>>,
        base_stats: &BaseStatFilters,
    ) -> Result<ModSearchPlan, PriceError> {
        // The startup preload may still be running or may have failed; load stats on demand.
        if !self.mod_matcher.is_loaded() {
            log("Trade stats not loaded yet; fetching before matching");
            match self.trade_client.get_stats() {
                Ok(stats) => {
                    self.mod_matcher.load_stats(&stats);
                    log(&format!("Trade stats loaded: {} entries", stats.len()));
                }
                Err(error) => {
                    log(&format!("Trade stats load failed: {error}"));
                    return Err(PriceError::SearchFailed(TradeError::NetworkError(format!(
                        "Could not load trade stats: {error}"
                    ))));
                }
            }
        }

        let (matched, unmatched) = self.mod_matcher.match_all(item, selected_mod_indices);
        let selection_label = match selected_mod_indices {
            Some(indices) => {
                let mut sorted: Vec<usize> = indices.iter().copied().collect();
                sorted.sort_unstable();
                format!("{sorted:?}")
            }
            None => "all".to_string(),
        };
        log(&format!(
            "Mod match for {}: {} matched, {} unmatched (selected: {selection_label})",
            item.name,
            matched.len(),
            unmatched.len()
        ));

        if matched.is_empty() {
            return Err(PriceError::NotEnoughMods);
        }

        let available = self.mod_matcher.stat_ids();
        let conversion = PseudoConverter::convert(&matched, Some(&available));

        let selection_key = match selected_mod_indices {
            Some(indices) => {
                let mut sorted: Vec<usize> = indices.iter().copied().collect();
                sorted.sort_unstable();
                sorted
                    .iter()
                    .map(|index| index.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            }
            None => "all".to_string(),
        };
        let mode = format!(
            "similar:{}:base:{}:pseudo:{}",
            selection_key,
            base_stats.cache_descriptor(),
            conversion.pseudo_ids.join(",")
        );
        let cache_key = Self::cache_key_for(item, league, &mode);

        // Build explicit AND filters for matched mods not folded into pseudo totals
        let explicit_stat_filters: Vec<StatCondition> = matched
            .iter()
            .enumerate()
            .filter(|(index, _)| !conversion.consumed_indices.contains(index))
            .map(|(_, mod_match)| {
                let value_range = PriceMath::padded_range(&mod_match.r#mod.values).map(|(min, max)| {
                    ValueRange {
                        min: Some(min),
                        max: Some(max),
                    }
                });
                StatCondition {
                    id: mod_match.result.stat_id.clone(),
                    value: value_range,
                    disabled: mod_match.result.confidence < 0.5,
                }
            })
            .collect();
        let mut all_stat_filters = conversion.pseudo_filters.clone();
        all_stat_filters.extend(explicit_stat_filters);
        let active_count = all_stat_filters.iter().filter(|f| !f.disabled).count();
        let enabled_filters: Vec<StatCondition> = all_stat_filters
            .iter()
            .filter(|f| !f.disabled)
            .cloned()
            .collect();
        if enabled_filters.is_empty() {
            return Err(PriceError::NotEnoughMods);
        }

        let stat_group = StatFilterGroup {
            r#type: "and".to_string(),
            filters: enabled_filters,
            value: None,
        };

        let category = Self::category_for_item_class(item.item_class.as_deref());
        let equipment_filters = Self::equipment_filters(base_stats);
        // Waystones rely on the map.waystone category plus map_tier; the API rejects item type strings.
        // Magic names don't match the type line, so rely on category + rarity (base type when the class has no category).
        let search_type: Option<String>;
        let search_rarity: Option<OptionFilter>;
        let map_filters: Option<MapFilters>;
        match item.rarity {
            Rarity::Waystone => {
                search_type = None; // category "map.waystone" is already set, type isn't needed
                search_rarity = None;
                map_filters = item.waystone_tier.map(|tier| MapFilters {
                    filters: MapFilterValues {
                        map_tier: Some(RangeFilter {
                            min: Some(tier as f64),
                            max: Some(tier as f64),
                        }),
                        ..Default::default()
                    },
                });
            }
            Rarity::Magic => {
                search_type = if category.is_none() {
                    Some(item.base_type.clone())
                } else {
                    None
                };
                search_rarity = Some(option_filter("magic"));
                map_filters = None;
            }
            _ => {
                search_type = Some(item.base_type.clone());
                search_rarity = Some(option_filter("rare"));
                map_filters = None;
            }
        }
        let type_filters = TradeFilters {
            type_filters: Some(TypeFilters {
                filters: TypeFilterValues {
                    category: category
                        .clone()
                        .map(|category| option_filter(&category)),
                    rarity: search_rarity,
                    ilvl: item.item_level.map(|ilvl| RangeFilter {
                        min: Some((ilvl - 5).max(0) as f64),
                        max: Some((ilvl + 5) as f64),
                    }),
                    quality: None,
                },
            }),
            equipment_filters,
            map_filters,
            ..Default::default()
        };
        Ok(ModSearchPlan {
            matched,
            unmatched,
            conversion,
            cache_key,
            all_stat_filters,
            active_count,
            stat_group,
            category,
            search_type,
            type_filters,
        })
    }

    fn estimate_mod_search(
        &self,
        item: &ParsedItem,
        league: &str,
        selected_mod_indices: Option<&HashSet<usize>>,
        base_stats: &BaseStatFilters,
    ) -> Result<PriceSummary, PriceError> {
        let plan = self.build_mod_search_plan(item, league, selected_mod_indices, base_stats)?;
        if let Some(cached) = self.cached_summary(&plan.cache_key) {
            return Ok(cached);
        }

        log(&format!(
            "Mod search: {} league={league} type={} rarity={} category={} filters={:?} pseudo={:?}",
            item.name,
            plan.search_type.as_deref().unwrap_or("nil"),
            item.rarity.as_str(),
            plan.category.as_deref().unwrap_or("nil"),
            plan.stat_group
                .filters
                .iter()
                .map(|filter| filter.id.as_str())
                .collect::<Vec<_>>(),
            plan.conversion.pseudo_ids
        ));

        // First attempt: AND all mods
        let (results, mode) = self.run_mod_search(
            &plan,
            &item.name,
            "Relaxed search",
            |query| self.search_and_fetch(query, league),
            |result| result.total,
        )?;

        let search_id = Some(results.search_id.clone());
        let summary = Self::build_summary(
            results,
            mode,
            league,
            item,
            plan.matched,
            plan.unmatched,
            search_id,
        );

        self.store_summary(&summary, &plan.cache_key, cache::ttl::PRICE_CHECK);
        Ok(summary)
    }

    /// Search-id + matched-mod plan for live searches/imports: searches only, no listing fetch or pricing.
    pub fn plan_search(
        &self,
        item: &ParsedItem,
        league: &str,
        selected_mod_indices: Option<&HashSet<usize>>,
        base_stats: &BaseStatFilters,
    ) -> Result<ItemSearchPlanResult, PriceError> {
        match item.rarity {
            Rarity::Currency | Rarity::Gem | Rarity::Unique => {
                let query = Self::exact_query(item);
                let result = self.search_trade(&query, league)?;
                Ok(ItemSearchPlanResult {
                    search_id: Some(result.id),
                    matched: Vec::new(),
                    query_mode: QueryMode::Exact,
                })
            }
            Rarity::Rare | Rarity::Waystone | Rarity::Magic => {
                let plan =
                    self.build_mod_search_plan(item, league, selected_mod_indices, base_stats)?;
                log(&format!(
                    "Mod search plan: {} league={league} type={} rarity={} category={} filters={:?} pseudo={:?}",
                    item.name,
                    plan.search_type.as_deref().unwrap_or("nil"),
                    item.rarity.as_str(),
                    plan.category.as_deref().unwrap_or("nil"),
                    plan.stat_group
                        .filters
                        .iter()
                        .map(|filter| filter.id.as_str())
                        .collect::<Vec<_>>(),
                    plan.conversion.pseudo_ids
                ));
                let (result, mode) = self.run_mod_search(
                    &plan,
                    &item.name,
                    "Relaxed search plan",
                    |query| self.search_trade(query, league),
                    |result| result.total,
                )?;
                Ok(ItemSearchPlanResult {
                    search_id: Some(result.id),
                    matched: plan.matched,
                    query_mode: mode,
                })
            }
            _ => Err(PriceError::NotEnoughMods),
        }
    }

    // MARK: - Pure helpers

    pub fn should_relax(total: i64, active_count: usize) -> bool {
        total < MIN_RESULTS_FOR_SUMMARY && active_count > 3
    }

    pub fn category_for_item_class(item_class: Option<&str>) -> Option<String> {
        let c = item_class?.to_lowercase();
        let category = match c.as_str() {
            "body armours" => "armour.chest",
            "helmets" => "armour.helmet",
            "gloves" => "armour.gloves",
            "boots" => "armour.boots",
            "shields" => "armour.shield",
            "foci" => "armour.focus",
            "quivers" => "armour.quiver",
            "amulets" => "accessory.amulet",
            "rings" => "accessory.ring",
            "belts" => "accessory.belt",
            "one hand swords" => "weapon.onesword",
            "two hand swords" => "weapon.twosword",
            "one hand axes" => "weapon.oneaxe",
            "two hand axes" => "weapon.twoaxe",
            "one hand maces" => "weapon.onemace",
            "two hand maces" => "weapon.twomace",
            "staves" => "weapon.staff",
            "quarterstaves" => "weapon.warstaff",
            "bows" => "weapon.bow",
            "crossbows" => "weapon.crossbow",
            "wands" => "weapon.wand",
            "sceptres" => "weapon.sceptre",
            "spears" => "weapon.spear",
            "flails" => "weapon.flail",
            "claws" => "weapon.claw",
            "daggers" => "weapon.dagger",
            "maps" => "map.waystone",
            "waystones" => "map.waystone",
            "tablets" => "map.tablet",
            _ => return None,
        };
        Some(category.to_string())
    }

    // MARK: - Private Helpers

    /// Run the AND query, falling back to relaxed count mode when too few results match.
    fn run_mod_search<T, F, G>(
        &self,
        plan: &ModSearchPlan,
        item_name: &str,
        log_prefix: &str,
        search: F,
        total: G,
    ) -> Result<(T, QueryMode), PriceError>
    where
        F: Fn(&TradeQuery) -> Result<T, PriceError>,
        G: Fn(&T) -> i64,
    {
        let first = search(&plan.and_query())?;
        if !Self::should_relax(total(&first), plan.active_count) {
            return Ok((first, QueryMode::Similar));
        }
        // Relaxed: use "count" mode — at least N-2 mods
        log(&format!(
            "{log_prefix}: {item_name} min={} mods",
            (plan.active_count as i64 - 2).max(1)
        ));
        let relaxed = search(&plan.relaxed_query())?;
        Ok((relaxed, QueryMode::Relaxed))
    }

    /// Build equipment stat ranges from the user-edited base stat filters.
    fn equipment_filters(base_stats: &BaseStatFilters) -> Option<EquipmentFilters> {
        if base_stats.is_empty() {
            return None;
        }
        Some(EquipmentFilters {
            filters: EquipmentFilterValues {
                dps: base_stats.dps.clone(),
                pdps: base_stats.pdps.clone(),
                edps: base_stats.edps.clone(),
                ar: base_stats.ar.clone(),
                ev: base_stats.ev.clone(),
                es: base_stats.es.clone(),
                crit: base_stats.crit.clone(),
                aps: base_stats.aps.clone(),
                ward: base_stats.ward.clone(),
                block: base_stats.block.clone(),
                spirit: base_stats.spirit.clone(),
                ..Default::default()
            },
        })
    }

    fn search_trade(
        &self,
        query: &TradeQuery,
        league: &str,
    ) -> Result<TradeSearchResult, PriceError> {
        self.trade_client.search(league, query).map_err(|error| {
            log(&format!("Trade search error: {error}"));
            PriceError::SearchFailed(error)
        })
    }

    fn search_and_fetch(
        &self,
        query: &TradeQuery,
        league: &str,
    ) -> Result<SearchAndFetchResult, PriceError> {
        let search_result = self.search_trade(query, league)?;

        log(&format!(
            "Trade search returned {} total, id={}",
            search_result.total, search_result.id
        ));

        if search_result.result.is_empty() {
            // Keep the search id so the UI can still open this exact search on the trade site.
            return Ok(SearchAndFetchResult {
                results: Vec::new(),
                total: 0,
                search_id: search_result.id,
            });
        }

        // Fetch first N results in API-sized batches (max 10 ids per fetch)
        let fetch_ids: Vec<String> = search_result
            .result
            .iter()
            .take(MAX_SEARCH_RESULTS)
            .cloned()
            .collect();
        let mut listings: Vec<FetchedListing> = Vec::new();
        for batch in fetch_ids.chunks(MAX_FETCH_BATCH_SIZE) {
            match self.trade_client.fetch(batch, &search_result.id, None) {
                Ok(fetched) => listings.extend(fetched),
                Err(error) => log(&format!("Trade fetch error: {error}")),
            }
        }

        // Fetch the exchange snapshot once for the whole batch; on failure skip conversions instead of retrying per listing.
        let rates = if listings.is_empty() {
            None
        } else {
            let rates = self.scout_client.fetch_snapshot(league);
            if rates.is_none() {
                log(&format!(
                    "Poe2Scout snapshot unavailable for {league}; skipping currency conversions"
                ));
            }
            rates
        };

        let mut priced = self.price_listings(&listings, rates.as_ref());
        priced.sort_by(|a, b| {
            let lhs = a.chaos_value.unwrap_or(f64::INFINITY);
            let rhs = b.chaos_value.unwrap_or(f64::INFINITY);
            lhs.partial_cmp(&rhs).unwrap_or(std::cmp::Ordering::Equal)
        });
        Ok(SearchAndFetchResult {
            results: priced,
            total: search_result.total,
            search_id: search_result.id,
        })
    }

    /// Price live-search listings with the Poe2Scout snapshot for `league`.
    pub fn price_live_listings(
        &self,
        listings: &[FetchedListing],
        league: &str,
    ) -> Vec<PricedResult> {
        if listings.is_empty() {
            return Vec::new();
        }
        let rates = self.scout_client.fetch_snapshot(league);
        self.price_listings(listings, rates.as_ref())
    }

    fn price_listings(
        &self,
        listings: &[FetchedListing],
        rates: Option<&HashMap<String, f64>>,
    ) -> Vec<PricedResult> {
        listings
            .iter()
            .map(|listing| {
                let price = listing.listing.price.as_ref();
                let chaos_value = match (rates, price) {
                    (Some(rates), Some(price)) => match (price.amount, price.currency.as_deref()) {
                        (Some(amount), Some(currency)) => {
                            self.scout_client.convert_chaos(amount, currency, rates)
                        }
                        _ => None,
                    },
                    _ => None,
                };
                PricedResult {
                    id: Uuid::new_v4(),
                    listing: listing.clone(),
                    chaos_value,
                    whisper: listing.listing.whisper.clone(),
                }
            })
            .collect()
    }

    fn build_summary(
        results: SearchAndFetchResult,
        query_mode: QueryMode,
        league: &str,
        item: &ParsedItem,
        matched: Vec<ModMatch>,
        unmatched: Vec<Mod>,
        search_id: Option<String>,
    ) -> PriceSummary {
        // Always return a summary, even for 1–2 listings or zero results, so the UI can show
        // whatever was found and still offer "Open in Trade" for the search.
        // Compute the summary from raw listing prices so it never depends on currency conversion.
        let aggregate = {
            let priced_entries: Vec<(f64, &str)> = results
                .results
                .iter()
                .filter_map(|result| {
                    let price = result.listing.listing.price.as_ref()?;
                    Some((price.amount?, price.currency.as_deref()?))
                })
                .collect();
            PriceMath::aggregate(&priced_entries)
        };
        let listings = results
            .results
            .iter()
            .map(|result| result.listing.clone())
            .collect();

        PriceSummary {
            id: Uuid::new_v4(),
            query_mode,
            results: results.results,
            min_price: aggregate.min,
            max_price: aggregate.max,
            median_price: aggregate.median,
            mean_price: aggregate.mean,
            total_listings: results.total,
            matched_mods: matched.len(),
            unmatched_mods: unmatched.len(),
            search_id,
            currency: aggregate.currency.unwrap_or_else(|| "chaos".to_string()),
            league: league.to_string(),
            source_item: Some(item.clone()),
            matched,
            unmatched,
            listings,
            is_cached: false,
        }
    }

    fn cached_summary(&self, key: &str) -> Option<PriceSummary> {
        let mut summary_cache = self
            .summary_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = summary_cache.get(key)?;
        if entry.expires_at <= Instant::now() {
            summary_cache.remove(key);
            return None;
        }
        let summary = &entry.summary;
        Some(PriceSummary {
            id: Uuid::new_v4(),
            query_mode: summary.query_mode,
            results: summary.results.clone(),
            min_price: summary.min_price,
            max_price: summary.max_price,
            median_price: summary.median_price,
            mean_price: summary.mean_price,
            total_listings: summary.total_listings,
            matched_mods: summary.matched_mods,
            unmatched_mods: summary.unmatched_mods,
            search_id: summary.search_id.clone(),
            currency: summary.currency.clone(),
            league: summary.league.clone(),
            source_item: summary.source_item.clone(),
            matched: summary.matched.clone(),
            unmatched: summary.unmatched.clone(),
            listings: summary.listings.clone(),
            is_cached: true,
        })
    }

    fn store_summary(&self, summary: &PriceSummary, key: &str, ttl: Duration) {
        let mut summary_cache = self
            .summary_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        summary_cache.insert(
            key.to_string(),
            SummaryCacheEntry {
                summary: summary.clone(),
                expires_at: Instant::now() + ttl,
            },
        );
        Self::prune_summary_cache(&mut summary_cache);
    }

    fn prune_summary_cache(summary_cache: &mut HashMap<String, SummaryCacheEntry>) {
        if summary_cache.len() <= MAX_SUMMARY_CACHE_ENTRIES {
            return;
        }
        let now = Instant::now();
        // Drop expired first, then oldest by expiry.
        summary_cache.retain(|_, entry| entry.expires_at > now);
        if summary_cache.len() > MAX_SUMMARY_CACHE_ENTRIES {
            let mut sorted: Vec<(String, Instant)> = summary_cache
                .iter()
                .map(|(key, entry)| (key.clone(), entry.expires_at))
                .collect();
            sorted.sort_by_key(|(_, expires_at)| *expires_at);
            let excess = summary_cache.len() - MAX_SUMMARY_CACHE_ENTRIES;
            for (key, _) in sorted.into_iter().take(excess) {
                summary_cache.remove(&key);
            }
        }
    }

    /// Deterministic 64-bit FNV-1a hash. Swift's `String.hashValue` is salted per process;
    /// the summary cache key is in-memory only and never persisted, so a stable hash keeps it
    /// deterministic across runs without changing behavior.
    fn stable_hash(text: &str) -> u64 {
        const OFFSET_BASIS: u64 = 0xcbf29ce484222325;
        const PRIME: u64 = 0x100000001b3;
        let mut hash = OFFSET_BASIS;
        for byte in text.as_bytes() {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(PRIME);
        }
        hash
    }

    fn cache_key_for(item: &ParsedItem, league: &str, mode: &str) -> String {
        let mut mod_texts: Vec<String> = item
            .all_mods()
            .into_iter()
            .map(|mod_| mod_.text)
            .collect();
        mod_texts.sort();
        let mod_key = mod_texts.join("|");
        let opt_int = |value: Option<i32>| value.map(|v| v.to_string()).unwrap_or_else(|| "-".to_string());
        format!(
            "price:{league}:{mode}:{}:{}:{}:{}:{}:{}:{}:{}",
            item.rarity.as_str(),
            item.name,
            item.base_type,
            opt_int(item.item_level),
            opt_int(item.gem_level),
            opt_int(item.quality),
            item.corrupted,
            Self::stable_hash(&mod_key)
        )
    }
}

fn option_filter(option: &str) -> OptionFilter {
    OptionFilter {
        option: Some(option.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trade::{FetchedItem, ListingInfo, ListingPrice};
    use poe2holder_core::StatEntry;

    fn test_cache(name: &str) -> cache::CacheStore {
        let dir = std::env::temp_dir().join(format!(
            "poe2holder-price-test-{}-{}",
            name,
            Uuid::new_v4()
        ));
        cache::CacheStore::at(dir)
    }

    fn loaded_matcher() -> Arc<ModMatcher> {
        let matcher = Arc::new(ModMatcher::new());
        matcher.load_stats(&[
            StatEntry::new("explicit.stat_3299347043", "+# to maximum Life", Some("explicit")),
            StatEntry::new("explicit.stat_3515684682", "+#% to Cold Resistance", Some("explicit")),
            StatEntry::new("pseudo.pseudo_total_life", "total Life", None),
        ]);
        matcher
    }

    fn test_estimator(name: &str) -> (PriceEstimator, Arc<ModMatcher>) {
        let trade = Arc::new(TradeClient::new(test_cache(&format!("{name}-trade"))));
        let scout = Arc::new(Poe2ScoutClient::new(test_cache(&format!("{name}-scout"))));
        let matcher = loaded_matcher();
        let estimator = PriceEstimator::new(trade, scout, Arc::clone(&matcher));
        (estimator, matcher)
    }

    fn life_item(rarity: Rarity, name: &str, base_type: &str, class: Option<&str>) -> ParsedItem {
        let mut item = ParsedItem::new(rarity, name, base_type);
        item.item_class = class.map(str::to_string);
        item.explicit_mods = vec![Mod {
            text: "+45 to maximum Life".to_string(),
            tier: None,
            values: vec![45.0],
        }];
        item
    }

    fn sample_listing(id: &str, amount: Option<f64>, currency: Option<&str>) -> FetchedListing {
        FetchedListing {
            id: id.to_string(),
            item: FetchedItem::default(),
            listing: ListingInfo {
                price: match (amount, currency) {
                    (Some(amount), Some(currency)) => Some(ListingPrice {
                        r#type: None,
                        amount: Some(amount),
                        currency: Some(currency.to_string()),
                    }),
                    _ => None,
                },
                whisper: Some(format!("@seller {id}")),
                ..Default::default()
            },
        }
    }

    fn sample_summary(listing_id: &str, amount: f64, currency: &str) -> PriceSummary {
        let listing = sample_listing(listing_id, Some(amount), Some(currency));
        PriceSummary {
            id: Uuid::new_v4(),
            query_mode: QueryMode::Exact,
            results: vec![PricedResult {
                id: Uuid::new_v4(),
                listing: listing.clone(),
                chaos_value: Some(amount),
                whisper: listing.listing.whisper.clone(),
            }],
            min_price: Some(amount),
            max_price: Some(amount),
            median_price: Some(amount),
            mean_price: Some(amount),
            total_listings: 1,
            matched_mods: 0,
            unmatched_mods: 0,
            search_id: Some("search-1".to_string()),
            currency: currency.to_string(),
            league: "Standard".to_string(),
            source_item: None,
            matched: Vec::new(),
            unmatched: Vec::new(),
            listings: vec![listing],
            is_cached: false,
        }
    }

    // MARK: PriceMath

    #[test]
    fn price_aggregation() {
        let a = PriceMath::aggregate(&[
            (4.0, "alch"),
            (2.0, "alch"),
            (3.0, "alch"),
            (50.0, "chaos"),
        ]);
        assert_eq!(a.currency.as_deref(), Some("alch")); // dominant = alch (3 vs 1)
        assert_eq!(a.min, Some(2.0));
        assert_eq!(a.max, Some(4.0));
        assert_eq!(a.median, Some(3.0));
        assert_eq!(a.mean, Some(3.0));
    }

    #[test]
    fn price_aggregation_empty() {
        let a = PriceMath::aggregate::<&str>(&[]);
        assert_eq!(a.median, None);
        assert_eq!(a.currency, None);
        assert_eq!(a.min, None);
        assert_eq!(a.max, None);
        assert_eq!(a.mean, None);
    }

    #[test]
    fn price_aggregation_even_count() {
        let a = PriceMath::aggregate(&[(1.0, "chaos"), (3.0, "chaos")]);
        assert_eq!(a.median, Some(2.0));
        assert_eq!(a.mean, Some(2.0));
        assert_eq!(a.currency.as_deref(), Some("chaos"));
    }

    #[test]
    fn price_math_two_listings() {
        let aggregate = PriceMath::aggregate(&[(10.0, "chaos"), (20.0, "chaos")]);
        assert_eq!(aggregate.currency.as_deref(), Some("chaos"));
        assert_eq!(aggregate.min, Some(10.0));
        assert_eq!(aggregate.max, Some(20.0));
        assert_eq!(aggregate.median, Some(15.0));
        assert_eq!(aggregate.mean, Some(15.0));
    }

    #[test]
    fn price_aggregation_dominant_tie_picks_first_seen() {
        let a = PriceMath::aggregate(&[(5.0, "chaos"), (10.0, "divine")]);
        assert_eq!(a.currency.as_deref(), Some("chaos"));
        assert_eq!(a.median, Some(5.0));
        assert_eq!(a.min, Some(5.0));
        assert_eq!(a.max, Some(5.0));
    }

    #[test]
    fn padded_range_negative_value() {
        let range = PriceMath::padded_range(&[-23.0]).unwrap();
        assert!((range.0 - (-27.6)).abs() < 0.0001);
        assert!((range.1 - (-18.4)).abs() < 0.0001);
        assert!(range.0 <= range.1);
    }

    #[test]
    fn padded_range_positive_value() {
        let range = PriceMath::padded_range(&[100.0]).unwrap();
        assert!((range.0 - 80.0).abs() < 0.0001);
        assert!((range.1 - 120.0).abs() < 0.0001);
    }

    #[test]
    fn padded_range_empty() {
        assert!(PriceMath::padded_range(&[]).is_none());
    }

    #[test]
    fn padded_range_uses_widest_bounds_across_values() {
        let range = PriceMath::padded_range(&[10.0, 20.0]).unwrap();
        assert!((range.0 - 8.0).abs() < 1e-9);
        assert!((range.1 - 24.0).abs() < 1e-9);
        let mixed = PriceMath::padded_range(&[-10.0, 10.0]).unwrap();
        assert!((mixed.0 - -12.0).abs() < 1e-9);
        assert!((mixed.1 - 12.0).abs() < 1e-9);
    }

    // MARK: Search planning helpers

    #[test]
    fn should_relax_boundaries() {
        assert!(PriceEstimator::should_relax(2, 4));
        assert!(PriceEstimator::should_relax(0, 4));
        assert!(!PriceEstimator::should_relax(3, 4));
        assert!(!PriceEstimator::should_relax(2, 3));
        assert!(!PriceEstimator::should_relax(5, 1));
        assert!(PriceEstimator::should_relax(2, 10));
    }

    #[test]
    fn category_for_item_class_maps_case_insensitively() {
        assert_eq!(
            PriceEstimator::category_for_item_class(Some("Body Armours")).as_deref(),
            Some("armour.chest")
        );
        assert_eq!(
            PriceEstimator::category_for_item_class(Some("helmets")).as_deref(),
            Some("armour.helmet")
        );
        assert_eq!(
            PriceEstimator::category_for_item_class(Some("Quarterstaves")).as_deref(),
            Some("weapon.warstaff")
        );
        assert_eq!(
            PriceEstimator::category_for_item_class(Some("Waystones")).as_deref(),
            Some("map.waystone")
        );
        assert_eq!(
            PriceEstimator::category_for_item_class(Some("Maps")).as_deref(),
            Some("map.waystone")
        );
        assert_eq!(
            PriceEstimator::category_for_item_class(Some("Tablets")).as_deref(),
            Some("map.tablet")
        );
        assert_eq!(
            PriceEstimator::category_for_item_class(Some("foci")).as_deref(),
            Some("armour.focus")
        );
        assert_eq!(PriceEstimator::category_for_item_class(Some("Unknown")), None);
        assert_eq!(PriceEstimator::category_for_item_class(None), None);
    }

    #[test]
    fn exact_query_unique_gem_and_currency_shapes() {
        // Unique: name + type + rarity unique.
        let unique = ParsedItem::new(Rarity::Unique, "Goldrim", "Leather Cap");
        let query = PriceEstimator::exact_query(&unique);
        assert_eq!(query.query.status.as_ref().unwrap().option, "any");
        assert_eq!(query.query.name.as_deref(), Some("Goldrim"));
        assert_eq!(query.query.r#type.as_deref(), Some("Leather Cap"));
        assert!(query.query.stats.is_none());
        let rarity = query
            .query
            .filters
            .as_ref()
            .unwrap()
            .type_filters
            .as_ref()
            .unwrap()
            .filters
            .rarity
            .as_ref()
            .unwrap()
            .option
            .as_deref();
        assert_eq!(rarity, Some("unique"));
        assert_eq!(query.sort.price, "asc");

        // Gem: type-only, no name; gem level + corrupted filters.
        let mut gem = ParsedItem::new(Rarity::Gem, "Spark", "Spark");
        gem.gem_level = Some(9);
        gem.corrupted = true;
        let query = PriceEstimator::exact_query(&gem);
        assert_eq!(query.query.name, None);
        assert_eq!(query.query.r#type.as_deref(), Some("Spark"));
        let misc = query.query.filters.as_ref().unwrap().misc_filters.as_ref().unwrap();
        assert_eq!(misc.filters.gem_level.as_ref().unwrap().min, Some(9.0));
        assert_eq!(misc.filters.gem_level.as_ref().unwrap().max, Some(9.0));
        assert_eq!(
            misc.filters.corrupted.as_ref().unwrap().option.as_deref(),
            Some("true")
        );

        // Currency: type-only, no filters; display name is not sent in `name`.
        let currency = ParsedItem::new(Rarity::Currency, "Chaos Orb", "Chaos Orb");
        let query = PriceEstimator::exact_query(&currency);
        assert_eq!(query.query.name, None);
        assert_eq!(query.query.r#type.as_deref(), Some("Chaos Orb"));
        assert!(query.query.filters.is_none());

        // Gem without level/corruption still carries an empty misc_filters block.
        let plain_gem = ParsedItem::new(Rarity::Gem, "Spark", "Spark");
        let query = PriceEstimator::exact_query(&plain_gem);
        let misc = query.query.filters.as_ref().unwrap().misc_filters.as_ref().unwrap();
        assert!(misc.filters.gem_level.is_none());
        assert!(misc.filters.corrupted.is_none());
    }

    #[test]
    fn waystone_plan_omits_type_and_sets_map_tier() {
        let (estimator, _matcher) = test_estimator("waystone");
        let mut item = life_item(Rarity::Waystone, "Abandoned Bearings", "Waystone (Tier 15)", Some("Waystones"));
        item.item_level = Some(80);
        item.waystone_tier = Some(15);
        let plan = estimator
            .build_mod_search_plan(&item, "Standard", None, &BaseStatFilters::default())
            .unwrap();
        assert_eq!(plan.category.as_deref(), Some("map.waystone"));
        assert_eq!(plan.search_type, None);
        let type_filters = plan.type_filters.type_filters.as_ref().unwrap().filters.clone();
        assert!(type_filters.rarity.is_none());
        assert_eq!(
            type_filters.category.as_ref().unwrap().option.as_deref(),
            Some("map.waystone")
        );
        assert_eq!(type_filters.ilvl.as_ref().unwrap().min, Some(75.0));
        assert_eq!(type_filters.ilvl.as_ref().unwrap().max, Some(85.0));
        let map_filters = plan.type_filters.map_filters.as_ref().unwrap();
        assert_eq!(map_filters.filters.map_tier.as_ref().unwrap().min, Some(15.0));
        assert_eq!(map_filters.filters.map_tier.as_ref().unwrap().max, Some(15.0));

        // Life mod folds into the pseudo total -> only the pseudo condition is enabled.
        assert_eq!(plan.active_count, 1);
        assert_eq!(plan.stat_group.r#type, "and");
        assert_eq!(plan.stat_group.filters.len(), 1);
        assert_eq!(plan.stat_group.filters[0].id, "pseudo.pseudo_total_life");
        assert_eq!(plan.stat_group.filters[0].value.as_ref().unwrap().min, Some(40.0));
        assert_eq!(plan.stat_group.filters[0].value.as_ref().unwrap().max, Some(54.0));
        assert!(!plan.stat_group.filters[0].disabled);
        assert_eq!(plan.conversion.pseudo_ids, vec!["pseudo.pseudo_total_life"]);

        let and_query = plan.and_query();
        assert!(and_query.query.r#type.is_none());
        assert_eq!(and_query.query.stats.as_ref().unwrap().len(), 1);
        let relaxed_query = plan.relaxed_query();
        let relaxed_group = &relaxed_query.query.stats.as_ref().unwrap()[0];
        assert_eq!(relaxed_group.r#type, "count");
        assert_eq!(relaxed_group.value.as_ref().unwrap().min, 1); // max(1, 1 - 2)
        assert_eq!(relaxed_group.filters.len(), 1);
    }

    #[test]
    fn magic_plan_omits_type_when_category_known_and_sets_rarity() {
        let (estimator, _matcher) = test_estimator("magic");
        let mut item = life_item(Rarity::Magic, "Shattering Robe of Flames", "Expert Hexer's Robe", Some("Body Armours"));
        item.item_level = Some(70);
        let plan = estimator
            .build_mod_search_plan(&item, "Standard", None, &BaseStatFilters::default())
            .unwrap();
        assert_eq!(plan.category.as_deref(), Some("armour.chest"));
        assert_eq!(plan.search_type, None); // category + rarity are enough
        let type_filters = plan.type_filters.type_filters.as_ref().unwrap().filters.clone();
        assert_eq!(
            type_filters.rarity.as_ref().unwrap().option.as_deref(),
            Some("magic")
        );
        assert_eq!(
            type_filters.category.as_ref().unwrap().option.as_deref(),
            Some("armour.chest")
        );
        assert!(plan.type_filters.map_filters.is_none());

        // Without a known item class, magic falls back to the base type.
        let mut unclassified = life_item(Rarity::Magic, "Shattering Robe of Flames", "Expert Hexer's Robe", None);
        unclassified.item_level = Some(70);
        let plan = estimator
            .build_mod_search_plan(&unclassified, "Standard", None, &BaseStatFilters::default())
            .unwrap();
        assert_eq!(plan.search_type.as_deref(), Some("Expert Hexer's Robe"));
        assert!(plan.category.is_none());
        let type_filters = plan.type_filters.type_filters.as_ref().unwrap().filters.clone();
        assert!(type_filters.category.is_none());
        assert_eq!(
            type_filters.rarity.as_ref().unwrap().option.as_deref(),
            Some("magic")
        );
    }

    #[test]
    fn rare_plan_uses_base_type_rare_rarity_and_equipment_filters() {
        let (estimator, _matcher) = test_estimator("rare");
        let mut item = life_item(Rarity::Rare, "Viper Ward", "Expert Hexer's Robe", Some("Body Armours"));
        item.item_level = Some(78);
        let mut base_stats = BaseStatFilters::default();
        base_stats.es = Some(RangeFilter {
            min: Some(500.0),
            max: None,
        });
        base_stats.crit = Some(RangeFilter {
            min: Some(5.0),
            max: None,
        });
        base_stats.aps = Some(RangeFilter {
            min: Some(1.2),
            max: Some(1.4),
        });
        base_stats.ward = Some(RangeFilter {
            min: Some(50.0),
            max: None,
        });
        base_stats.block = Some(RangeFilter {
            min: Some(20.0),
            max: None,
        });
        base_stats.spirit = Some(RangeFilter {
            min: Some(100.0),
            max: None,
        });
        let plan = estimator
            .build_mod_search_plan(&item, "Standard", None, &base_stats)
            .unwrap();
        assert_eq!(plan.search_type.as_deref(), Some("Expert Hexer's Robe"));
        let type_filters = plan.type_filters.type_filters.as_ref().unwrap().filters.clone();
        assert_eq!(
            type_filters.rarity.as_ref().unwrap().option.as_deref(),
            Some("rare")
        );
        assert_eq!(type_filters.ilvl.as_ref().unwrap().min, Some(73.0));
        assert_eq!(type_filters.ilvl.as_ref().unwrap().max, Some(83.0));
        let equipment = plan
            .type_filters
            .equipment_filters
            .as_ref()
            .unwrap()
            .filters
            .clone();
        assert_eq!(equipment.es.as_ref().unwrap().min, Some(500.0));
        assert_eq!(equipment.crit.as_ref().unwrap().min, Some(5.0));
        assert_eq!(equipment.aps.as_ref().unwrap().max, Some(1.4));
        assert_eq!(equipment.ward.as_ref().unwrap().min, Some(50.0));
        assert_eq!(equipment.block.as_ref().unwrap().min, Some(20.0));
        assert_eq!(equipment.spirit.as_ref().unwrap().min, Some(100.0));
        assert!(equipment.dps.is_none());
        assert!(plan.type_filters.map_filters.is_none());
    }

    #[test]
    fn explicit_mod_gets_padded_range_and_low_confidence_is_disabled() {
        let trade = Arc::new(TradeClient::new(test_cache("explicit-trade")));
        let scout = Arc::new(Poe2ScoutClient::new(test_cache("explicit-scout")));
        let matcher = Arc::new(ModMatcher::new());
        matcher.load_stats(&[
            StatEntry::new("explicit.stat_3299347043", "+# to maximum Life", Some("explicit")),
            StatEntry::new(
                "explicit.stat_2",
                "adds # to # physical damage to attacks",
                Some("explicit"),
            ),
            StatEntry::new("pseudo.pseudo_total_life", "total Life", None),
        ]);
        let estimator = PriceEstimator::new(trade, scout, matcher);
        let mut item = life_item(Rarity::Rare, "Ring", "Gold Ring", Some("Rings"));
        item.item_class = Some("Rings".to_string());
        item.explicit_mods.push(Mod {
            text: "Adds 5 to 10 Fire Damage".to_string(),
            tier: None,
            values: vec![5.0, 10.0],
        });
        let plan = estimator
            .build_mod_search_plan(&item, "Standard", None, &BaseStatFilters::default())
            .unwrap();
        // Life folds into a pseudo total (enabled); the fire damage mod matches by word overlap
        // with confidence ~0.48 (< 0.5), so it is sent disabled and excluded from the AND group.
        assert_eq!(plan.all_stat_filters.len(), 2);
        assert_eq!(plan.active_count, 1);
        assert_eq!(plan.stat_group.filters.len(), 1);
        assert_eq!(plan.stat_group.filters[0].id, "pseudo.pseudo_total_life");

        let condition = &plan.all_stat_filters[1];
        assert_eq!(condition.id, "explicit.stat_2");
        assert!(condition.disabled);
        let range = condition.value.as_ref().unwrap();
        assert_eq!(range.min, Some(4.0)); // 5 * 0.8
        assert_eq!(range.max, Some(12.0)); // 10 * 1.2

        // Relaxed count mode keeps every condition (including disabled ones), like Swift.
        let relaxed = plan.relaxed_query();
        let group = &relaxed.query.stats.as_ref().unwrap()[0];
        assert_eq!(group.filters.len(), 2);
        assert!(group.filters[1].disabled);
    }

    #[test]
    fn selected_mod_indices_limit_matching_and_cache_key() {
        let (estimator, _matcher) = test_estimator("selected");
        let mut item = life_item(Rarity::Rare, "Ring", "Gold Ring", Some("Rings"));
        item.explicit_mods.push(Mod {
            text: "+30% to Cold Resistance".to_string(),
            tier: None,
            values: vec![30.0],
        });
        let all_plan = estimator
            .build_mod_search_plan(&item, "Standard", None, &BaseStatFilters::default())
            .unwrap();
        assert_eq!(all_plan.stat_group.filters.len(), 2);
        let selected: HashSet<usize> = [1].into_iter().collect();
        let selected_plan = estimator
            .build_mod_search_plan(&item, "Standard", Some(&selected), &BaseStatFilters::default())
            .unwrap();
        // Only the cold resistance mod (index 1) matched; life wasn't selected.
        assert_eq!(selected_plan.stat_group.filters.len(), 1);
        assert_eq!(selected_plan.stat_group.filters[0].id, "explicit.stat_3515684682");
        assert_ne!(all_plan.cache_key, selected_plan.cache_key);
        // Deterministic across repeated builds with identical inputs.
        let again = estimator
            .build_mod_search_plan(&item, "Standard", Some(&selected), &BaseStatFilters::default())
            .unwrap();
        assert_eq!(selected_plan.cache_key, again.cache_key);
    }

    // MARK: Summary cache key / pruning

    #[test]
    fn cache_key_is_deterministic_stable_for_same_inputs() {
        let mut item = ParsedItem::new(Rarity::Rare, "Viper Ward", "Expert Hexer's Robe");
        item.item_level = Some(78);
        item.quality = Some(20);
        item.explicit_mods = vec![
            Mod {
                text: "+45 to maximum Life".to_string(),
                tier: None,
                values: vec![45.0],
            },
            Mod {
                text: "+30% to Cold Resistance".to_string(),
                tier: None,
                values: vec![30.0],
            },
        ];

        let first = PriceEstimator::cache_key_for(&item, "Standard", "exact");
        let second = PriceEstimator::cache_key_for(&item, "Standard", "exact");
        assert_eq!(first, second);

        // Mod order doesn't matter (mods are sorted before hashing, like Swift).
        let mut reordered = item.clone();
        reordered.explicit_mods.reverse();
        assert_eq!(
            first,
            PriceEstimator::cache_key_for(&reordered, "Standard", "exact")
        );

        // Changing any key component changes the key.
        assert_ne!(
            first,
            PriceEstimator::cache_key_for(&item, "Hardcore", "exact")
        );
        assert_ne!(
            first,
            PriceEstimator::cache_key_for(
                &item,
                "Standard",
                "similar:all:base:-,-,-,-,-,-,-,-,-,-,-:pseudo:"
            )
        );
        let mut different_mod = item.clone();
        different_mod.explicit_mods[0].text = "+50 to maximum Life".to_string();
        assert_ne!(
            first,
            PriceEstimator::cache_key_for(&different_mod, "Standard", "exact")
        );
        let mut different_level = item.clone();
        different_level.item_level = Some(80);
        assert_ne!(
            first,
            PriceEstimator::cache_key_for(&different_level, "Standard", "exact")
        );

        // Key shape matches Swift (`price:league:mode:rarity:name:base:ilvl:gem:quality:corrupted:hash`).
        assert!(first.starts_with("price:Standard:exact:Rare:Viper Ward:Expert Hexer's Robe:78:-:20:false:"));
        let expected_hash = PriceEstimator::stable_hash("+30% to Cold Resistance|+45 to maximum Life");
        assert!(first.ends_with(&format!(":{expected_hash}")));
    }

    #[test]
    fn cache_key_includes_base_stats_and_pseudo_in_mode() {
        let (estimator, _matcher) = test_estimator("cache-key");
        let item = life_item(Rarity::Rare, "Viper Ward", "Expert Hexer's Robe", Some("Body Armours"));
        let default_plan = estimator
            .build_mod_search_plan(&item, "Standard", None, &BaseStatFilters::default())
            .unwrap();
        let mut base_stats = BaseStatFilters::default();
        base_stats.dps = Some(RangeFilter {
            min: Some(100.0),
            max: Some(200.0),
        });
        let stats_plan = estimator
            .build_mod_search_plan(&item, "Standard", None, &base_stats)
            .unwrap();
        assert_ne!(default_plan.cache_key, stats_plan.cache_key);
        assert!(default_plan
            .cache_key
            .contains(":similar:all:base:-,-,-,-,-,-,-,-,-,-,-:pseudo:pseudo.pseudo_total_life:"));
        assert!(stats_plan
            .cache_key
            .contains(":similar:all:base:100.0-200.0,-,-,-,-,-,-,-,-,-,-:pseudo:pseudo.pseudo_total_life:"));
    }

    #[test]
    fn cached_summary_sets_is_cached_and_expires() {
        let (estimator, _matcher) = test_estimator("cache");
        let summary = sample_summary("a", 5.0, "chaos");
        estimator.store_summary(&summary, "key", Duration::from_secs(60));
        let cached = estimator.cached_summary("key").unwrap();
        assert!(cached.is_cached);
        assert_eq!(cached.median_price, Some(5.0));
        assert_eq!(cached.currency, "chaos");
        assert_ne!(cached.id, summary.id);

        estimator.store_summary(&summary, "expired", Duration::ZERO);
        assert!(estimator.cached_summary("expired").is_none());
        assert!(estimator.cached_summary("missing").is_none());
    }

    #[test]
    fn summary_cache_prunes_expired_then_oldest_past_limit() {
        let (estimator, _matcher) = test_estimator("prune");
        let summary = sample_summary("a", 5.0, "chaos");
        let base = Instant::now();
        {
            let mut cache = estimator.summary_cache.lock().unwrap();
            // One expired entry + 200 live entries -> over the limit -> expired is dropped.
            cache.insert(
                "expired".to_string(),
                SummaryCacheEntry {
                    summary: summary.clone(),
                    expires_at: base,
                },
            );
            for index in 0..MAX_SUMMARY_CACHE_ENTRIES {
                cache.insert(
                    format!("live-{index}"),
                    SummaryCacheEntry {
                        summary: summary.clone(),
                        expires_at: base + Duration::from_secs(60 + index as u64),
                    },
                );
            }
            PriceEstimator::prune_summary_cache(&mut cache);
            assert_eq!(cache.len(), MAX_SUMMARY_CACHE_ENTRIES);
            assert!(!cache.contains_key("expired"));
        }
        {
            let mut cache = estimator.summary_cache.lock().unwrap();
            // All live: one more forces dropping the earliest expiry.
            cache.insert(
                "live-extra".to_string(),
                SummaryCacheEntry {
                    summary: summary.clone(),
                    expires_at: base + Duration::from_secs(1_000),
                },
            );
            PriceEstimator::prune_summary_cache(&mut cache);
            assert_eq!(cache.len(), MAX_SUMMARY_CACHE_ENTRIES);
            assert!(!cache.contains_key("live-0"));
            assert!(cache.contains_key("live-199"));
        }
    }

    // MARK: Summary helpers

    #[test]
    fn currency_label_maps_ids_and_falls_back() {
        for (currency, label) in [
            ("divine", "Divine"),
            ("Chaos", "Chaos"),
            ("exalted", "Exalted"),
            ("alch", "Alchemy"),
            ("regal", "Regal"),
            ("vaal", "Vaal"),
            ("annul", "Annulment"),
            ("mirror", "Mirror"),
            ("aug", "Augmentation"),
            ("transmute", "Transmutation"),
        ] {
            let mut summary = sample_summary("a", 1.0, currency);
            summary.currency = currency.to_string();
            assert_eq!(summary.currency_label(), label);
        }
        let summary = sample_summary("a", 1.0, "fractal");
        assert_eq!(summary.currency_label(), "fractal");
    }

    #[test]
    fn appending_dedupes_by_listing_id_and_reaggregates() {
        let summary = sample_summary("a", 10.0, "chaos");
        assert_eq!(summary.total_listings, 1);

        // Duplicate id only -> unchanged (same id).
        let duplicate = PricedResult {
            id: Uuid::new_v4(),
            listing: sample_listing("a", Some(999.0), Some("chaos")),
            chaos_value: None,
            whisper: None,
        };
        let unchanged = summary.appending(&[duplicate]);
        assert_eq!(unchanged.id, summary.id);
        assert_eq!(unchanged.results.len(), 1);

        // Fresh listing is combined ahead of existing results and median recomputed.
        let fresh = PricedResult {
            id: Uuid::new_v4(),
            listing: sample_listing("b", Some(20.0), Some("chaos")),
            chaos_value: Some(20.0),
            whisper: Some("@seller b".to_string()),
        };
        let appended = summary.appending(&[fresh]);
        assert_eq!(appended.total_listings, 2);
        assert_eq!(
            appended.results.iter().map(|r| r.listing.id.as_str()).collect::<Vec<_>>(),
            vec!["b", "a"]
        );
        assert_eq!(
            appended.listings.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(),
            vec!["b", "a"]
        );
        assert_eq!(appended.median_price, Some(15.0));
        assert_eq!(appended.min_price, Some(10.0));
        assert_eq!(appended.max_price, Some(20.0));
        assert_eq!(appended.mean_price, Some(15.0));
        assert_eq!(appended.currency, "chaos");
        assert!(!appended.is_cached);
        assert_eq!(appended.search_id.as_deref(), Some("search-1"));
        assert_eq!(appended.league, "Standard");
        assert_ne!(appended.id, summary.id);
    }

    #[test]
    fn error_descriptions_match_swift() {
        assert_eq!(PriceError::NoClipboardText.to_string(), "Clipboard empty");
        assert_eq!(PriceError::ParseFailed.to_string(), "Not a valid PoE2 item");
        assert_eq!(PriceError::NotEnoughMods.to_string(), "No mods to search");
        assert_eq!(
            PriceError::SearchFailed(TradeError::NoResults).to_string(),
            "No matching listings found"
        );
        assert_eq!(PriceError::NoResults.to_string(), "No matching listings");
        assert_eq!(PriceError::TooFewResults(2).to_string(), "Only 2 results found");
        assert_eq!(PriceError::NetworkUnavailable.to_string(), "No network connection");
    }
}
