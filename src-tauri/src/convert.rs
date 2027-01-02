//! Conversions between `poe2holder-api` wire DTOs and `poe2holder-app` / `poe2holder-core`
//! domain types. Kept in the shell because neither `api` nor the UI may depend on `app`.

use poe2holder_api as api;
use poe2holder_app::base_stats::BaseStatFilters as AppBaseStatFilters;
use poe2holder_app::live_search::LiveSearchStatus;
use poe2holder_app::live_search_store::{
    ItemSearchConfig as AppItemSearchConfig, LiveSearchConfig as AppLiveSearchConfig,
    LiveSearchEntry, TradeSearchConfig as AppTradeSearchConfig,
};
use poe2holder_app::price_estimator::{
    PriceSummary as AppPriceSummary, PricedResult as AppPricedResult, QueryMode as AppQueryMode,
};
use poe2holder_app::scout::{
    Poe2ScoutCurrency as AppScoutCurrency, Poe2ScoutItem as AppScoutItem,
    Poe2ScoutPricePoint as AppScoutPricePoint,
};
use poe2holder_app::trade::{
    FetchedItem as AppFetchedItem, FetchedListing as AppFetchedListing,
    ItemProperty as AppItemProperty, ItemSocket as AppItemSocket,
    ItemTypeEntry as AppItemTypeEntry, ItemTypeGroup as AppItemTypeGroup,
    ListingAccount as AppListingAccount, ListingInfo as AppListingInfo,
    ListingPrice as AppListingPrice, TradeFilterDef as AppTradeFilterDef,
    TradeFilterGroupDef as AppTradeFilterGroupDef, TradeFilterInputDef as AppTradeFilterInputDef,
    TradeFilterOption as AppTradeFilterOption, TradeFilterOptionDef as AppTradeFilterOptionDef,
    TradeSearchResult as AppTradeSearchResult,
};
use poe2holder_app::trade_query::RangeFilter as AppRangeFilter;
use poe2holder_app::trade_tab_query::{
    TradeFilterInputState as AppTradeFilterInputState, TradeStatRow as AppTradeStatRow,
};
use poe2holder_core::{
    CraftCostEstimate as CoreCraftCostEstimate, ModMatch as CoreModMatch, StatEntry,
};
use uuid::Uuid;

// MARK: - Price check

pub fn base_stat_filters(filters: api::BaseStatFilters) -> AppBaseStatFilters {
    let range = |filter: Option<api::RangeFilter>| {
        filter.map(|filter| AppRangeFilter {
            min: filter.min,
            max: filter.max,
        })
    };
    AppBaseStatFilters {
        dps: range(filters.dps),
        pdps: range(filters.pdps),
        edps: range(filters.edps),
        ar: range(filters.ar),
        ev: range(filters.ev),
        es: range(filters.es),
        crit: range(filters.crit),
        aps: range(filters.aps),
        ward: range(filters.ward),
        block: range(filters.block),
        spirit: range(filters.spirit),
    }
}

pub fn api_base_stat_filters(filters: &AppBaseStatFilters) -> api::BaseStatFilters {
    let range = |filter: &Option<AppRangeFilter>| {
        filter.as_ref().map(|filter| api::RangeFilter {
            min: filter.min,
            max: filter.max,
        })
    };
    api::BaseStatFilters {
        dps: range(&filters.dps),
        pdps: range(&filters.pdps),
        edps: range(&filters.edps),
        ar: range(&filters.ar),
        ev: range(&filters.ev),
        es: range(&filters.es),
        crit: range(&filters.crit),
        aps: range(&filters.aps),
        ward: range(&filters.ward),
        block: range(&filters.block),
        spirit: range(&filters.spirit),
    }
}

fn query_mode(mode: AppQueryMode) -> api::QueryMode {
    match mode {
        AppQueryMode::Exact => api::QueryMode::Exact,
        AppQueryMode::Similar => api::QueryMode::Similar,
        AppQueryMode::Relaxed => api::QueryMode::Relaxed,
    }
}

