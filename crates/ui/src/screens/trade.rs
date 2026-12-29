//! Trade tab (port of `UI/TradeView.swift`): metadata-driven filter groups, stat picker,
//! results and listing actions.

use std::collections::HashMap;

use dioxus::prelude::*;
use poe2holder_core::StatEntry;

use crate::backend::{
    BackendHandle, FetchedListing, ItemTypeGroup, TradeFilterGroupDef, TradeFilterInputState,
    TradeSearchConfig, TradeStatRow, TradeTabQuery,
};
use crate::commerce::TradeListingCard;
use crate::controls::{sleep_ms, ButtonKind, PoButton, PoSelect};
use crate::icons::{Icon, Icons};
use crate::item_card::ItemCardSort;
use crate::item_kit::{PoEmptyState, PoErrorBanner};
use crate::primitives::PoActivity;
use crate::primitives::SectionRule;
use crate::screens::SETTINGS_LEAGUE;
use crate::trade_query_editor::{
    display_rarity, item_name_error, new_stat_row, next_sort, resolve_item_name,
    trade_search_config_from_query, trade_status_options, trade_status_title, SortDirection,
    TradeFilterPanel, TradeNamePanel, TradeSearchConfigExt, TradeSort, TradeStatsPanel,
};

/// Maximum listings fetched for a search (`maxFetchedListings = 20`, batches of 10).
const MAX_FETCHED_LISTINGS: usize = 20;
const FETCH_BATCH_SIZE: usize = 10;

/// Live Search → Trade import request (mirrors `AppModel.tradeImport`).
#[derive(Debug, Clone, PartialEq)]
pub enum TradeImport {
    /// Replay a Trade-tab config (trade-type Live Search entries).
    Config(TradeSearchConfig),
    /// Replay a full query built by `live_search_import_config` (item-type entries).
    Query {
        league: String,
        query: TradeTabQuery,
    },
}

/// Pending Live Search → Trade import. The Trade tab consumes it once (fills fields and runs).
pub static TRADE_IMPORT: GlobalSignal<Option<TradeImport>> = Signal::global(|| None);

/// Main-tab selection shared with the shell (`AppModel.selectedTab`): `"priceCheck"`,
/// `"trade"`, `"liveSearch"`, ... The shell can drive this from its tab strip, or pass
/// `active` directly to [`TradeTab`].
pub static SELECTED_TAB: GlobalSignal<String> = Signal::global(|| "priceCheck".to_string());

/// Whether Trade should treat itself as active: `active` wins, else `SELECTED_TAB == "trade"`.
pub fn trade_tab_active(active: Option<bool>, selected_tab: &str) -> bool {
    active.unwrap_or(selected_tab == "trade")
}

/// Every piece of Trade tab state, grouped so handlers can copy one handle set.
#[derive(Clone, Copy)]
struct TradeState {
    results: Signal<Vec<FetchedListing>>,
    total_results: Signal<i64>,
    has_searched: Signal<bool>,
    is_loading: Signal<bool>,
    error_message: Signal<Option<String>>,
    search_generation: Signal<u64>,
    results_league: Signal<String>,
    results_config: Signal<Option<TradeSearchConfig>>,
    sort: Signal<Option<TradeSort>>,
    opening_trade_listing_id: Signal<Option<String>>,
    trade_error: Signal<Option<String>>,
    trade_request_token: Signal<u64>,

    filter_groups: Signal<Vec<TradeFilterGroupDef>>,
    stats: Signal<Vec<StatEntry>>,
    item_groups: Signal<Vec<ItemTypeGroup>>,
    has_loaded: Signal<bool>,
    is_loading_metadata: Signal<bool>,
    metadata_error: Signal<Option<String>>,
    metadata_generation: Signal<u64>,

