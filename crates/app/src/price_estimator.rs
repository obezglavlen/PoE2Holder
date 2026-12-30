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
    /// Count of matched mods.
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
    pub failed_fetch_batches: usize,
    pub omitted_trade_filters: Vec<String>,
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
            failed_fetch_batches: self.failed_fetch_batches,
            omitted_trade_filters: self.omitted_trade_filters.clone(),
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
    FetchFailed(TradeError),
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
            PriceError::FetchFailed(error) => write!(f, "Could not fetch listings. {error}"),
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

struct MarketCacheEntry {
    market: SearchAndFetchResult,
    expires_at: Instant,
}

/// Orchestrates price checking: parse → match → search → fetch → price.
/// Shared app-wide; clients and the mod matcher are injected so stats are fetched once.
pub struct PriceEstimator {
    trade_client: Arc<TradeClient>,
    scout_client: Arc<Poe2ScoutClient>,
    mod_matcher: Arc<ModMatcher>,
    // Cache only market data. Source items and match details belong to the current request.
    market_cache: Mutex<HashMap<String, MarketCacheEntry>>,
}

const MAX_SEARCH_RESULTS: usize = 20;
const MIN_RESULTS_FOR_SUMMARY: i64 = 3;
const MAX_FETCH_BATCH_SIZE: usize = 10;
const MAX_MARKET_CACHE_ENTRIES: usize = 200;