fn mod_match(matched: &CoreModMatch) -> api::ModMatch {
    api::ModMatch {
        r#mod: matched.r#mod.clone(),
        result: api::ModMatchResult {
            stat_id: matched.result.stat_id.clone(),
            confidence: matched.result.confidence,
            text: matched.result.text.clone(),
        },
        r#type: matched.r#type,
    }
}

pub fn priced_result(result: &AppPricedResult) -> api::PricedResult {
    api::PricedResult {
        id: result.id.to_string(),
        listing: fetched_listing(&result.listing),
        chaos_value: result.chaos_value,
        whisper: result.whisper.clone(),
    }
}

pub fn price_summary(summary: &AppPriceSummary) -> api::PriceSummary {
    api::PriceSummary {
        id: summary.id.to_string(),
        query_mode: query_mode(summary.query_mode),
        results: summary.results.iter().map(priced_result).collect(),
        min_price: summary.min_price,
        max_price: summary.max_price,
        median_price: summary.median_price,
        mean_price: summary.mean_price,
        total_listings: summary.total_listings,
        matched_mods: summary.matched_mods,
        unmatched_mods: summary.unmatched_mods,
        search_id: summary.search_id.clone(),
        currency: summary.currency.clone(),
        currency_label: summary.currency_label(),
        league: summary.league.clone(),
        source_item: summary.source_item.clone(),
        matched: summary.matched.iter().map(mod_match).collect(),
        unmatched: summary.unmatched.clone(),
        listings: summary.listings.iter().map(fetched_listing).collect(),
        is_cached: summary.is_cached,
        failed_fetch_batches: summary.failed_fetch_batches,
        omitted_trade_filters: summary.omitted_trade_filters.clone(),
        modifier_contributions: summary.modifier_contributions.clone(),
        trade_query: summary
            .trade_query
            .as_ref()
            .and_then(|query| trade_tab_query_from_app(query).ok()),
    }
}

// MARK: - Fetched listings

pub fn fetched_listing(listing: &AppFetchedListing) -> api::FetchedListing {
    api::FetchedListing {
        id: listing.id.clone(),
        item: fetched_item(&listing.item),
        listing: listing_info(&listing.listing),
    }
}

pub fn app_fetched_listing(listing: api::FetchedListing) -> AppFetchedListing {
    AppFetchedListing {
        id: listing.id,
        item: app_fetched_item(listing.item),
        listing: app_listing_info(listing.listing),
    }
}

fn item_property(property: &AppItemProperty) -> api::ItemProperty {
    api::ItemProperty {
        name: property.name.clone(),
        values: property.values.clone(),
        display_mode: property.display_mode,
        r#type: property.r#type,
    }
}

fn app_item_property(property: api::ItemProperty) -> AppItemProperty {
    AppItemProperty {
        name: property.name,
        values: property.values,
        display_mode: property.display_mode,
        r#type: property.r#type,
    }
}

fn item_socket(socket: &AppItemSocket) -> api::ItemSocket {
    api::ItemSocket {
        group: socket.group,
        s_colour: socket.s_colour.clone(),
    }
}

fn app_item_socket(socket: api::ItemSocket) -> AppItemSocket {
    AppItemSocket {
        group: socket.group,
        s_colour: socket.s_colour,
    }
}

pub fn fetched_item(item: &AppFetchedItem) -> api::FetchedItem {
    api::FetchedItem {
        name: item.name.clone(),
        type_line: item.type_line.clone(),
        base_type: item.base_type.clone(),
        item_level: item.item_level,
        icon: item.icon.clone(),
        identified: item.identified,
        corrupted: item.corrupted,
        frame_type: item.frame_type,
        properties: item
            .properties
            .as_ref()
            .map(|props| props.iter().map(item_property).collect()),
        requirements: item
            .requirements
            .as_ref()
            .map(|props| props.iter().map(item_property).collect()),
        explicit_mods: item.explicit_mods.clone(),
        implicit_mods: item.implicit_mods.clone(),
        enchant_mods: item.enchant_mods.clone(),
        crafted_mods: item.crafted_mods.clone(),
        fractured_mods: item.fractured_mods.clone(),
        rune_mods: item.rune_mods.clone(),
        desecrated_mods: item.desecrated_mods.clone(),
        mutated_mods: item.mutated_mods.clone(),
        mod_tiers: item.mod_tiers.clone(),
        mod_hashes: item.mod_hashes.clone(),
        sockets: item
            .sockets
            .as_ref()
            .map(|sockets| sockets.iter().map(item_socket).collect()),
        stack_size: item.stack_size,
        max_stack_size: item.max_stack_size,
    }
}