    status: Signal<String>,
    item_name: Signal<String>,
    filter_states: Signal<HashMap<String, TradeFilterInputState>>,
    stat_mode: Signal<String>,
    stat_count_min: Signal<String>,
    stat_rows: Signal<Vec<TradeStatRow>>,
    filters_collapsed: Signal<bool>,
    imported_name_input: Signal<Option<String>>,
    imported_name: Signal<Option<String>>,
    imported_type: Signal<Option<String>>,

    league: Signal<String>,
}

impl TradeState {
    /// Invalidate any in-flight search and clear results; their league may no longer be current.
    fn invalidate_search(mut self) {
        let next_generation = *self.search_generation.peek() + 1;
        self.search_generation.set(next_generation);
        self.is_loading.set(false);
        self.results.set(Vec::new());
        self.total_results.set(0);
        self.has_searched.set(false);
        self.error_message.set(None);
        self.results_config.set(None);
        self.sort.set(None);
        self.opening_trade_listing_id.set(None);
        self.trade_error.set(None);
        let next_token = *self.trade_request_token.peek() + 1;
        self.trade_request_token.set(next_token);
    }

    /// Reset query inputs and results; keep the loaded trade metadata.
    fn clear_all(mut self) {
        self.invalidate_search();
        self.item_name.set(String::new());
        self.imported_name_input.set(None);
        self.imported_name.set(None);
        self.imported_type.set(None);
        self.filter_states.set(HashMap::new());
        self.stat_mode.set("and".to_string());
        self.stat_count_min.set(String::new());
        self.stat_rows.set(vec![new_stat_row()]);
        self.status.set("online".to_string());
        self.results_league.set(String::new());
    }

    async fn fetch_metadata(mut self, backend: BackendHandle) {
        if *self.is_loading_metadata.peek() {
            return;
        }
        self.is_loading_metadata.set(true);
        self.metadata_error.set(None);
        let generation = *self.metadata_generation.peek() + 1;
        self.metadata_generation.set(generation);
        let result = backend.0.trade_metadata().await;
        if generation != *self.metadata_generation.peek() {
            return;
        }
        self.is_loading_metadata.set(false);
        match result {
            Ok(metadata) => {
                self.filter_groups.set(metadata.filter_groups);
                self.stats.set(metadata.stats);
                self.item_groups.set(metadata.item_types);
                self.has_loaded.set(true);
            }
            Err(message) => self.metadata_error.set(Some(message)),
        }
    }

    /// Snapshot of the current Trade tab inputs, validated like `execute_search`.
    fn current_search_config(mut self) -> Result<TradeSearchConfig, String> {
        let input = self.item_name.peek().trim().to_string();
        let mut resolved_name: Option<String> = None;
        let mut resolved_type: Option<String> = None;
        if input.is_empty() || Some(input.as_str()) != self.imported_name_input.peek().as_deref() {
            self.imported_name_input.set(None);
            self.imported_name.set(None);
            self.imported_type.set(None);
        }
        if !input.is_empty() {
            if Some(input.as_str()) == self.imported_name_input.peek().as_deref() {
                resolved_name = self.imported_name.peek().clone();
                resolved_type = self.imported_type.peek().clone();
            } else {
                let groups = self.item_groups.peek();
                match resolve_item_name(&input, &groups) {
                    None => return Err(item_name_error(&input)),
                    Some(resolved) => {
                        resolved_name = resolved.name;
                        resolved_type = resolved.r#type;
                    }
                }
            }
        }
        let item_groups = self.item_groups.peek();
        Ok(TradeSearchConfig {
            league: self.league.peek().clone(),
            status: self.status.peek().clone(),
            name: resolved_name,
            r#type: resolved_type,
            name_input: input.clone(),
            filter_states: self.filter_states.peek().clone(),
            stat_rows: self.stat_rows.peek().clone(),
            stat_mode: self.stat_mode.peek().clone(),
            stat_count_min: self.stat_count_min.peek().clone(),
            rarity: display_rarity(&input, &item_groups),
        })
    }

