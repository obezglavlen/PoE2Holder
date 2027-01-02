//! Price estimation: parse → match → search → fetch → price
//! (port of `Services/PriceEstimator.swift`).
//!
//! Sync facade over the async Swift actor; the summary cache is in-memory only.
//! In-flight coalescing / generation guarding lives in the app shell, not here.

mod contributions;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use poe2holder_core::{
    Mod, ModMatch, ModMatcher, ModifierContribution, ModifierFilters, ParsedItem, PseudoConversion,
    PseudoConverter, Rarity, StatCondition, ValueRange,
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
    pub trade_query: Option<TradeQuery>,
    pub modifier_contributions: BTreeMap<usize, ModifierContribution>,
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
            trade_query: self.trade_query.clone(),
            // The previous comparison used a different set of listings.
            modifier_contributions: BTreeMap::new(),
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

const MAX_SEARCH_RESULTS: usize = 40;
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
    name: Option<String>,
    search_type: Option<String>,
    type_filters: TradeFilters,
}

impl ModSearchPlan {
    fn and_query(&self) -> TradeQuery {
        TradeQuery {
            query: QueryBody {
                status: Some(TradeQuery::empty_status()),
                name: self.name.clone(),
                r#type: self.search_type.clone(),
                stats: (!self.stat_group.filters.is_empty()).then(|| vec![self.stat_group.clone()]),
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
                name: self.name.clone(),
                r#type: self.search_type.clone(),
                stats: Some(vec![relaxed_group]),
                filters: Some(self.type_filters.clone()),
            },
            sort: TradeQuery::default_sort(),
        }
    }