pub fn app_fetched_item(item: api::FetchedItem) -> AppFetchedItem {
    AppFetchedItem {
        name: item.name,
        type_line: item.type_line,
        base_type: item.base_type,
        item_level: item.item_level,
        icon: item.icon,
        identified: item.identified,
        corrupted: item.corrupted,
        frame_type: item.frame_type,
        properties: item
            .properties
            .map(|props| props.into_iter().map(app_item_property).collect()),
        requirements: item
            .requirements
            .map(|props| props.into_iter().map(app_item_property).collect()),
        explicit_mods: item.explicit_mods,
        implicit_mods: item.implicit_mods,
        enchant_mods: item.enchant_mods,
        crafted_mods: item.crafted_mods,
        fractured_mods: item.fractured_mods,
        rune_mods: item.rune_mods,
        desecrated_mods: item.desecrated_mods,
        mutated_mods: item.mutated_mods,
        mod_tiers: item.mod_tiers,
        mod_hashes: item.mod_hashes,
        sockets: item
            .sockets
            .map(|sockets| sockets.into_iter().map(app_item_socket).collect()),
        stack_size: item.stack_size,
        max_stack_size: item.max_stack_size,
    }
}

fn listing_price(price: &AppListingPrice) -> api::ListingPrice {
    api::ListingPrice {
        r#type: price.r#type.clone(),
        amount: price.amount,
        currency: price.currency.clone(),
    }
}

fn app_listing_price(price: api::ListingPrice) -> AppListingPrice {
    AppListingPrice {
        r#type: price.r#type,
        amount: price.amount,
        currency: price.currency,
    }
}

fn listing_account(account: &AppListingAccount) -> api::ListingAccount {
    api::ListingAccount {
        name: account.name.clone(),
        last_character_name: account.last_character_name.clone(),
    }
}

fn app_listing_account(account: api::ListingAccount) -> AppListingAccount {
    AppListingAccount {
        name: account.name,
        last_character_name: account.last_character_name,
    }
}

pub fn listing_info(listing: &AppListingInfo) -> api::ListingInfo {
    api::ListingInfo {
        indexed: listing.indexed.clone(),
        price: listing.price.as_ref().map(listing_price),
        whisper: listing.whisper.clone(),
        account: listing.account.as_ref().map(listing_account),
    }
}

pub fn app_listing_info(listing: api::ListingInfo) -> AppListingInfo {
    AppListingInfo {
        indexed: listing.indexed,
        price: listing.price.map(app_listing_price),
        whisper: listing.whisper,
        account: listing.account.map(app_listing_account),
    }
}

// MARK: - Trade

pub fn trade_metadata(
    filter_groups: Vec<AppTradeFilterGroupDef>,
    stats: Vec<StatEntry>,
    item_types: Vec<AppItemTypeGroup>,
) -> api::TradeMetadata {
    api::TradeMetadata {
        filter_groups: filter_groups.iter().map(trade_filter_group_def).collect(),
        stats,
        item_types: item_types.iter().map(item_type_group).collect(),
    }
}

fn trade_filter_group_def(group: &AppTradeFilterGroupDef) -> api::TradeFilterGroupDef {
    api::TradeFilterGroupDef {
        id: group.id.clone(),
        title: group.title.clone(),
        hidden: group.hidden,
        filters: group.filters.iter().map(trade_filter_def).collect(),
    }
}