    fn execute_search(mut self, backend: BackendHandle) {
        let config = match self.current_search_config() {
            Ok(config) => config,
            Err(message) => {
                self.error_message.set(Some(message));
                return;
            }
        };
        let query = {
            let filter_groups = self.filter_groups.peek();
            config.build_query(&filter_groups, None, None, None)
        };
        self.execute_query(backend, config, query, None, false);
    }

    /// Re-run the current search sorted by `key` (cycle: desc -> asc -> default).
    fn set_sort(mut self, backend: BackendHandle, key: String) {
        let Some(config) = self.results_config.peek().clone() else {
            return;
        };
        let next = next_sort(self.sort.peek().as_ref(), &key);
        let is_default = |sort: Option<&TradeSort>| match sort {
            None => true,
            Some(sort) => sort.key == "price" && sort.direction == SortDirection::Asc,
        };
        if is_default(self.sort.peek().as_ref()) && is_default(next.as_ref()) {
            self.sort.set(next);
            return;
        }
        let query = {
            let filter_groups = self.filter_groups.peek();
            config.build_query(&filter_groups, None, None, next.as_ref())
        };
        self.execute_query(backend, config, query, next, true);
    }

    fn execute_query(
        mut self,
        backend: BackendHandle,
        config: TradeSearchConfig,
        query: TradeTabQuery,
        sort: Option<TradeSort>,
        keep_results: bool,
    ) {
        let prev_sort = self.sort.peek().clone();
        self.sort.set(sort);
        let league = config.league.clone();
        let generation = *self.search_generation.peek() + 1;
        self.search_generation.set(generation);
        self.is_loading.set(true);
        self.error_message.set(None);
        self.trade_error.set(None);
        self.opening_trade_listing_id.set(None);
        let next_token = *self.trade_request_token.peek() + 1;
        self.trade_request_token.set(next_token);
        self.has_searched.set(true);
        if !keep_results {
            self.results.set(Vec::new());
            self.total_results.set(0);
        }
        self.results_league.set(league.clone());
        self.results_config.set(Some(config));

        spawn(async move {
            let search = match backend.0.trade_search(league, query).await {
                Ok(search) => search,
                Err(message) => {
                    if generation == *self.search_generation.peek() {
                        self.is_loading.set(false);
                        self.error_message.set(Some(message));
                        self.sort.set(prev_sort.clone());
                    }
                    return;
                }
            };
            if generation != *self.search_generation.peek() {
                return;
            }
            let fetch_ids: Vec<String> = search
                .result
                .iter()
                .take(MAX_FETCHED_LISTINGS)
                .cloned()
                .collect();
            let mut listings: Vec<FetchedListing> = Vec::new();
            for batch in fetch_ids.chunks(FETCH_BATCH_SIZE) {
                match backend
                    .0
                    .trade_fetch(batch.to_vec(), search.id.clone())
                    .await
                {
                    Ok(fetched) => {
                        if generation != *self.search_generation.peek() {
                            return;
                        }
                        listings.extend(fetched);
                    }
                    Err(message) => {
                        if generation == *self.search_generation.peek() {
                            self.is_loading.set(false);
                            self.error_message.set(Some(message));
                            self.sort.set(prev_sort.clone());
                        }
                        return;
                    }
                }
            }
            if generation != *self.search_generation.peek() {
                return;
            }
            self.results.set(listings);
            self.total_results.set(search.total);
            self.is_loading.set(false);
        });
    }

    fn open_trade(mut self, backend: BackendHandle, listing: FetchedListing) {
        let Some(config) = self.results_config.peek().clone() else {
            self.trade_error
                .set(Some("Run a search before opening a listing.".to_string()));
            return;
        };
        let token = *self.trade_request_token.peek() + 1;
        self.trade_request_token.set(token);
        let generation = *self.search_generation.peek();
        self.opening_trade_listing_id.set(Some(listing.id.clone()));
        self.trade_error.set(None);
        spawn(async move {
            let result = backend.0.listing_trade_url(config, listing).await;
            if token != *self.trade_request_token.peek()
                || generation != *self.search_generation.peek()
            {
                return;
            }
            self.opening_trade_listing_id.set(None);
            match result {
                Ok(url) => {
                    backend.0.open_external(url).await;
                }
                Err(message) => self.trade_error.set(Some(message)),
            }
        });
    }