/// Port of the private `ModSearchPlan` struct in `PriceEstimator.swift`.
struct ModSearchPlan {
    matched: Vec<ModMatch>,
    unmatched: Vec<Mod>,
    conversion: PseudoConversion,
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
        self.count_query((self.active_count as i64 - 1).max(1))
    }

    fn count_query(&self, min: i64) -> TradeQuery {
        let relaxed_group = StatFilterGroup {
            r#type: "count".to_string(),
            filters: self.all_stat_filters.clone(),
            value: Some(StatCountValue {
                min,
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

    fn price_query(&self, smart_search: bool) -> (TradeQuery, QueryMode) {
        let reduction = match (smart_search, self.active_count) {
            (true, 4..=5) => 1,
            (true, 6..=7) => 2,
            (true, 8..) => 3,
            _ => return (self.and_query(), QueryMode::Similar),
        };
        (self.count_query((self.active_count - reduction) as i64), QueryMode::Relaxed)
    }
}

#[derive(Clone)]
struct SearchAndFetchResult {
    is_cached: bool,
    failed_fetch_batches: usize,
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
            market_cache: Mutex::new(HashMap::new()),
        }
    }

    /// Price check a parsed item against the given league using every mod.
    pub fn estimate(&self, item: &ParsedItem, league: &str) -> Result<PriceSummary, PriceError> {
        self.estimate_with_mods(item, league, None, &BaseStatFilters::default(), true, true)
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
        filter_by_base: bool,
        smart_search: bool,
    ) -> Result<PriceSummary, PriceError> {
        match item.rarity {
            Rarity::Currency | Rarity::Gem | Rarity::Unique | Rarity::Normal => {
                self.estimate_exact(item, league, filter_by_base)
            }
            Rarity::Rare | Rarity::Waystone | Rarity::Magic => {
                self.estimate_mod_search(item, league, selected_mod_indices, base_stats, filter_by_base, smart_search)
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
        } else if item.rarity == Rarity::Normal {
            filters = Some(TradeFilters {
                type_filters: Some(TypeFilters {
                    filters: TypeFilterValues {
                        category: None,
                        rarity: Some(option_filter("normal")),
                        ilvl: item.item_level.map(|level| RangeFilter {
                            min: Some(level as f64),
                            max: Some(level as f64),
                        }),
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

    fn estimate_exact(&self, item: &ParsedItem, league: &str, filter_by_base: bool) -> Result<PriceSummary, PriceError> {
        log(&format!(
            "Exact search: {} ({}) league={league}",
            item.name,
            item.rarity.as_str()
        ));

        let mut query = Self::exact_query(item);
        Self::apply_base_filter(&mut query.query.r#type, item, filter_by_base);
        let results = self.search_and_fetch(&query, league)?;
        Ok(Self::build_summary(
            results,
            QueryMode::Exact,
            league,
            item,
            Vec::new(),
            Vec::new(),
        ))
    }

    // MARK: - Mod-based search (rares, waystones, magic)

    fn build_mod_search_plan(
        &self,
        item: &ParsedItem,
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
        let conversion = PseudoConverter::convert_for_item(&matched, Some(&available), item);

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
            all_stat_filters,
            active_count,
            stat_group,
            category,
            search_type,
            type_filters,
        })
    }

    fn apply_base_filter(search_type: &mut Option<String>, item: &ParsedItem, enabled: bool) {
        // Magic items expose their affixed display name, not a reliable base type.
        if enabled && item.rarity == Rarity::Magic {
            return;
        }
        *search_type = if enabled && item.rarity != Rarity::Waystone {
            Some(item.base_type.clone())
        } else {
            None
        };
    }

    fn estimate_mod_search(
        &self,
        item: &ParsedItem,
        league: &str,
        selected_mod_indices: Option<&HashSet<usize>>,
        base_stats: &BaseStatFilters,
        filter_by_base: bool,
        smart_search: bool,
    ) -> Result<PriceSummary, PriceError> {
        let mut plan = self.build_mod_search_plan(item, selected_mod_indices, base_stats)?;
        Self::apply_base_filter(&mut plan.search_type, item, filter_by_base);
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

        let (results, mode, omitted) = Self::search_price_plan(&plan, smart_search, |query| {
            self.search_and_fetch(query, league)
        })?;

        let mut summary = Self::build_summary(
            results,
            mode,
            league,
            item,
            plan.matched,
            plan.unmatched,
        );
        summary.omitted_trade_filters = omitted;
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
            Rarity::Currency | Rarity::Gem | Rarity::Unique | Rarity::Normal => {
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
                    self.build_mod_search_plan(item, selected_mod_indices, base_stats)?;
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

    fn search_price_plan<T>(
        plan: &ModSearchPlan,
        smart_search: bool,
        search: impl Fn(&TradeQuery) -> Result<T, PriceError>,
    ) -> Result<(T, QueryMode, Vec<String>), PriceError> {
        let (query, mode) = plan.price_query(smart_search);
        let mut result = search(&query);
        if !Self::is_complexity_error(&result) {
            return result.map(|value| (value, mode, Vec::new()));
        }

        let mut simpler = plan.and_query();
        let mut omitted = Vec::new();
        if mode == QueryMode::Relaxed {
            log("Trade query too complex; retrying with all selected mods required");
            result = search(&simpler);
        }
        while Self::is_complexity_error(&result) {
            let filters = &mut simpler.query.stats.as_mut().unwrap()[0].filters;
            if filters.len() <= 1 {
                break;
            }
            let removed = filters.pop().unwrap();
            let label = plan.matched.iter()
                .find(|matched| {
                    let range = PriceMath::padded_range(&matched.r#mod.values)
                        .map(|(min, max)| ValueRange { min: Some(min), max: Some(max) });
                    matched.result.stat_id == removed.id && range == removed.value
                })
                .map(|matched| matched.r#mod.text.clone())
                .unwrap_or(removed.id);
            omitted.push(label);
            log(&format!("Trade query too complex; retrying with {} fewer filters", omitted.len()));
            result = search(&simpler);
        }
        result.map(|value| (value, QueryMode::Similar, omitted))
    }

    fn is_complexity_error<T>(result: &Result<T, PriceError>) -> bool {
        matches!(result, Err(PriceError::SearchFailed(TradeError::HttpError(400, body)))
            if TradeError::api_error_message(body)
                .is_some_and(|message| message.to_lowercase().contains("query is too complex")))
    }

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
        // Relaxed: use "count" mode — at least N-1 mods
        log(&format!(
            "{log_prefix}: {item_name} min={} mods",
            (plan.active_count as i64 - 1).max(1)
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
        let key = Self::cache_key_for(query, league)?;
        if let Some(cached) = self.cached_market(&key) {
            return Ok(cached);
        }
        let search_result = self.search_trade(query, league)?;

        log(&format!(
            "Trade search returned {} total, id={}",
            search_result.total, search_result.id
        ));

        // Fetch first N results in API-sized batches (max 10 ids per fetch)
        let fetch_ids: Vec<String> = search_result
            .result
            .iter()
            .take(MAX_SEARCH_RESULTS)
            .cloned()
            .collect();
        let (listings, failed_fetch_batches) = Self::fetch_batches(&fetch_ids, |batch| {
            self.trade_client.fetch(batch, &search_result.id, None)
        })?;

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
        let market = SearchAndFetchResult {
            results: priced,
            total: search_result.total,
            search_id: search_result.id,
            is_cached: false,
            failed_fetch_batches,
        };
        self.store_market(&market, &key, cache::ttl::PRICE_CHECK);
        Ok(market)
    }

    fn fetch_batches(
        ids: &[String],
        fetch: impl Fn(&[String]) -> Result<Vec<FetchedListing>, TradeError>,
    ) -> Result<(Vec<FetchedListing>, usize), PriceError> {
        let mut listings = Vec::new();
        let mut failures = 0;
        let mut last_error = None;
        let batches = ids.chunks(MAX_FETCH_BATCH_SIZE);
        let batch_count = batches.len();
        for batch in batches {
            match fetch(batch) {
                Ok(fetched) => listings.extend(fetched),
                Err(error) => {
                    log(&format!("Trade fetch error: {error}"));
                    failures += 1;
                    last_error = Some(error);
                }
            }
        }
        if failures == batch_count {
            if let Some(error) = last_error {
                return Err(PriceError::FetchFailed(error));
            }
        }
        Ok((listings, failures))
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
            search_id: Some(results.search_id),
            currency: aggregate.currency.unwrap_or_else(|| "chaos".to_string()),
            league: league.to_string(),
            source_item: Some(item.clone()),
            matched,
            unmatched,
            listings,
            is_cached: results.is_cached,
            failed_fetch_batches: results.failed_fetch_batches,
            omitted_trade_filters: Vec::new(),
        }
    }

    fn cached_market(&self, key: &str) -> Option<SearchAndFetchResult> {
        let mut market_cache = self
            .market_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = market_cache.get(key)?;
        if entry.expires_at <= Instant::now() {
            market_cache.remove(key);
            return None;
        }
        let mut market = entry.market.clone();
        market.is_cached = true;
        Some(market)
    }

    fn store_market(&self, market: &SearchAndFetchResult, key: &str, ttl: Duration) {
        if market.failed_fetch_batches > 0 {
            return;
        }
        let mut market_cache = self
            .market_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        market_cache.insert(
            key.to_string(),
            MarketCacheEntry {
                market: market.clone(),
                expires_at: Instant::now() + ttl,
            },
        );
        Self::prune_market_cache(&mut market_cache);
    }

    fn prune_market_cache(market_cache: &mut HashMap<String, MarketCacheEntry>) {
        if market_cache.len() <= MAX_MARKET_CACHE_ENTRIES {
            return;
        }
        let now = Instant::now();
        // Drop expired first, then oldest by expiry.
        market_cache.retain(|_, entry| entry.expires_at > now);
        if market_cache.len() > MAX_MARKET_CACHE_ENTRIES {
            let mut sorted: Vec<(String, Instant)> = market_cache
                .iter()
                .map(|(key, entry)| (key.clone(), entry.expires_at))
                .collect();
            sorted.sort_by_key(|(_, expires_at)| *expires_at);
            let excess = market_cache.len() - MAX_MARKET_CACHE_ENTRIES;
            for (key, _) in sorted.into_iter().take(excess) {
                market_cache.remove(&key);
            }
        }
    }

    fn cache_key_for(query: &TradeQuery, league: &str) -> Result<String, PriceError> {
        serde_json::to_string(&(league, query))
            .map_err(|error| PriceError::SearchFailed(TradeError::ParseError(error.to_string())))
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
            failed_fetch_batches: 0,
            omitted_trade_filters: Vec::new(),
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
        assert_eq!(query.sort, TradeQuery::default_sort());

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
    fn normal_base_query_filters_type_rarity_and_item_level_without_mods() {
        let mut item = ParsedItem::new(Rarity::Normal, "Expert Hexer's Robe", "Expert Hexer's Robe");
        item.item_level = Some(78);
        let query = PriceEstimator::exact_query(&item);
        assert_eq!(query.query.r#type.as_deref(), Some("Expert Hexer's Robe"));
        assert!(query.query.name.is_none());
        assert!(query.query.stats.is_none());
        let filters = &query.query.filters.unwrap().type_filters.unwrap().filters;
        assert_eq!(filters.rarity.as_ref().unwrap().option.as_deref(), Some("normal"));
        assert_eq!(filters.ilvl.as_ref().unwrap().min, Some(78.0));
        assert_eq!(filters.ilvl.as_ref().unwrap().max, Some(78.0));
        item.item_level = None;
        assert!(PriceEstimator::exact_query(&item).query.filters.unwrap().type_filters.unwrap().filters.ilvl.is_none());
    }

    #[test]
    fn price_check_base_filter_controls_trade_type() {
        let item = ParsedItem::new(Rarity::Rare, "Doom Loop", "Gold Ring");
        let mut search_type = None;
        PriceEstimator::apply_base_filter(&mut search_type, &item, true);
        assert_eq!(search_type.as_deref(), Some("Gold Ring"));
        PriceEstimator::apply_base_filter(&mut search_type, &item, false);
        assert_eq!(search_type, None);

        let waystone = ParsedItem::new(Rarity::Waystone, "Waystone", "Waystone (Tier 15)");
        PriceEstimator::apply_base_filter(&mut search_type, &waystone, true);
        assert_eq!(search_type, None);
        let magic = ParsedItem::new(Rarity::Magic, "Shining Ring", "Shining Ring");
        PriceEstimator::apply_base_filter(&mut search_type, &magic, true);
        assert_eq!(search_type, None);
    }

    #[test]
    fn waystone_plan_omits_type_and_sets_map_tier() {
        let (estimator, _matcher) = test_estimator("waystone");
        let mut item = life_item(Rarity::Waystone, "Abandoned Bearings", "Waystone (Tier 15)", Some("Waystones"));
        item.item_level = Some(80);
        item.waystone_tier = Some(15);
        let plan = estimator
            .build_mod_search_plan(&item, None, &BaseStatFilters::default())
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
        assert_eq!(relaxed_group.value.as_ref().unwrap().min, 1);
        assert_eq!(relaxed_group.filters.len(), 1);
    }

    #[test]
    fn relaxed_query_requires_all_but_one_enabled_mod() {
        let (estimator, _matcher) = test_estimator("relaxed-count");
        let item = life_item(Rarity::Rare, "Ring", "Gold Ring", Some("Rings"));
        let mut plan = estimator
            .build_mod_search_plan(&item, None, &BaseStatFilters::default())
            .unwrap();

        for active_count in [4, 5, 10] {
            plan.active_count = active_count;
            let query = plan.relaxed_query();
            let group = &query.query.stats.as_ref().unwrap()[0];
            assert_eq!(group.value.as_ref().unwrap().min, active_count as i64 - 1);
        }
    }

    #[test]
    fn smart_search_selects_group_and_minimum_for_enabled_mod_count() {
        let (estimator, _matcher) = test_estimator("smart-search-toggle");
        let item = life_item(Rarity::Rare, "Ring", "Gold Ring", Some("Rings"));
        let mut plan = estimator
            .build_mod_search_plan(&item, None, &BaseStatFilters::default())
            .unwrap();
        for (active_count, expected_type, expected_min) in [
            (0, "and", None),
            (1, "and", None),
            (3, "and", None),
            (4, "count", Some(3)),
            (5, "count", Some(4)),
            (6, "count", Some(4)),
            (7, "count", Some(5)),
            (8, "count", Some(5)),
            (9, "count", Some(6)),
        ] {
            plan.active_count = active_count;
            let (query, mode) = plan.price_query(true);
            let group = &query.query.stats.as_ref().unwrap()[0];
            assert_eq!(group.r#type, expected_type);
            assert_eq!(group.value.as_ref().map(|value| value.min), expected_min);
            assert_eq!(mode, if expected_min.is_some() { QueryMode::Relaxed } else { QueryMode::Similar });

            let (query, mode) = plan.price_query(false);
            let group = &query.query.stats.as_ref().unwrap()[0];
            assert_eq!(group.r#type, "and");
            assert!(group.value.is_none());
            assert_eq!(mode, QueryMode::Similar);
        }
    }

    #[test]
    fn complex_smart_search_retries_with_all_selected_mods() {
        use std::cell::RefCell;

        let (estimator, _) = test_estimator("complex-smart-search");
        let item = life_item(Rarity::Rare, "Ring", "Gold Ring", Some("Rings"));
        let mut plan = estimator
            .build_mod_search_plan(&item, None, &BaseStatFilters::default())
            .unwrap();
        plan.active_count = 8;
        let calls = RefCell::new(Vec::new());
        let (result, mode, omitted) = PriceEstimator::search_price_plan(&plan, true, |query| {
            let group = &query.query.stats.as_ref().unwrap()[0];
            calls.borrow_mut().push(group.r#type.clone());
            if group.r#type == "count" {
                Err(PriceError::SearchFailed(TradeError::HttpError(
                    400,
                    r#"{"error":{"message":"Query is too complex. Please reduce the amount of filters used."}}"#.into(),
                )))
            } else {
                assert_eq!(group.filters.len(), plan.stat_group.filters.len());
                Ok(42)
            }
        }).unwrap();
        assert_eq!(result, 42);
        assert_eq!(mode, QueryMode::Similar);
        assert!(omitted.is_empty());
        assert_eq!(*calls.borrow(), ["count", "and"]);
    }

    #[test]
    fn smart_search_does_not_retry_other_errors() {
        let (estimator, _) = test_estimator("smart-search-error");
        let item = life_item(Rarity::Rare, "Ring", "Gold Ring", Some("Rings"));
        let mut plan = estimator
            .build_mod_search_plan(&item, None, &BaseStatFilters::default())
            .unwrap();
        plan.active_count = 8;
        let calls = std::cell::Cell::new(0);
        let error = PriceError::SearchFailed(TradeError::RateLimited(5.0));
        let result: Result<((), QueryMode, Vec<String>), PriceError> =
            PriceEstimator::search_price_plan(&plan, true, |_| {
                calls.set(calls.get() + 1);
                Err(error.clone())
            });
        assert_eq!(result.unwrap_err(), error);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn complexity_fallback_reports_each_removed_filter() {
        let (estimator, _) = test_estimator("complex-search-reduces-filters");
        let item = life_item(Rarity::Rare, "Ring", "Gold Ring", Some("Rings"));
        let mut plan = estimator
            .build_mod_search_plan(&item, None, &BaseStatFilters::default())
            .unwrap();
        let template = plan.stat_group.filters[0].clone();
        plan.stat_group.filters = (0..8).map(|index| {
            let mut filter = template.clone();
            filter.id = format!("explicit.test_{index}");
            filter
        }).collect();
        plan.all_stat_filters = plan.stat_group.filters.clone();
        plan.active_count = 8;
        let calls = std::cell::RefCell::new(Vec::new());
        let (result, mode, omitted) = PriceEstimator::search_price_plan(&plan, true, |query| {
            let group = &query.query.stats.as_ref().unwrap()[0];
            calls.borrow_mut().push((group.r#type.clone(), group.filters.len()));
            if group.r#type == "count" || group.filters.len() > 6 {
                Err(PriceError::SearchFailed(TradeError::HttpError(400,
                    r#"{"error":{"message":"Query is too complex."}}"#.into())))
            } else {
                Ok(42)
            }
        }).unwrap();
        assert_eq!((result, mode), (42, QueryMode::Similar));
        assert_eq!(omitted, ["explicit.test_7", "explicit.test_6"]);
        assert_eq!(*calls.borrow(), [("count".into(), 8), ("and".into(), 8), ("and".into(), 7), ("and".into(), 6)]);
    }

    #[test]
    fn magic_plan_omits_type_when_category_known_and_sets_rarity() {
        let (estimator, _matcher) = test_estimator("magic");
        let mut item = life_item(Rarity::Magic, "Shattering Robe of Flames", "Expert Hexer's Robe", Some("Body Armours"));
        item.item_level = Some(70);
        let plan = estimator
            .build_mod_search_plan(&item, None, &BaseStatFilters::default())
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
            .build_mod_search_plan(&unclassified, None, &BaseStatFilters::default())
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
            .build_mod_search_plan(&item, None, &base_stats)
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
            .build_mod_search_plan(&item, None, &BaseStatFilters::default())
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
    fn mod_search_pseudo_totals_include_unselected_implicit() {
        let trade = Arc::new(TradeClient::new(test_cache("implicit-trade")));
        let scout = Arc::new(Poe2ScoutClient::new(test_cache("implicit-scout")));
        let matcher = Arc::new(ModMatcher::new());
        matcher.load_stats(&[
            StatEntry::new(
                "explicit.all_res",
                "+#% to all Elemental Resistances",
                Some("explicit"),
            ),
            StatEntry::new(
                "pseudo.pseudo_total_lightning_resistance",
                "+#% total to Lightning Resistance",
                None,
            ),
            StatEntry::new(
                "pseudo.pseudo_total_elemental_resistance",
                "+#% total Elemental Resistance",
                None,
            ),
        ]);
        let estimator = PriceEstimator::new(trade, scout, matcher);
        let mut item = ParsedItem::new(Rarity::Rare, "Test", "Topaz Ring");
        item.item_class = Some("Rings".to_string());
        item.implicit_mods.push(Mod {
            text: "+24% to Lightning Resistance".into(),
            tier: None,
            values: vec![24.0],
        });
        item.explicit_mods.push(Mod {
            text: "+14% to all Elemental Resistances".into(),
            tier: None,
            values: vec![14.0],
        });
        let plan = estimator
            .build_mod_search_plan(
                &item,
                Some(&HashSet::from([1])),
                &BaseStatFilters::default(),
            )
            .unwrap();
        let filters = &plan.stat_group.filters;
        let lightning = filters
            .iter()
            .find(|f| f.id == "pseudo.pseudo_total_lightning_resistance")
            .unwrap()
            .value
            .as_ref()
            .unwrap();
        assert_eq!((lightning.min, lightning.max), (Some(34.0), Some(46.0)));
        let total = filters
            .iter()
            .find(|f| f.id == "pseudo.pseudo_total_elemental_resistance")
            .unwrap()
            .value
            .as_ref()
            .unwrap();
        assert_eq!((total.min, total.max), (Some(59.0), Some(80.0)));
    }

    #[test]
    fn mod_search_pseudo_totals_include_unselected_explicit() {
        let trade = Arc::new(TradeClient::new(test_cache("unselected-trade")));
        let scout = Arc::new(Poe2ScoutClient::new(test_cache("unselected-scout")));
        let matcher = Arc::new(ModMatcher::new());
        matcher.load_stats(&[
            StatEntry::new(
                "explicit.all_res",
                "+#% to all Elemental Resistances",
                Some("explicit"),
            ),
            StatEntry::new(
                "pseudo.pseudo_total_elemental_resistance",
                "+#% total Elemental Resistance",
                None,
            ),
        ]);
        let estimator = PriceEstimator::new(trade, scout, matcher);
        let mut item = ParsedItem::new(Rarity::Rare, "Test", "Topaz Ring");
        item.explicit_mods = vec![
            Mod {
                text: "+14% to all Elemental Resistances".into(),
                tier: None,
                values: vec![14.0],
            },
            Mod {
                text: "+30% to Cold Resistance".into(),
                tier: None,
                values: vec![30.0],
            },
        ];
        let plan = estimator
            .build_mod_search_plan(
                &item,
                Some(&HashSet::from([0])),
                &BaseStatFilters::default(),
            )
            .unwrap();
        let range = plan.stat_group.filters[0].value.as_ref().unwrap();
        assert_eq!((range.min, range.max), (Some(64.0), Some(87.0)));
    }

    #[test]
    fn mod_search_converts_movement_speed_to_pseudo() {
        let trade = Arc::new(TradeClient::new(test_cache("speed-trade")));
        let scout = Arc::new(Poe2ScoutClient::new(test_cache("speed-scout")));
        let matcher = Arc::new(ModMatcher::new());
        matcher.load_stats(&[
            StatEntry::new(
                "explicit.stat_2250533757",
                "#% increased Movement Speed",
                Some("explicit"),
            ),
            StatEntry::new(
                "pseudo.pseudo_increased_movement_speed",
                "#% increased Movement Speed",
                None,
            ),
        ]);
        let estimator = PriceEstimator::new(trade, scout, matcher);
        let mut item = ParsedItem::new(Rarity::Rare, "Test", "Lattice Sandals");
        item.explicit_mods.push(Mod {
            text: "10% increased Movement Speed".into(),
            tier: None,
            values: vec![10.0],
        });
        let plan = estimator
            .build_mod_search_plan(&item, None, &BaseStatFilters::default())
            .unwrap();
        let filter = &plan.stat_group.filters[0];
        assert_eq!(filter.id, "pseudo.pseudo_increased_movement_speed");
        assert_eq!(
            (
                filter.value.as_ref().unwrap().min,
                filter.value.as_ref().unwrap().max
            ),
            (Some(9.0), Some(12.0))
        );
    }

    #[test]
    fn ambiguous_unselected_modifier_keeps_selected_explicit_filter() {
        let trade = Arc::new(TradeClient::new(test_cache("ambiguous-trade")));
        let scout = Arc::new(Poe2ScoutClient::new(test_cache("ambiguous-scout")));
        let matcher = Arc::new(ModMatcher::new());
        matcher.load_stats(&[
            StatEntry::new("explicit.cold", "+#% to Cold Resistance", Some("explicit")),
            StatEntry::new(
                "pseudo.pseudo_total_cold_resistance",
                "+#% total to Cold Resistance",
                None,
            ),
        ]);
        let estimator = PriceEstimator::new(trade, scout, matcher);
        let mut item = ParsedItem::new(Rarity::Rare, "Test", "Ring");
        item.explicit_mods = vec![
            Mod {
                text: "+40% to Cold Resistance".into(),
                tier: None,
                values: vec![40.0],
            },
            Mod {
                text: "+10% to Cold Resistance per Socket".into(),
                tier: None,
                values: vec![10.0],
            },
        ];
        let plan = estimator
            .build_mod_search_plan(
                &item,
                Some(&HashSet::from([0])),
                &BaseStatFilters::default(),
            )
            .unwrap();
        assert_eq!(plan.stat_group.filters.len(), 1);
        assert_eq!(plan.stat_group.filters[0].id, "explicit.cold");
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
            .build_mod_search_plan(&item, None, &BaseStatFilters::default())
            .unwrap();
        assert_eq!(all_plan.stat_group.filters.len(), 2);
        let selected: HashSet<usize> = [1].into_iter().collect();
        let selected_plan = estimator
            .build_mod_search_plan(&item, Some(&selected), &BaseStatFilters::default())
            .unwrap();
        // Only the cold resistance mod (index 1) matched; life wasn't selected.
        assert_eq!(selected_plan.stat_group.filters.len(), 1);
        assert_eq!(selected_plan.stat_group.filters[0].id, "explicit.stat_3515684682");
        let key = |plan: &ModSearchPlan| {
            PriceEstimator::cache_key_for(&plan.and_query(), "Standard").unwrap()
        };
        assert_ne!(key(&all_plan), key(&selected_plan));
        item.explicit_mods.reverse();
        let reordered = estimator
            .build_mod_search_plan(&item, Some(&selected), &BaseStatFilters::default())
            .unwrap();
        assert_ne!(key(&selected_plan), key(&reordered));
        item.explicit_mods.reverse();
        // Deterministic across repeated builds with identical inputs.
        let again = estimator
            .build_mod_search_plan(&item, Some(&selected), &BaseStatFilters::default())
            .unwrap();
        assert_eq!(key(&selected_plan), key(&again));
    }

    // MARK: Market cache key / pruning

    #[test]
    fn cache_key_tracks_wire_query_and_league() {
        let mut item = ParsedItem::new(Rarity::Unique, "Unique", "Ring");
        let key = |item: &ParsedItem| {
            PriceEstimator::cache_key_for(&PriceEstimator::exact_query(item), "Standard").unwrap()
        };
        let first = key(&item);
        item.quality = Some(20);
        assert_eq!(first, key(&item));
        assert_ne!(
            first,
            PriceEstimator::cache_key_for(&PriceEstimator::exact_query(&item), "Hardcore").unwrap()
        );
        item.name = "Different".to_string();
        assert_ne!(first, key(&item));
    }

    #[test]
    fn cache_key_includes_base_stats_and_pseudo_filters() {
        let (estimator, _matcher) = test_estimator("cache-key");
        let item = life_item(Rarity::Rare, "Viper Ward", "Expert Hexer's Robe", Some("Body Armours"));
        let default_plan = estimator
            .build_mod_search_plan(&item, None, &BaseStatFilters::default())
            .unwrap();
        let mut base_stats = BaseStatFilters::default();
        base_stats.dps = Some(RangeFilter {
            min: Some(100.0),
            max: Some(200.0),
        });
        let stats_plan = estimator
            .build_mod_search_plan(&item, None, &base_stats)
            .unwrap();
        let key = |plan: &ModSearchPlan| {
            PriceEstimator::cache_key_for(&plan.and_query(), "Standard").unwrap()
        };
        assert_ne!(key(&default_plan), key(&stats_plan));
        assert!(key(&default_plan).contains("pseudo.pseudo_total_life"));
        assert!(key(&stats_plan).contains("dps"));
    }

    fn sample_market() -> SearchAndFetchResult {
        SearchAndFetchResult {
            results: sample_summary("a", 5.0, "chaos").results,
            total: 1,
            search_id: "id".to_string(),
            is_cached: false,
            failed_fetch_batches: 0,
        }
    }

    #[test]
    fn cached_market_uses_current_item_and_matches_and_expires() {
        let (estimator, _matcher) = test_estimator("cache");
        let market = sample_market();
        estimator.store_market(&market, "key", Duration::from_secs(60));
        let cached = estimator.cached_market("key").unwrap();
        let item = life_item(Rarity::Rare, "Ring", "Gold Ring", Some("Rings"));
        let plan = estimator
            .build_mod_search_plan(&item, None, &BaseStatFilters::default())
            .unwrap();
        let summary = PriceEstimator::build_summary(
            cached,
            QueryMode::Similar,
            "Standard",
            &item,
            plan.matched,
            plan.unmatched,
        );
        assert!(summary.is_cached);
        assert_eq!(summary.source_item.unwrap().name, item.name);
        assert_eq!(summary.matched_mods, 1);
        assert_eq!(summary.median_price, Some(5.0));
        assert_eq!(summary.currency, "chaos");

        estimator.store_market(&market, "expired", Duration::ZERO);
        assert!(estimator.cached_market("expired").is_none());
        assert!(estimator.cached_market("missing").is_none());
    }

    #[test]
    fn failed_batches_are_errors_or_uncached_partial_results() {
        let ids = vec!["a".to_string(); MAX_FETCH_BATCH_SIZE + 1];
        let failed = PriceEstimator::fetch_batches(&ids, |_| Err(TradeError::NoResults));
        assert!(matches!(
            failed,
            Err(PriceError::FetchFailed(TradeError::NoResults))
        ));
        assert!(PriceEstimator::fetch_batches(&[], |_| unreachable!()).is_ok());
        let (listings, failures) = PriceEstimator::fetch_batches(&ids, |batch| {
            if batch.len() == 1 {
                Err(TradeError::NoResults)
            } else {
                Ok(sample_summary("a", 5.0, "chaos").listings)
            }
        })
        .unwrap();
        assert_eq!(listings.len(), 1);
        assert_eq!(failures, 1);
        let (estimator, _) = test_estimator("partial");
        let mut market = sample_market();
        market.failed_fetch_batches = failures;
        estimator.store_market(&market, "key", Duration::from_secs(60));
        assert!(estimator.cached_market("key").is_none());
    }

    #[test]
    fn market_cache_prunes_expired_then_oldest_past_limit() {
        let (estimator, _matcher) = test_estimator("prune");
        let market = sample_market();
        let base = Instant::now();
        {
            let mut cache = estimator.market_cache.lock().unwrap();
            // One expired entry + 200 live entries -> over the limit -> expired is dropped.
            cache.insert(
                "expired".to_string(),
                MarketCacheEntry {
                    market: market.clone(),
                    expires_at: base,
                },
            );
            for index in 0..MAX_MARKET_CACHE_ENTRIES {
                cache.insert(
                    format!("live-{index}"),
                    MarketCacheEntry {
                        market: market.clone(),
                        expires_at: base + Duration::from_secs(60 + index as u64),
                    },
                );
            }
            PriceEstimator::prune_market_cache(&mut cache);
            assert_eq!(cache.len(), MAX_MARKET_CACHE_ENTRIES);
            assert!(!cache.contains_key("expired"));
        }
        {
            let mut cache = estimator.market_cache.lock().unwrap();
            // All live: one more forces dropping the earliest expiry.
            cache.insert(
                "live-extra".to_string(),
                MarketCacheEntry {
                    market: market.clone(),
                    expires_at: base + Duration::from_secs(1_000),
                },
            );
            PriceEstimator::prune_market_cache(&mut cache);
            assert_eq!(cache.len(), MAX_MARKET_CACHE_ENTRIES);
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