fn trade_filter_def(def: &AppTradeFilterDef) -> api::TradeFilterDef {
    api::TradeFilterDef {
        id: def.id.clone(),
        text: def.text.clone(),
        full_span: def.full_span,
        min_max: def.min_max,
        input: def.input.as_ref().map(trade_filter_input_def),
        option: def.option.as_ref().map(trade_filter_option_def),
    }
}

fn trade_filter_input_def(def: &AppTradeFilterInputDef) -> api::TradeFilterInputDef {
    api::TradeFilterInputDef {
        placeholder: def.placeholder.clone(),
    }
}

fn trade_filter_option_def(def: &AppTradeFilterOptionDef) -> api::TradeFilterOptionDef {
    api::TradeFilterOptionDef {
        options: def.options.iter().map(trade_filter_option).collect(),
    }
}

fn trade_filter_option(option: &AppTradeFilterOption) -> api::TradeFilterOption {
    api::TradeFilterOption {
        id: option.id.clone(),
        text: option.text.clone(),
    }
}

fn item_type_group(group: &AppItemTypeGroup) -> api::ItemTypeGroup {
    api::ItemTypeGroup {
        id: group.id.clone(),
        label: group.label.clone(),
        entries: group.entries.iter().map(item_type_entry).collect(),
    }
}

fn item_type_entry(entry: &AppItemTypeEntry) -> api::ItemTypeEntry {
    api::ItemTypeEntry {
        r#type: entry.r#type.clone(),
        text: entry.text.clone(),
        name: entry.name.clone(),
    }
}

pub fn trade_search_result(result: &AppTradeSearchResult) -> api::TradeSearchResult {
    api::TradeSearchResult {
        id: result.id.clone(),
        total: result.total,
        result: result.result.clone(),
    }
}

/// Live searches build the `app` query type (Serialize only); the wire shape is identical.
pub fn trade_tab_query_from_app(
    query: &impl serde::Serialize,
) -> Result<api::TradeTabQuery, String> {
    let value = serde_json::to_value(query).map_err(|error| error.to_string())?;
    serde_json::from_value(value).map_err(|error| error.to_string())
}

// MARK: - Live search

pub fn live_search_entry_view(entry: &LiveSearchEntry) -> api::LiveSearchEntryView {
    let (status, failed_message) = if entry.is_loading() {
        ("preparing".to_string(), None)
    } else {
        match entry.manager.status() {
            LiveSearchStatus::Idle => match entry.error_message() {
                Some(message) => ("failed".to_string(), Some(message)),
                None => ("idle".to_string(), None),
            },
            LiveSearchStatus::Connecting => ("connecting".to_string(), None),
            LiveSearchStatus::Live => ("live".to_string(), None),
            LiveSearchStatus::Failed(message) => ("failed".to_string(), Some(message)),
        }
    };
    api::LiveSearchEntryView {
        id: entry.id.to_string(),
        config: live_search_config(&entry.config()),
        status,
        new_results: entry
            .manager
            .new_results()
            .iter()
            .map(priced_result)
            .collect(),
        failed_message,
    }
}

fn trade_filter_input_state(state: &AppTradeFilterInputState) -> api::TradeFilterInputState {
    api::TradeFilterInputState {
        option: state.option.clone(),
        min: state.min.clone(),
        max: state.max.clone(),
        input: state.input.clone(),
    }
}

fn app_trade_filter_input_state(state: api::TradeFilterInputState) -> AppTradeFilterInputState {
    AppTradeFilterInputState {
        option: state.option,
        min: state.min,
        max: state.max,
        input: state.input,
    }
}

fn trade_stat_row(row: &AppTradeStatRow) -> api::TradeStatRow {
    api::TradeStatRow {
        id: row.id.to_string(),
        stat: row.stat.clone(),
        min: row.min.clone(),
        max: row.max.clone(),
    }
}

fn app_trade_stat_row(row: api::TradeStatRow) -> AppTradeStatRow {
    AppTradeStatRow {
        id: Uuid::parse_str(&row.id).unwrap_or_else(|_| Uuid::new_v4()),
        stat: row.stat,
        min: row.min,
        max: row.max,
    }
}