    fn add_to_live_search(mut self, backend: BackendHandle) {
        match self.current_search_config() {
            Err(message) => self.error_message.set(Some(message)),
            Ok(config) => {
                self.error_message.set(None);
                spawn(async move {
                    backend.0.live_search_add_trade(config).await;
                });
            }
        }
    }

    /// Load a Live Search entry's query into the Trade tab and run it.
    async fn apply_import(mut self, backend: BackendHandle, import: TradeImport) {
        if !*self.has_loaded.peek() {
            if !*self.is_loading_metadata.peek() {
                self.fetch_metadata(backend.clone()).await;
            }
            while *self.is_loading_metadata.peek() {
                sleep_ms(100).await;
            }
        }
        if !*self.has_loaded.peek() {
            let message = self
                .metadata_error
                .peek()
                .clone()
                .unwrap_or_else(|| "Could not load trade filters.".to_string());
            self.error_message.set(Some(message));
            return;
        }
        let (config, query_override) = match import {
            TradeImport::Config(config) => (config, None),
            TradeImport::Query { league, query } => {
                let stats = self.stats.peek();
                let mut config = trade_search_config_from_query(&query, &stats);
                config.league = league;
                (config, Some(query))
            }
        };
        if *self.league.peek() != config.league {
            if let Err(error) = super::change_league(&backend, config.league.clone()).await {
                self.error_message.set(Some(error));
                return;
            }
            self.league.set(config.league.clone());
        }
        self.invalidate_search();
        self.status.set(config.status.clone());
        let imported_input = config.name_input.trim().to_string();
        self.item_name.set(if imported_input.is_empty() {
            config
                .name
                .clone()
                .or_else(|| config.r#type.clone())
                .unwrap_or_default()
        } else {
            imported_input.clone()
        });
        self.imported_name_input.set(Some(imported_input));
        self.imported_name.set(config.name.clone());
        self.imported_type.set(config.r#type.clone());
        self.filter_states.set(config.filter_states.clone());
        self.stat_rows.set(if config.stat_rows.is_empty() {
            vec![new_stat_row()]
        } else {
            config.stat_rows.clone()
        });
        self.stat_mode.set(config.stat_mode.clone());
        self.stat_count_min.set(config.stat_count_min.clone());
        self.filters_collapsed.set(false);
        match query_override {
            Some(query) => self.execute_query(backend, config, query, None, false),
            None => self.execute_search(backend),
        }
    }
}

/// Trade tab: status select + Clear/Search, collapsible filters (name panel, dynamic filter
/// groups, stats panel) and the results section.
#[component]
pub fn TradeTab(
    #[props(default)] backend: BackendHandle,
    /// Whether the Trade tab is currently selected. When omitted, [`SELECTED_TAB`] is used.
    #[props(default)] active: Option<bool>,
) -> Element {
    let mut state = TradeState {
        results: use_signal(Vec::<FetchedListing>::new),
        total_results: use_signal(|| 0i64),
        has_searched: use_signal(|| false),
        is_loading: use_signal(|| false),
        error_message: use_signal(|| None::<String>),
        search_generation: use_signal(|| 0u64),
        results_league: use_signal(String::new),
        results_config: use_signal(|| None::<TradeSearchConfig>),
        sort: use_signal(|| None::<TradeSort>),
        opening_trade_listing_id: use_signal(|| None::<String>),
        trade_error: use_signal(|| None::<String>),
        trade_request_token: use_signal(|| 0u64),
        filter_groups: use_signal(Vec::<TradeFilterGroupDef>::new),
        stats: use_signal(Vec::<StatEntry>::new),
        item_groups: use_signal(Vec::<ItemTypeGroup>::new),
        has_loaded: use_signal(|| false),
        is_loading_metadata: use_signal(|| false),
        metadata_error: use_signal(|| None::<String>),
        metadata_generation: use_signal(|| 0u64),
        status: use_signal(|| "online".to_string()),
        item_name: use_signal(String::new),
        filter_states: use_signal(HashMap::<String, TradeFilterInputState>::new),
        stat_mode: use_signal(|| "and".to_string()),
        stat_count_min: use_signal(String::new),
        stat_rows: use_signal(|| vec![new_stat_row()]),
        filters_collapsed: use_signal(|| false),
        imported_name_input: use_signal(|| None::<String>),
        imported_name: use_signal(|| None::<String>),
        imported_type: use_signal(|| None::<String>),
        league: use_signal(|| SETTINGS_LEAGUE().unwrap_or_else(|| "Standard".to_string())),
    };

    // Lazy-load metadata once when Trade is selected.
    let active_now = trade_tab_active(active, &SELECTED_TAB());
    {
        let backend = backend.clone();
        use_effect(use_reactive!(|active_now| {
            if !active_now {
                return;
            }
            let backend = backend.clone();
            spawn(async move {
                if !*state.has_loaded.peek() && !*state.is_loading_metadata.peek() {
                    state.fetch_metadata(backend.clone()).await;
                }
            });
        }));
    }

    // Follow league changes made in Settings or by importing a live search.
    use_effect(move || {
        if let Some(next) = SETTINGS_LEAGUE() {
            if next != *state.league.peek() {
                let invalidate =
                    *state.has_searched.peek() && *state.results_league.peek() != next;
                let mut league_signal = state.league;
                league_signal.set(next);
                if invalidate {
                    state.invalidate_search();
                }
            }
        }
    });

    // Consume Live Search → Trade imports (also while the tab is inactive).
    {
        let backend = backend.clone();
        use_effect(move || {
            if let Some(import) = TRADE_IMPORT() {
                let mut import_signal = TRADE_IMPORT.signal();
                import_signal.set(None);
                let backend = backend.clone();
                spawn(async move {
                    state.apply_import(backend, import).await;
                });
            }
        });
    }

    let groups = (state.filter_groups)();
    let filter_states_value = (state.filter_states)();
    let stat_rows_value = (state.stat_rows)();
    let stat_mode_value = (state.stat_mode)();
    let stat_count_min_value = (state.stat_count_min)();
    let status_value = (state.status)();
    let item_name_value = (state.item_name)();
    let loading = (state.is_loading)();
    let error_message = (state.error_message)();
    let has_searched = (state.has_searched)();
    let has_loaded = (state.has_loaded)();
    let is_loading_metadata = (state.is_loading_metadata)();
    let metadata_error = (state.metadata_error)();
    let filters_collapsed = (state.filters_collapsed)();
    let results_value = (state.results)();
    let total_results = (state.total_results)();
    let results_league = (state.results_league)();
    let trade_error = (state.trade_error)();
    let opening = (state.opening_trade_listing_id)();
    let sort_value = (state.sort)();

    let status_options = trade_status_options(&groups);
    let status_labels: Vec<String> = status_options
        .iter()
        .map(|id| trade_status_title(id, &groups))
        .collect();
    let status_display = trade_status_title(&status_value, &groups);
    let on_status = move |value: String| state.status.set(value);
    let on_clear = move |_| state.clear_all();
    let backend_search = backend.clone();
    let on_search = move |_| state.execute_search(backend_search.clone());
    let on_toggle_filters = move |_| {
        let collapsed = *state.filters_collapsed.peek();
        state.filters_collapsed.set(!collapsed);
    };
    let backend_live = backend.clone();
    let on_live_search = move |_| state.add_to_live_search(backend_live.clone());
    let backend_retry = backend.clone();
    let on_retry_metadata = move |_| {
        let backend = backend_retry.clone();
        spawn(async move {
            state.fetch_metadata(backend).await;
        });
    };
    let on_name_input = move |value: String| state.item_name.set(value);
    let on_filter_state = move |(key, new_state): (String, TradeFilterInputState)| {
        let mut map = state.filter_states.peek().clone();
        map.insert(key, new_state);
        state.filter_states.set(map);
    };
    let on_rows_change = move |rows: Vec<TradeStatRow>| state.stat_rows.set(rows);
    let on_mode_change = move |mode: String| state.stat_mode.set(mode);
    let on_count_min_change = move |value: String| state.stat_count_min.set(value);
    let backend_copy = backend.clone();
    let on_copy_whisper: EventHandler<String> = EventHandler::new(move |text: String| {
        let backend = backend_copy.clone();
        spawn(async move {
            backend.0.copy_to_clipboard(text).await;
        });
    });
    let backend_sort = backend.clone();
    let card_sort = ItemCardSort {
        active: sort_value.clone(),
        on_sort: EventHandler::new(move |key: String| {
            state.set_sort(backend_sort.clone(), key);
        }),
    };

    let filter_nodes: Vec<Element> = groups
        .iter()
        .filter(|group| group.id != "status_filters")
        .map(|group| {
            let group = group.clone();
            rsx! {
                TradeFilterPanel {
                    key: "{group.id}",
                    group,
                    filter_states: filter_states_value.clone(),
                    on_state_change: on_filter_state,
                }
            }
        })
        .collect();

    let metadata_row: Element = if is_loading_metadata {
        rsx! {
            div { class: "trade__metadata-loading", role: "status", "aria-live": "polite",
                PoActivity {}
                span { "Loading trade filters..." }
            }
        }
    } else if let Some(message) = metadata_error.clone() {
        rsx! {
            div { class: "trade__metadata-error",
                PoErrorBanner { message }
                PoButton {
                    kind: ButtonKind::Secondary,
                    compact: true,
                    onclick: on_retry_metadata,
                    "Retry"
                }
            }
        }
    } else {
        rsx! {}
    };

    let filters_body: Element = if filters_collapsed {
        rsx! {}
    } else {
        let stats_panel: Element = if has_loaded {
            rsx! {
                TradeStatsPanel {
                    stats: (state.stats)(),
                    stat_rows: stat_rows_value,
                    stat_mode: stat_mode_value,
                    stat_count_min: stat_count_min_value,
                    on_rows_change,
                    on_mode_change,
                    on_count_min_change,
                }
            }
        } else {
            rsx! {}
        };
        rsx! {
            div { class: "trade__filters",
                TradeNamePanel { item_name: item_name_value, on_input: on_name_input }
                for node in filter_nodes {
                    {node}
                }
                {stats_panel}
            }
        }
    };

    let results_section: Element = if loading || error_message.is_some() || has_searched {
        if loading {
            rsx! {
                div { class: "trade__loading", role: "status", "aria-live": "polite",
                    PoActivity { class: "po-activity--large".to_string() }
                }
            }
        } else if let Some(message) = error_message.clone().filter(|_| results_value.is_empty()) {
            rsx! { PoErrorBanner { message } }
        } else {
            let cards: Vec<Element> = results_value
                .iter()
                .map(|listing| {
                    let listing_key = listing.id.clone();
                    let listing_owned = listing.clone();
                    let backend_open = backend.clone();
                    let on_open = move |_| {
                        state.open_trade(backend_open.clone(), listing_owned.clone());
                    };
                    rsx! {
                        TradeListingCard {
                            key: "{listing_key}",
                            listing: listing.clone(),
                            sort: Some(card_sort.clone()),
                            on_open_trade: Some(EventHandler::new(on_open)),
                            trade_busy: opening.is_some(),
                            on_copy_whisper: Some(on_copy_whisper),
                        }
                    }
                })
                .collect();
            rsx! {
                if let Some(message) = error_message.clone() {
                    PoErrorBanner { message }
                }
                div { class: "trade__results",
                    SectionRule {
                        title: format!(
                            "Results — {} (showing {} of {})",
                            results_league,
                            results_value.len(),
                            total_results
                        ),
                    }
                    if let Some(message) = trade_error.clone() {
                        span { class: "trade__trade-error", "{message}" }
                    }
                    if results_value.is_empty() {
                        PoEmptyState {
                            message: "No listings found".to_string(),
                            class: "trade__empty".to_string(),
                        }
                    } else {
                        for card in cards {
                            {card}
                        }
                    }
                }
            }
        }
    } else {
        rsx! {}
    };

    rsx! {
        div { class: "screen trade",
            div { class: "trade__topbar",
                div { class: "trade__status",
                    PoSelect {
                        options: status_options,
                        labels: status_labels,
                        display: status_display,
                        value: status_value,
                        disabled: loading,
                        aria_label: "Listing status".to_string(),
                        onchange: on_status,
                    }
                }
                span { class: "trade__spacer" }
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
                    onclick: on_clear,
                    "Clear"
                }
                PoButton {
                    kind: ButtonKind::Primary,
                    disabled: loading || !has_loaded,
                    onclick: on_search,
                    Icon { name: Icons::Magnifyingglass, size: 16 }
                    "Search"
                }
            }
            div { class: "trade__filters-header",
                SectionRule { title: "Filters" }
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
                    aria_label: Some(
                        if filters_collapsed { "Show filters" } else { "Hide filters" }.to_string()
                    ),
                    onclick: on_toggle_filters,
                    Icon {
                        name: if filters_collapsed { Icons::ChevronDown } else { Icons::ChevronUp },
                        size: 16,
                    }
                }
                PoButton {
                    kind: ButtonKind::Secondary,
                    compact: true,
                    disabled: !has_loaded || is_loading_metadata,
                    onclick: on_live_search,
                    Icon { name: Icons::RadioWaves, size: 16 }
                    "Live search"
                }
            }
            {metadata_row}
            {filters_body}
            {results_section}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trade_query_editor::build_trade_tab_query;

    fn config() -> TradeSearchConfig {
        TradeSearchConfig {
            league: "Hardcore".to_string(),
            status: "any".to_string(),
            name: Some("Astramentis".to_string()),
            r#type: Some("Stellar Amulet".to_string()),
            name_input: "Astramentis".to_string(),
            filter_states: HashMap::new(),
            stat_rows: Vec::new(),
            stat_mode: "and".to_string(),
            stat_count_min: String::new(),
            rarity: poe2holder_core::Rarity::Unique,
        }
    }

    #[test]
    fn importing_a_search_updates_the_shared_and_persisted_league() {
        fn app() -> Element {
            let backend = consume_context::<BackendHandle>();
            use_effect(move || {
                TRADE_IMPORT.signal().set(Some(TradeImport::Config(config())));
            });
            rsx! { TradeTab { backend, active: Some(true) } }
        }

        let backend = BackendHandle::new(crate::backend::MockBackend::new());
        let mut dom = VirtualDom::new(app);
        dom.insert_any_root_context(Box::new(backend.clone()));
        dom.rebuild_in_place();
        dom.render_immediate_to_vec();
        assert_eq!(dom.in_scope(ScopeId::ROOT, || SETTINGS_LEAGUE()), Some("Hardcore".into()));
        dom.in_scope(ScopeId::ROOT, || {
            spawn(async move {
                assert_eq!(backend.0.app_state().await.league, "Hardcore");
            });
        });
        dom.process_events();
    }

    #[test]
    fn trade_import_variants_clone_and_compare() {
        let import = TradeImport::Config(config());
        assert_eq!(import.clone(), import);
        let query = build_trade_tab_query(
            "online",
            None,
            None,
            &[],
            "and",
            "",
            &Default::default(),
            None,
        );
        let from_query = TradeImport::Query {
            league: "Standard".to_string(),
            query,
        };
        assert_ne!(import, from_query);
    }
}
