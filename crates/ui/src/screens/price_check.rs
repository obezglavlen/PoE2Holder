//! Price Check tab (port of `UI/PriceCheckView.swift`).

use std::collections::HashSet;

use dioxus::prelude::*;
use poe2holder_core::{ItemParser, ParsedItem, Rarity};

use crate::backend::{
    AppState, BackendHandle, BaseStatFilters, Poe2ScoutPricePoint, PriceCheckPayload, PriceSummary,
};
use crate::commerce::PriceSummaryView;
use crate::controls::{ButtonKind, PoButton};
use crate::icons::{Icon, Icons};
use crate::item_kit::{
    rarity_color, requires_mod_selection, relevant_base_stat_indices, BaseStatFilter,
    BaseStatFiltersExt, BaseStatsEditorView, ItemCardView, ModsListView, PoEmptyState,
    PoErrorBanner,
};
use crate::primitives::PoActivity;
use crate::screens::SETTINGS_LEAGUE;

/// Every piece of Price Check state, grouped so handlers can copy one handle set.
#[derive(Clone, Copy)]
struct PriceCheckState {
    league: Signal<String>,
    parsed_item: Signal<Option<ParsedItem>>,
    enabled_mod_indices: Signal<HashSet<usize>>,
    base_stat_filters: Signal<Vec<BaseStatFilter>>,
    price_summary: Signal<Option<PriceSummary>>,
    is_loading: Signal<bool>,
    error: Signal<Option<String>>,
    search_generation: Signal<u64>,
    history: Signal<Vec<Poe2ScoutPricePoint>>,
    history_currency: Signal<String>,
}

impl PriceCheckState {
    /// Drop results and ignore any in-flight search after an input or league change.
    fn invalidate(self) {
        let PriceCheckState {
            mut search_generation,
            mut is_loading,
            mut price_summary,
            mut error,
            mut history,
            ..
        } = self;
        search_generation.set(search_generation() + 1);
        is_loading.set(false);
        price_summary.set(None);
        error.set(None);
        history.set(Vec::new());
    }

    fn clear(self) {
        let PriceCheckState {
            mut search_generation,
            mut is_loading,
            mut parsed_item,
            mut enabled_mod_indices,
            mut base_stat_filters,
            mut price_summary,
            mut error,
            mut history,
            ..
        } = self;
        search_generation.set(search_generation() + 1);
        is_loading.set(false);
        parsed_item.set(None);
        enabled_mod_indices.set(HashSet::new());
        base_stat_filters.set(BaseStatFilter::hydrated(None));
        price_summary.set(None);
        error.set(None);
        history.set(Vec::new());
    }

    fn paste(self, backend: &BackendHandle, show_errors: bool) {
        let backend = backend.clone();
        spawn(async move {
            let PriceCheckState {
                mut parsed_item,
                mut enabled_mod_indices,
                mut base_stat_filters,
                mut price_summary,
                mut is_loading,
                mut error,
                mut search_generation,
                mut history,
                ..
            } = self;
            let text = backend.0.read_clipboard_text().await.unwrap_or_default();
            if text.trim().is_empty() {
                if show_errors {
                    error.set(Some(
                        "Clipboard is empty. Copy an item in-game first.".to_string(),
                    ));
                }
                return;
            }
            let Some(item) = ItemParser::parse(&text) else {
                if show_errors {
                    error.set(Some(
                        "Clipboard does not contain a valid PoE2 item.".to_string(),
                    ));
                }
                return;
            };
            search_generation.set(search_generation() + 1);
            is_loading.set(false);
            enabled_mod_indices.set((0..item.all_mods().len()).collect());
            base_stat_filters.set(BaseStatFilter::hydrated(Some(&item)));
            parsed_item.set(Some(item));
            price_summary.set(None);
            error.set(None);
            history.set(Vec::new());
        });
    }

    fn toggle_mod(self, index: usize) {
        let mut signal = self.enabled_mod_indices;
        let mut enabled = signal();
        if !enabled.remove(&index) {
            enabled.insert(index);
        }
        signal.set(enabled);
        self.invalidate();
    }