fn trade_search_config(config: &AppTradeSearchConfig) -> api::TradeSearchConfig {
    api::TradeSearchConfig {
        league: config.league.clone(),
        status: config.status.clone(),
        name: config.name.clone(),
        r#type: config.r#type.clone(),
        name_input: config.name_input.clone(),
        filter_states: config
            .filter_states
            .iter()
            .map(|(key, state)| (key.clone(), trade_filter_input_state(state)))
            .collect(),
        stat_rows: config.stat_rows.iter().map(trade_stat_row).collect(),
        stat_mode: config.stat_mode.clone(),
        stat_count_min: config.stat_count_min.clone(),
        rarity: config.rarity,
    }
}

pub fn app_trade_search_config(config: api::TradeSearchConfig) -> AppTradeSearchConfig {
    AppTradeSearchConfig {
        league: config.league,
        status: config.status,
        name: config.name,
        r#type: config.r#type,
        name_input: config.name_input,
        filter_states: config
            .filter_states
            .into_iter()
            .map(|(key, state)| (key, app_trade_filter_input_state(state)))
            .collect(),
        stat_rows: config
            .stat_rows
            .into_iter()
            .map(app_trade_stat_row)
            .collect(),
        stat_mode: config.stat_mode,
        stat_count_min: config.stat_count_min,
        rarity: config.rarity,
    }
}

fn item_search_config(config: &AppItemSearchConfig) -> api::ItemSearchConfig {
    api::ItemSearchConfig {
        item: config.item.clone(),
        selected_mod_indices: config.selected_mod_indices.clone(),
        base_stats: api_base_stat_filters(&config.base_stats),
        league: config.league.clone(),
    }
}

pub fn app_item_search_config(config: api::ItemSearchConfig) -> AppItemSearchConfig {
    AppItemSearchConfig {
        item: config.item,
        selected_mod_indices: config.selected_mod_indices,
        base_stats: base_stat_filters(config.base_stats),
        league: config.league,
    }
}

fn live_search_config(config: &AppLiveSearchConfig) -> api::LiveSearchConfig {
    match config {
        AppLiveSearchConfig::Trade(config) => {
            api::LiveSearchConfig::Trade(trade_search_config(config))
        }
        AppLiveSearchConfig::Item(config) => {
            api::LiveSearchConfig::Item(item_search_config(config))
        }
    }
}

pub fn app_live_search_config(config: api::LiveSearchConfig) -> AppLiveSearchConfig {
    match config {
        api::LiveSearchConfig::Trade(config) => {
            AppLiveSearchConfig::Trade(app_trade_search_config(config))
        }
        api::LiveSearchConfig::Item(config) => {
            AppLiveSearchConfig::Item(app_item_search_config(config))
        }
    }
}

// MARK: - Scout / Craft

pub fn scout_currency(currency: AppScoutCurrency) -> api::Poe2ScoutCurrency {
    api::Poe2ScoutCurrency {
        api_id: currency.api_id,
        text: currency.text,
    }
}

pub fn scout_item(item: AppScoutItem) -> api::Poe2ScoutItem {
    api::Poe2ScoutItem {
        item_id: item.item_id,
        category_api_id: item.category_api_id,
        text: item.text,
        name: item.name,
        r#type: item.r#type,
        api_id: item.api_id,
        current_price: item.current_price,
        icon_url: item.icon_url,
    }
}

pub fn scout_price_point(point: AppScoutPricePoint) -> api::Poe2ScoutPricePoint {
    api::Poe2ScoutPricePoint {
        price: point.price,
        time: point.time,
        quantity: point.quantity,
    }
}

pub fn craft_cost_estimate(estimate: CoreCraftCostEstimate) -> api::CraftCostEstimate {
    api::CraftCostEstimate {
        chaos: estimate.chaos,
        unpriced_actions: estimate.unpriced_actions,
    }
}