    fn filter_label(&self, id: &str) -> String {
        self.matched
            .iter()
            .find(|m| m.result.stat_id == id)
            .map(|m| m.r#mod.text.clone())
            .unwrap_or_else(|| match id {
                "pseudo.pseudo_total_attributes" => "Total Attributes".into(),
                "pseudo.pseudo_total_elemental_resistance" => "Total Elemental Resistance".into(),
                _ => id.to_owned(),
            })
    }

    /// Trade2 charges 5 points per filter, plus group and identity costs.
    /// Keep the strongest rolls and one equipment total before weaker restrictions.
    fn fit_trade_limit(&mut self) -> Vec<String> {
        let mut omitted = Vec::new();
        if self.and_query().complexity() <= 50 {
            return omitted;
        }
        if let Some(types) = &mut self.type_filters.type_filters {
            if self.search_type.is_some()
                || self
                    .type_filters
                    .map_filters
                    .as_ref()
                    .is_some_and(|m| m.filters.map_tier.is_some())
            {
                types.filters.category = None;
            }
            if self.name.is_some() {
                types.filters.rarity = None;
            }
            if types.filters.ilvl.take().is_some() {
                omitted.push("Item level".into());
            }
            if types.filters.category.is_none() && types.filters.rarity.is_none() {
                self.type_filters.type_filters = None;
            }
        }
        if self.and_query().complexity() > 50 {
            if let Some(equipment) = &mut self.type_filters.equipment_filters {
                let stats = &mut equipment.filters;
                let mut totals = [
                    ("DPS", &mut stats.dps),
                    ("pDPS", &mut stats.pdps),
                    ("eDPS", &mut stats.edps),
                    ("Armour", &mut stats.ar),
                    ("Evasion", &mut stats.ev),
                    ("Energy Shield", &mut stats.es),
                    ("Block", &mut stats.block),
                    ("Spirit", &mut stats.spirit),
                    ("Ward", &mut stats.ward),
                    ("Crit", &mut stats.crit),
                    ("APS", &mut stats.aps),
                ];
                totals.sort_by(|a, b| {
                    let min = |range: &Option<RangeFilter>| {
                        range.as_ref().and_then(|r| r.min).unwrap_or(0.0)
                    };
                    min(b.1).total_cmp(&min(a.1))
                });
                for (label, range) in totals.into_iter().skip(1) {
                    if range.take().is_some() {
                        omitted.push(label.into());
                    }
                }
            }
        }
        if self.and_query().complexity() > 50 {
            if let Some(types) = &mut self.type_filters.type_filters {
                if self.search_type.is_some()
                    && types
                        .filters
                        .rarity
                        .as_ref()
                        .and_then(|r| r.option.as_deref())
                        == Some("rare")
                {
                    types.filters.rarity = None;
                    if types.filters.category.is_none() {
                        self.type_filters.type_filters = None;
                    }
                }
            }
        }
        while self.and_query().complexity() > 50 && self.stat_group.filters.len() > 1 {
            let removed = self.stat_group.filters.pop().unwrap();
            omitted.push(self.filter_label(&removed.id));
        }
        if self.and_query().complexity() > 50 && self.type_filters.misc_filters.take().is_some() {
            omitted.push("Corrupted".into());
        }
        if self.and_query().complexity() > 50 {
            if let Some(equipment) = self.type_filters.equipment_filters.take() {
                let fields = serde_json::to_value(equipment.filters).unwrap();
                if let Some(fields) = fields.as_object() {
                    omitted.extend(fields.keys().cloned());
                }
            }
        }
        self.active_count = self.stat_group.filters.len();
        self.all_stat_filters = self.stat_group.filters.clone();
        omitted
    }

    fn price_query(&self, smart_search: bool) -> (TradeQuery, QueryMode) {
        let reduction = match (
            smart_search
                && self.name.is_none()
                && self.type_filters.map_filters.is_none()
                && self.category.as_deref() != Some("map.tablet"),
            self.active_count,
        ) {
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

    /// Price check using the item's ranked default selection.
    pub fn estimate(&self, item: &ParsedItem, league: &str) -> Result<PriceSummary, PriceError> {
        let defaults = self.price_modifier_defaults(item)?;
        let (selected, filters) = (defaults.enabled_indices, defaults.filters);
        self.estimate_with_filters(
            item,
            league,
            Some(&selected),
            &BaseStatFilters::default(),
            true,
            true,
            &filters,
        )
    }

    pub fn price_modifier_defaults(
        &self,
        item: &ParsedItem,
    ) -> Result<poe2holder_core::PriceModifiers, PriceError> {
        if !item.identified
            || !matches!(
                item.rarity,
                Rarity::Rare | Rarity::Magic | Rarity::Unique | Rarity::Waystone
            )
            || item.all_mods().is_empty()
        {
            return Ok(poe2holder_core::PriceModifiers::from_item(item));
        }
        self.ensure_stats()?;
        Ok(self.mod_matcher.price_modifiers(item))
    }

    fn ensure_stats(&self) -> Result<(), PriceError> {
        if !self.mod_matcher.is_loaded() {
            let stats = self
                .trade_client
                .get_stats()
                .map_err(PriceError::SearchFailed)?;
            self.mod_matcher.load_stats(&stats);
        }
        Ok(())
    }

    /// Price check using only the mods at `selected_mod_indices` (indices into `item.all_mods()`).
    /// Pass `None` to use every mod. Currency and gems ignore the selection.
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
        self.estimate_with_filters(
            item,
            league,
            selected_mod_indices,
            base_stats,
            filter_by_base,
            smart_search,
            &ModifierFilters::default(),
        )
    }

    pub fn estimate_with_filters(
        &self,
        item: &ParsedItem,
        league: &str,
        selected_mod_indices: Option<&HashSet<usize>>,
        base_stats: &BaseStatFilters,
        filter_by_base: bool,
        smart_search: bool,
        modifiers: &ModifierFilters,
    ) -> Result<PriceSummary, PriceError> {
        match item.rarity {
            Rarity::Unique
                if !item.identified || selected_mod_indices.is_some_and(HashSet::is_empty) =>
            {
                self.estimate_exact(item, league, filter_by_base)
            }
            Rarity::Currency | Rarity::Gem | Rarity::Normal => {
                self.estimate_exact(item, league, filter_by_base)
            }
            Rarity::Rare | Rarity::Waystone | Rarity::Magic | Rarity::Unique => self
                .estimate_mod_search(
                    item,
                    league,
                    selected_mod_indices,
                    base_stats,
                    filter_by_base,
                    smart_search,
                    modifiers,
                ),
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
            name = (item.identified && item.name != item.base_type).then(|| item.name.clone());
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

        if item.rarity == Rarity::Unique && (!item.identified || item.corrupted) {
            filters
                .get_or_insert_with(TradeFilters::default)
                .misc_filters = Some(MiscFilters {
                filters: MiscFilterValues {
                    identified: (!item.identified).then(|| option_filter("false")),
                    corrupted: item.corrupted.then(|| option_filter("true")),
                    ..Default::default()
                },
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
        let mut summary = Self::build_summary(
            results,
            QueryMode::Exact,
            league,
            item,
            Vec::new(),
            Vec::new(),
        );
        summary.trade_query = Some(query);
        if item.rarity == Rarity::Unique {
            self.add_contributions(&mut summary);
        }
        Ok(summary)
    }

    // MARK: - Mod-based search (rares, waystones, magic)

    fn build_mod_search_plan(
        &self,
        item: &ParsedItem,
        selected_mod_indices: Option<&HashSet<usize>>,
        base_stats: &BaseStatFilters,
    ) -> Result<ModSearchPlan, PriceError> {
        self.build_price_plan(item, selected_mod_indices, base_stats, None)
    }

    fn build_price_plan(
        &self,
        item: &ParsedItem,
        selected_mod_indices: Option<&HashSet<usize>>,
        base_stats: &BaseStatFilters,
        price_filters: Option<&ModifierFilters>,
    ) -> Result<ModSearchPlan, PriceError> {
        let needs_pseudo = price_filters.is_some_and(|f| {
            f.total_attributes.is_some() || f.total_elemental_resistance.is_some()
        });
        if needs_pseudo || !selected_mod_indices.is_some_and(HashSet::is_empty) {
            self.ensure_stats()?;
        }

        let available = self.mod_matcher.stat_ids();
        let (mut matched, unmatched) = self.mod_matcher.match_all(item, selected_mod_indices);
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

        let mut conversion = PseudoConversion {
            pseudo_filters: Vec::new(),
            consumed_indices: HashSet::new(),
            pseudo_ids: Vec::new(),
        };
        let mut all_stat_filters = if let Some(filters) = price_filters {
            let weights = item.modifier_weights();
            matched.sort_by_key(|m| {
                std::cmp::Reverse((filters.minimums.contains_key(&m.index), weights[m.index]))
            });
            price_conditions(item, &matched, filters, &available)
        } else {
            // Item-based live searches retain their stored pseudo range semantics.
            conversion = PseudoConverter::convert_for_item(&matched, Some(&available), item);
            let mut conditions = conversion.pseudo_filters.clone();
            for (index, modifier) in matched.iter().enumerate() {
                if conversion.consumed_indices.contains(&index) {
                    continue;
                }
                conditions.push(StatCondition {
                    id: modifier.result.stat_id.clone(),
                    value: PriceMath::padded_range(&modifier.rolls()).map(|(min, max)| {
                        ValueRange {
                            min: Some(min),
                            max: Some(max),
                        }
                    }),
                    option: None,
                    disabled: modifier.result.confidence < 0.5,
                });
            }
            conditions
        };
        if item.is_tablet() {
            if let Some(uses) = tablet_uses(item) {
                all_stat_filters.insert(
                    0,
                    StatCondition {
                        id: "pseudo.pseudo_number_of_uses_remaining".to_string(),
                        value: Some(ValueRange {
                            min: Some(uses),
                            max: Some(uses),
                        }),
                        option: None,
                        disabled: false,
                    },
                );
            }
        }
        let enabled_filters: Vec<_> = all_stat_filters
            .iter()
            .filter(|f| !f.disabled)
            .cloned()
            .collect();
        let active_count = enabled_filters.len();
        if active_count == 0
            && (price_filters.is_none()
                || (!unmatched.is_empty()
                    && base_stats.is_empty()
                    && item.rarity != Rarity::Unique))
        {
            return Err(PriceError::NotEnoughMods);
        }

        let stat_group = StatFilterGroup {
            r#type: "and".to_string(),
            filters: enabled_filters,
            value: None,
        };

        let category = Self::category_for_item_class(item.item_class.as_deref())
            .or_else(|| (item.rarity == Rarity::Waystone).then(|| "map.waystone".into()));
        let name = (item.rarity == Rarity::Unique && item.name != item.base_type)
            .then(|| item.name.clone());
        let equipment_filters = Self::equipment_filters(base_stats);
        // Waystones rely on the map.waystone category plus map_tier; the API rejects item type strings.
        // Magic names don't match the type line, so rely on category + rarity (base type when the class has no category).
        let mut search_type: Option<String>;
        let search_rarity: Option<OptionFilter>;
        let map_filters: Option<MapFilters>;
        match item.rarity {
            Rarity::Unique => {
                search_type = Some(item.base_type.clone());
                search_rarity = Some(option_filter("unique"));
                map_filters = None;
            }
            Rarity::Waystone => {
                search_type = None; // category "map.waystone" is already set, type isn't needed
                search_rarity = None;
                map_filters = Some(MapFilters {
                    filters: waystone_filters(item, price_filters.is_some()),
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
        if item.is_tablet() {
            search_type = tablet_type(item);
        }
        let type_filters = TradeFilters {
            type_filters: Some(TypeFilters {
                filters: TypeFilterValues {
                    category: category
                        .clone()
                        .map(|category| option_filter(&category)),
                    rarity: search_rarity,
                    ilvl: item
                        .item_level
                        .filter(|_| {
                            price_filters.is_none()
                                || (item.rarity == Rarity::Magic && !item.is_tablet())
                                || !item.fractured_mods.is_empty()
                        })
                        .map(|ilvl| RangeFilter {
                            min: Some(if price_filters.is_some() {
                                ilvl
                            } else {
                                (ilvl - 5).max(0)
                            } as f64),
                            max: price_filters.is_none().then_some((ilvl + 5) as f64),
                        }),
                    quality: None,
                },
            }),
            equipment_filters,
            map_filters,
            misc_filters: item.corrupted.then(|| MiscFilters {
                filters: MiscFilterValues {
                    corrupted: Some(option_filter("true")),
                    ..Default::default()
                },
            }),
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
            name,
            search_type,
            type_filters,
        })
    }

    fn apply_base_filter(search_type: &mut Option<String>, item: &ParsedItem, enabled: bool) {
        // Magic items expose their affixed display name, not a reliable base type.
        if item.is_tablet()
            || enabled && item.rarity == Rarity::Magic
            || !item.identified && item.rarity == Rarity::Unique
        {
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
        modifiers: &ModifierFilters,
    ) -> Result<PriceSummary, PriceError> {
        let mut plan =
            self.build_price_plan(item, selected_mod_indices, base_stats, Some(modifiers))?;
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

        let mut omitted = plan.fit_trade_limit();
        let mut sent = None;
        let automatic = smart_search
            && plan.active_count > 3
            && selected_mod_indices
                .is_some_and(|set| self.mod_matcher.price_modifiers(item).enabled_indices == *set);
        let (results, mode, retry_omitted) =
            Self::search_price_plan(&plan, smart_search && !automatic, |query| {
                sent = Some(query.clone());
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
        omitted.extend(retry_omitted);
        summary.omitted_trade_filters = omitted;
        summary.trade_query = sent;
        self.add_contributions(&mut summary);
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
            "tablets" | "precursor tablets" => "map.tablet",
            "bucklers" => "armour.buckler",
            "talismans" => "weapon.talisman",
            "life flasks" => "flask.life",
            "mana flasks" => "flask.mana",
            "charms" => "flask.charm",
            "jewels" => "jewel",
            _ => return None,
        };
        Some(category.to_string())
    }

    // MARK: - Private Helpers

    fn search_price_plan<T>(
        plan: &ModSearchPlan,
        smart_search: bool,
        mut search: impl FnMut(&TradeQuery) -> Result<T, PriceError>,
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
            let Some(group) = simpler
                .query
                .stats
                .as_mut()
                .and_then(|groups| groups.first_mut())
            else {
                break;
            };
            let filters = &mut group.filters;
            if filters.len() <= 1 {
                break;
            }
            let removed = filters.pop().unwrap();
            omitted.push(plan.filter_label(&removed.id));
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
            trade_query: None,
            modifier_contributions: BTreeMap::new(),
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

fn waystone_filters(item: &ParsedItem, rewards: bool) -> MapFilterValues {
    let minimum = |value: Option<i32>| {
        value.filter(|n| rewards && *n > 0).map(|n| RangeFilter {
            min: Some(n as f64),
            max: None,
        })
    };
    MapFilterValues {
        map_tier: item.waystone_tier.map(|tier| RangeFilter {
            min: Some(tier as f64),
            max: Some(tier as f64),
        }),
        map_packsize: minimum(item.waystone_pack_size),
        map_iir: minimum(item.waystone_rarity),
        map_bonus: minimum(item.waystone_drop_chance),
        map_magic_monsters: minimum(item.waystone_monster_effectiveness),
        map_rare_monsters: minimum(item.waystone_monster_rarity),
        map_revives: None,
    }
}

fn tablet_type(item: &ParsedItem) -> Option<String> {
    let base = item.base_type.replace("Precursor Tablet", "Tablet");
    [
        "Abyss",
        "Breach",
        "Delirium",
        "Expedition",
        "Irradiated",
        "Overseer",
        "Ritual",
        "Temple",
    ]
    .into_iter()
    .map(|name| format!("{name} Tablet"))
    .find(|name| base.contains(name))
    .or_else(|| (item.rarity != Rarity::Magic).then_some(base))
}

fn tablet_uses(item: &ParsedItem) -> Option<f64> {
    let uses = item
        .properties
        .iter()
        .find(|p| p.name.to_ascii_lowercase().contains("uses"));
    if let Some(property) = uses {
        return property
            .values
            .first()?
            .first()?
            .split_whitespace()
            .next()?
            .parse()
            .ok();
    }
    item.all_mods()
        .iter()
        .find(|m| {
            let text = m.text.to_ascii_lowercase();
            text.contains("uses remaining") || text.contains("uses left")
        })?
        .values
        .first()
        .copied()
}

fn price_conditions(
    item: &ParsedItem,
    matched: &[ModMatch],
    filters: &ModifierFilters,
    available: &HashSet<String>,
) -> Vec<StatCondition> {
    let mut conditions = Vec::new();
    let mut replaced = HashSet::new();
    let (attributes, elemental) = item.combined_stats();
    for (id, total, min) in [
        (
            "pseudo.pseudo_total_attributes",
            attributes,
            filters.total_attributes,
        ),
        (
            "pseudo.pseudo_total_elemental_resistance",
            elemental,
            filters.total_elemental_resistance,
        ),
    ] {
        if let (Some(total), Some(min)) = (total, min) {
            if available.contains(id) {
                replaced.extend(total.indices);
                conditions.push(StatCondition {
                    id: id.into(),
                    value: Some(ValueRange {
                        min: Some(min),
                        max: None,
                    }),
                    option: None,
                    disabled: false,
                });
            }
        }
    }
    for m in matched {
        if replaced.contains(&m.index)
            || (item.is_tablet() && m.r#mod.text.to_ascii_lowercase().contains("uses remaining"))
        {
            continue;
        }
        let mut id = m.result.stat_id.clone();
        let mut option = None;
        let unique_jewel = item.rarity == Rarity::Unique && item.is_jewel();
        let mut minimum = filters
            .minimums
            .get(&m.index)
            .copied()
            .unwrap_or_else(|| m.trade_value());
        if !unique_jewel {
            if let Some((base, suffix)) = id.rsplit_once('|') {
                if let Ok(value) = suffix.parse() {
                    option = Some(value);
                    id = base.to_owned();
                    minimum = None;
                }
            }
        }
        let exact = item.rarity == Rarity::Unique
            && (poe2holder_core::modifier_selection::direction_sensitive(&m.r#mod)
                || (unique_jewel && id.contains('|')));
        let inverted = m
            .r#mod
            .text
            .to_ascii_lowercase()
            .ends_with("reduced tribute")
            && m.result
                .text
                .to_ascii_lowercase()
                .ends_with("increased tribute");
        let added = m.r#mod.text.starts_with("Adds ") && m.r#mod.text.contains("Damage");
        if added {
            if let Some(previous) = conditions.iter_mut().find(|c| c.id == id) {
                if let (Some(value), Some(min)) = (&mut previous.value, minimum) {
                    value.min = Some(value.min.unwrap_or(0.0) + min);
                }
                continue;
            }
        }
        conditions.push(StatCondition {
            id,
            option,
            value: minimum.map(|min| ValueRange {
                min: (!inverted).then_some(min),
                max: if inverted {
                    Some(-min)
                } else {
                    exact.then_some(min)
                },
            }),
            disabled: false,
        });
    }
    conditions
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
            roll_range: None,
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
            trade_query: None,
            modifier_contributions: BTreeMap::new(),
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
    fn price_filter_overrides_and_combined_totals_use_only_minimums() {
        let (estimator, matcher) = test_estimator("minimums");
        matcher.load_stats(&[
            StatEntry::new("explicit.life", "# to maximum Life", Some("explicit")),
            StatEntry::new("explicit.cold", "#% to Cold Resistance", Some("explicit")),
            StatEntry::new("explicit.fire", "#% to Fire Resistance", Some("explicit")),
            StatEntry::new(
                "pseudo.pseudo_total_elemental_resistance",
                "#% total Elemental Resistance",
                Some("pseudo"),
            ),
        ]);
        let item = poe2holder_core::ItemParser::parse("Item Class: Rings\nRarity: Rare\nDoom Loop\nGold Ring\n--------\n+80 to maximum Life\n+25% to Cold Resistance\n+35% to Fire Resistance").unwrap();
        let mut defaults = estimator.price_modifier_defaults(&item).unwrap();
        assert_eq!(defaults.enabled_indices, HashSet::from([0]));
        defaults.filters.minimums.insert(0, Some(72.0));
        let plan = estimator
            .build_price_plan(
                &item,
                Some(&defaults.enabled_indices),
                &BaseStatFilters::default(),
                Some(&defaults.filters),
            )
            .unwrap();
        let wire = serde_json::to_value(plan.and_query()).unwrap();
        assert_eq!(
            wire["query"]["stats"][0]["filters"],
            serde_json::json!([
                {"id":"pseudo.pseudo_total_elemental_resistance", "value":{"min":60.0},"disabled":false},
                {"id":"explicit.life", "value":{"min":72.0},"disabled":false}
            ])
        );
    }

    #[test]
    fn price_filter_averages_damage_and_keeps_enum_options_separate() {
        let (estimator, matcher) = test_estimator("damage");
        matcher.load_stats(&[
            StatEntry::new("explicit.fire", "Adds # to # Fire Damage", Some("explicit")),
            StatEntry::new(
                "explicit.choice|4",
                "Grants Fire Resistance",
                Some("explicit"),
            ),
        ]);
        let item = poe2holder_core::ItemParser::parse("Item Class: Rings\nRarity: Rare\nDoom Loop\nGold Ring\n--------\nAdds 5 to 10 Fire Damage\nAdds 10 to 15 Fire Damage\nGrants Fire Resistance").unwrap();
        let plan = estimator
            .build_price_plan(
                &item,
                None,
                &BaseStatFilters::default(),
                Some(&ModifierFilters::default()),
            )
            .unwrap();
        let wire = serde_json::to_value(plan.and_query()).unwrap();
        assert_eq!(
            wire["query"]["stats"][0]["filters"],
            serde_json::json!([
                {"id":"explicit.fire","value":{"min":20.0},"disabled":false},
                {"id":"explicit.choice","value":{"option":4},"disabled":false}
            ])
        );
    }

    #[test]
    fn price_waystone_uses_tier_and_rewards_even_without_selected_modifiers() {
        let (estimator, _) = test_estimator("waystone-rewards");
        let item = poe2holder_core::ItemParser::parse("Item Class: Waystones\nRarity: Rare\nTest\nWaystone (Tier 15)\n--------\nMonster Pack Size: +35%\nItem Rarity: +80%\nWaystone Drop Chance: +250%\nRevives Available: 0\n--------\nMonsters deal 30% of Damage as Extra Fire").unwrap();
        let mut plan = estimator
            .build_price_plan(
                &item,
                Some(&HashSet::new()),
                &BaseStatFilters::default(),
                Some(&ModifierFilters::default()),
            )
            .unwrap();
        plan.fit_trade_limit();
        let query = plan.and_query();
        assert!(query.complexity() <= 50);
        assert!(query.query.stats.is_none());
        let wire = serde_json::to_value(query).unwrap();
        assert_eq!(
            wire["query"]["filters"]["map_filters"]["filters"],
            serde_json::json!({
                "map_tier":{"min":15.0,"max":15.0}, "map_packsize":{"min":35.0}, "map_bonus":{"min":250.0}, "map_iir":{"min":80.0}
            })
        );
    }

    #[test]
    fn price_limit_keeps_strongest_rolls_and_reports_removed_filters() {
        let (estimator, matcher) = test_estimator("limit");
        matcher.load_stats(&[
            StatEntry::new("explicit.life", "# to maximum Life", Some("explicit")),
            StatEntry::new("explicit.mana", "# to maximum Mana", Some("explicit")),
            StatEntry::new(
                "explicit.melee",
                "# to Level of all Melee Skills",
                Some("explicit"),
            ),
            StatEntry::new(
                "explicit.physical",
                "#% increased Physical Damage",
                Some("explicit"),
            ),
        ]);
        let item = poe2holder_core::ItemParser::parse("Item Class: Spears\nRarity: Rare\nTest\nHunting Spear\n--------\n+50 to maximum Mana\n+70 to maximum Life\n+3 to Level of all Melee Skills\n120% increased Physical Damage").unwrap();
        let stats = BaseStatFilters {
            dps: Some(RangeFilter {
                min: Some(230.0),
                max: None,
            }),
            pdps: Some(RangeFilter {
                min: Some(100.0),
                max: None,
            }),
            ..Default::default()
        };
        let mut plan = estimator
            .build_price_plan(&item, None, &stats, Some(&ModifierFilters::default()))
            .unwrap();
        let omitted = plan.fit_trade_limit();
        assert!(plan.and_query().complexity() <= 50);
        assert_eq!(plan.stat_group.filters[0].id, "explicit.melee");
        assert!(omitted.iter().any(|s| s == "+50 to maximum Mana"));
        assert!(omitted.iter().any(|s| s == "pDPS"));
    }

    #[test]
    fn different_damage_types_are_unmatched() {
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
            roll_range: None,
            values: vec![5.0, 10.0],
        });
        let plan = estimator
            .build_mod_search_plan(&item, None, &BaseStatFilters::default())
            .unwrap();
        assert_eq!(plan.active_count, 1);
        assert_eq!(plan.stat_group.filters[0].id, "pseudo.pseudo_total_life");
        assert_eq!(plan.unmatched.len(), 1);
        assert_eq!(plan.unmatched[0].text, "Adds 5 to 10 Fire Damage");
        assert_eq!(
            plan.relaxed_query().query.stats.unwrap()[0].filters.len(),
            1
        );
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
            roll_range: None,
            values: vec![24.0],
        });
        item.explicit_mods.push(Mod {
            text: "+14% to all Elemental Resistances".into(),
            tier: None,
            roll_range: None,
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
                roll_range: None,
                values: vec![14.0],
            },
            Mod {
                text: "+30% to Cold Resistance".into(),
                tier: None,
                roll_range: None,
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
            roll_range: None,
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
                roll_range: None,
                values: vec![40.0],
            },
            Mod {
                text: "+10% to Cold Resistance per Socket".into(),
                tier: None,
                roll_range: None,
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
            roll_range: None,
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