    fn set_all_mods(self, enabled: bool) {
        let parsed_item = self.parsed_item;
        let mut enabled_mod_indices = self.enabled_mod_indices;
        let Some(item) = parsed_item() else {
            return;
        };
        enabled_mod_indices.set(if enabled {
            (0..item.all_mods().len()).collect()
        } else {
            HashSet::new()
        });
        self.invalidate();
    }

    fn run_search(self, backend: &BackendHandle) {
        let PriceCheckState {
            league,
            parsed_item,
            enabled_mod_indices,
            base_stat_filters,
            mut price_summary,
            mut is_loading,
            mut error,
            mut search_generation,
            mut history,
            mut history_currency,
        } = self;
        let Some(item) = parsed_item() else {
            return;
        };
        let league = league();
        let mut indices: Vec<usize> = enabled_mod_indices().into_iter().collect();
        indices.sort_unstable();
        let base_stats = BaseStatFilters::from_rows(&base_stat_filters());

        let generation = search_generation() + 1;
        search_generation.set(generation);
        is_loading.set(true);
        error.set(None);
        price_summary.set(None);
        history.set(Vec::new());

        let payload = PriceCheckPayload {
            item: item.clone(),
            selected_mod_indices: Some(indices),
            base_stats,
            league,
        };
        let backend = backend.clone();
        spawn(async move {
            let result = backend.0.price_check(payload).await;

            // Drop stale responses: a newer request or an input/league change bumped the generation.
            if generation != search_generation() {
                return;
            }
            match result {
                Ok(summary) => {
                    let history_item = summary.source_item.clone().unwrap_or(item);
                    let want_history =
                        matches!(history_item.rarity, Rarity::Unique | Rarity::Currency);
                    let points = if want_history {
                        backend
                            .0
                            .scout_price_history(&history_item, &summary.league, "divine")
                            .await
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    if generation != search_generation() {
                        return;
                    }
                    if want_history {
                        history_currency.set("Divine Orb".to_string());
                    }
                    history.set(points);
                    price_summary.set(Some(summary));
                    is_loading.set(false);
                }
                Err(message) => {
                    error.set(Some(message));
                    is_loading.set(false);
                }
            }
        });
    }
}

/// Price Check tab: rarity capsule + Clear/Paste, item card, base-stat editor, mod toggles,
/// search button and result summary.
#[component]
pub fn PriceCheckTab(#[props(default)] backend: BackendHandle) -> Element {
    let mut app_state = use_signal(AppState::default);
    let mut league = use_signal(|| "Standard".to_string());
    {
        let initialized = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            let backend = backend.clone();
            spawn(async move {
                let state = backend.0.app_state().await;
                if !state.league.is_empty() {
                    league.set(state.league.clone());
                }
                app_state.set(state);
            });
        });
    }
    let parsed_item = use_signal(|| None::<ParsedItem>);
    let enabled_mod_indices = use_signal(HashSet::new);
    let base_stat_filters = use_signal(|| BaseStatFilter::hydrated(None));
    let price_summary = use_signal(|| None::<PriceSummary>);
    let is_loading = use_signal(|| false);
    let error = use_signal(|| None::<String>);
    let search_generation = use_signal(|| 0u64);
    let history = use_signal(Vec::<Poe2ScoutPricePoint>::new);
    let history_currency = use_signal(String::new);

    let state = PriceCheckState {
        league,
        parsed_item,
        enabled_mod_indices,
        base_stat_filters,
        price_summary,
        is_loading,
        error,
        search_generation,
        history,
        history_currency,
    };

    use_effect(move || {
        if let Some(next) = SETTINGS_LEAGUE() {
            if next != *state.league.peek() {
                let mut league_signal = state.league;
                league_signal.set(next);
                state.invalidate();
            }
        }
    });

    {
        // One-shot: reactive effects re-run when signals read inside change, and `paste`
        // writes `search_generation` after reading it, so guard the initial clipboard read.
        let initialized = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            state.paste(&backend, false);
        });
    }

    let item = parsed_item();
    let loading = is_loading();
    let error_message = error();
    let summary = price_summary();

    let backend_paste = backend.clone();
    let on_paste = move |_| state.paste(&backend_paste, true);
    let on_clear = move |_| state.clear();
    let on_base_change = move |(index, min, max): (usize, String, String)| {
        let mut signal = state.base_stat_filters;
        let mut filters = signal();
        if let Some(row) = filters.get_mut(index) {
            row.min = min;
            row.max = max;
        }
        signal.set(filters);
        state.invalidate();
    };
    let on_toggle_mod = move |index: usize| state.toggle_mod(index);
    let on_set_all_mods = move |enabled: bool| state.set_all_mods(enabled);
    let backend_search = backend.clone();
    let on_search = move |_| state.run_search(&backend_search);

    let capsule: Element = match item.as_ref() {
        Some(item) => {
            let ink = rarity_color(item.rarity);
            let label = item.rarity.as_str();
            rsx! {
                span { class: "rarity-capsule", style: "--rarity-ink: {ink};", "{label}" }
            }
        }
        None => rsx! {},
    };

    let can_search = match &item {
        Some(item) => !requires_mod_selection(item) || !enabled_mod_indices().is_empty(),
        None => false,
    };

    let body: Element = match item {
        Some(item) => {
            let base_indices = relevant_base_stat_indices(Some(&item));
            let base_editor: Element = if base_indices.is_empty() {
                rsx! {}
            } else {
                rsx! {
                    BaseStatsEditorView {
                        filters: base_stat_filters(),
                        indices: base_indices,
                        on_change: on_base_change,
                    }
                }
            };
            let mods_list: Element =
                if requires_mod_selection(&item) && !item.all_mods().is_empty() {
                    rsx! {
                        ModsListView {
                            item: item.clone(),
                            enabled_indices: enabled_mod_indices(),
                            on_toggle: on_toggle_mod,
                            on_set_all: on_set_all_mods,
                        }
                    }
                } else {
                    rsx! {}
                };
            let results: Element = if loading {
                rsx! {
                    div {
                        class: "price-check__loading",
                        role: "status",
                        "aria-live": "polite",
                        PoActivity { class: "po-activity--large" }
                        span {
                            class: "price-check__loading-text",
                            "Searching Path of Exile 2 trade..."
                        }
                    }
                }
            } else if let Some(message) = error_message.clone() {
                rsx! {
                    PoErrorBanner { message }
                }
            } else if let Some(summary) = summary.clone() {
                let backend_trade = backend.clone();
                let backend_copy = backend.clone();
                rsx! {
                    PriceSummaryView {
                        summary,
                        history: history(),
                        history_currency: history_currency(),
                        on_open_trade: move |(target_league, search_id): (String, Option<String>)| {
                            let backend = backend_trade.clone();
                            spawn(async move {
                                backend.0.open_trade_url(target_league, search_id).await;
                            });
                        },
                        on_copy_whisper: move |text: String| {
                            let backend = backend_copy.clone();
                            spawn(async move {
                                backend.0.copy_to_clipboard(text).await;
                            });
                        },
                    }
                }
            } else {
                rsx! {}
            };
            rsx! {
                ItemCardView { item: item.clone() }
                {base_editor}
                {mods_list}
                PoButton {
                    kind: ButtonKind::Primary,
                    class: "price-check__search".to_string(),
                    disabled: loading || !can_search,
                    onclick: on_search,
                    if loading {
                        PoActivity {}
                    } else {
                        Icon { name: Icons::Magnifyingglass, size: 13 }
                    }
                    if loading { "Searching..." } else { "Search Trade" }
                }
                {results}
            }
        }
        None => {
            let err: Element = match error_message {
                Some(message) => rsx! { PoErrorBanner { message } },
                None => rsx! {},
            };
            rsx! {
                {err}
                PoEmptyState {
                    message: "Copy an item in Path of Exile 2, then press Paste".to_string(),
                    hint: format!(
                        "Or press {} over an item in-game",
                        app_state().hotkey.display_string()
                    ),
                    class: "price-check__empty".to_string(),
                }
            }
        }
    };

    rsx! {
        div { class: "screen",
            div { class: "price-check__header",
                span { class: "price-check__spacer" }
                {capsule}
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
                    onclick: on_clear,
                    "Clear"
                }
                PoButton {
                    kind: ButtonKind::Secondary,
                    onclick: on_paste,
                    Icon { name: Icons::DocOnClipboard, size: 13 }
                    "Paste"
                }
            }
            {body}
        }
    }
}
