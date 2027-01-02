//! Price Check tab (port of `UI/PriceCheckView.swift`).

use dioxus::prelude::*;
use poe2holder_core::{ItemParser, ParsedItem};

use crate::backend::{AppState, BackendHandle, BaseStatFilters, PriceCheckPayload, PriceSummary};
use crate::commerce::{load_price_history, PriceHistory, PriceSummaryView};
use crate::controls::{ButtonKind, PoButton, PoSwitch};
use crate::icons::{Icon, Icons};
use crate::item_card::{
    ItemCard, ItemCardData, ItemCardModToggles, ItemCardStatEditor, PriceModifiers,
};
use crate::item_kit::{
    rarity_color, relevant_base_stat_indices, requires_mod_selection, BaseStatFilter,
    BaseStatFiltersExt, ItemPastePrompt, PoErrorBanner,
};
use crate::primitives::PoActivity;
use crate::screens::SETTINGS_LEAGUE;

/// Every piece of Price Check state, grouped so handlers can copy one handle set.
#[derive(Clone, Copy)]
struct PriceCheckState {
    league: Signal<String>,
    parsed_item: Signal<Option<ParsedItem>>,
    enabled_mod_indices: Signal<PriceModifiers>,
    base_stat_filters: Signal<Vec<BaseStatFilter>>,
    filter_equipment_stats: Signal<bool>,
    filter_by_base: Signal<bool>,
    smart_search: Signal<bool>,
    price_summary: Signal<Option<PriceSummary>>,
    is_loading: Signal<bool>,
    error: Signal<Option<String>>,
    search_generation: Signal<u64>,
    history: Signal<PriceHistory>,
}

fn use_price_check_state() -> PriceCheckState {
    PriceCheckState {
        league: use_signal(|| SETTINGS_LEAGUE().unwrap_or_else(|| "Standard".to_string())),
        parsed_item: use_signal(|| None),
        enabled_mod_indices: use_signal(PriceModifiers::default),
        base_stat_filters: use_signal(|| BaseStatFilter::hydrated(None)),
        filter_equipment_stats: use_signal(|| true),
        filter_by_base: use_signal(|| true),
        smart_search: use_signal(|| true),
        price_summary: use_signal(|| None),
        is_loading: use_signal(|| false),
        error: use_signal(|| None),
        search_generation: use_signal(|| 0),
        history: use_signal(PriceHistory::default),
    }
}

impl PriceCheckState {
    fn set_modifiers(mut self, selection: PriceModifiers) {
        self.enabled_mod_indices.set(selection);
        self.invalidate();
    }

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
        history.set(PriceHistory::Hidden);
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
        enabled_mod_indices.set(PriceModifiers::default());
        base_stat_filters.set(BaseStatFilter::hydrated(None));
        price_summary.set(None);
        error.set(None);
        history.set(PriceHistory::Hidden);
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
            let generation = search_generation() + 1;
            search_generation.set(generation);
            is_loading.set(true);
            let defaults = backend.0.price_modifier_defaults(item.clone()).await;
            if generation != search_generation() {
                return;
            }
            is_loading.set(false);
            enabled_mod_indices.set(defaults);
            base_stat_filters.set(BaseStatFilter::for_price_check(&item));
            parsed_item.set(Some(item));
            price_summary.set(None);
            error.set(None);
            history.set(PriceHistory::Hidden);
        });
    }

    fn run_search(self, backend: &BackendHandle) {
        let PriceCheckState {
            league,
            parsed_item,
            enabled_mod_indices,
            base_stat_filters,
            filter_equipment_stats,
            filter_by_base,
            smart_search,
            mut price_summary,
            mut is_loading,
            mut error,
            mut search_generation,
            mut history,
        } = self;
        let Some(item) = parsed_item() else {
            return;
        };
        let league = league();
        let selection = enabled_mod_indices();
        let mut indices: Vec<usize> = selection.enabled_indices.into_iter().collect();
        indices.sort_unstable();
        let base_stats = if filter_equipment_stats() {
            BaseStatFilters::from_rows(&base_stat_filters())
        } else {
            BaseStatFilters::default()
        };

        let generation = search_generation() + 1;
        search_generation.set(generation);
        is_loading.set(true);
        error.set(None);
        price_summary.set(None);
        history.set(PriceHistory::Hidden);

        let payload = PriceCheckPayload {
            item: item.clone(),
            selected_mod_indices: Some(indices),
            modifier_filters: selection.filters,
            base_stats,
            filter_by_base: filter_by_base(),
            smart_search: smart_search(),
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
                    let league = summary.league.clone();
                    price_summary.set(Some(summary));
                    is_loading.set(false);
                    load_price_history(
                        backend,
                        item,
                        league,
                        history,
                        search_generation,
                        generation,
                    )
                    .await;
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
    let state = use_price_check_state();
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
                app_state.set(state);
            });
        });
    }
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

    let item = (state.parsed_item)();
    let loading = (state.is_loading)();
    let error_message = (state.error)();
    let summary = (state.price_summary)();

    let backend_paste = backend.clone();
    let on_paste = move |_| state.paste(&backend_paste, true);
    let on_clear = move |_| state.clear();
    let on_base_change = EventHandler::new(move |(index, min, max): (usize, String, String)| {
        let mut signal = state.base_stat_filters;
        let mut filters = signal();
        if let Some(row) = filters.get_mut(index) {
            row.min = min;
            row.max = max;
        }
        signal.set(filters);
        state.invalidate();
    });
    let backend_search = backend.clone();
    let on_search = move |_| state.run_search(&backend_search);

    let rarity: Element = match item.as_ref() {
        Some(item) => {
            let ink = rarity_color(item.rarity);
            let label = item.rarity.as_str();
            rsx! {
                span { class: "rarity-label", style: "--rarity-ink: {ink};", "{label}" }
            }
        }
        None => rsx! {},
    };

    let has_item = item.is_some();
    let can_clear = has_item || error_message.is_some();

    let body: Element = match item {
        Some(item) => {
            let base_indices = relevant_base_stat_indices(Some(&item));
            let show_mod_toggles = (requires_mod_selection(&item)
                || item.rarity == poe2holder_core::Rarity::Unique)
                && item.identified
                && !item.all_mods().is_empty();
            let mod_toggles = show_mod_toggles.then(|| {
                ItemCardModToggles::new(
                    &item,
                    (state.enabled_mod_indices)(),
                    summary.as_ref(),
                    EventHandler::new(move |selection| state.set_modifiers(selection)),
                )
            });
            let show_equipment_filter = requires_mod_selection(&item) && !base_indices.is_empty();
            let stat_editor =
                (show_equipment_filter && (state.filter_equipment_stats)()).then(|| {
                    ItemCardStatEditor {
                        filters: (state.base_stat_filters)(),
                        indices: base_indices,
                        on_change: on_base_change,
                    }
                });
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
                        history: (state.history)(),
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
                ItemCard {
                    data: ItemCardData::from_parsed(&item),
                    stat_editor,
                    mod_toggles,
                }
                if show_equipment_filter {
                    PoSwitch {
                        label: "Filter by equipment stats",
                        checked: (state.filter_equipment_stats)(),
                        onchange: move |checked| {
                            let mut signal = state.filter_equipment_stats;
                            signal.set(checked);
                            state.invalidate();
                        },
                    }
                }
                if item.rarity != poe2holder_core::Rarity::Waystone && item.rarity != poe2holder_core::Rarity::Magic && !item.is_tablet() {
                    PoSwitch {
                        label: "Filter by base",
                        checked: (state.filter_by_base)(),
                        onchange: move |checked| {
                            let mut signal = state.filter_by_base;
                            signal.set(checked);
                            state.invalidate();
                        },
                    }
                }
                if requires_mod_selection(&item) && item.rarity != poe2holder_core::Rarity::Waystone && !item.is_tablet() {
                    PoSwitch {
                        label: "Smart search",
                        checked: (state.smart_search)(),
                        onchange: move |checked| {
                            let mut signal = state.smart_search;
                            signal.set(checked);
                            state.invalidate();
                        },
                    }
                }
                PoButton {
                    kind: ButtonKind::Primary,
                    class: "price-check__search".to_string(),
                    disabled: loading,
                    onclick: on_search,
                    if loading {
                        PoActivity {}
                    } else {
                        Icon { name: Icons::Magnifyingglass, size: 16 }
                    }
                    if loading { "Searching..." } else { "Search trade" }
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
                ItemPastePrompt {
                    hotkey: app_state().hotkey,
                    is_windows: app_state().is_windows,
                }
            }
        }
    };

    rsx! {
        div { class: "screen",
            div { class: "price-check__header",
                {rarity}
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
                    disabled: !can_clear,
                    onclick: on_clear,
                    "Clear"
                }
                PoButton {
                    kind: if has_item { ButtonKind::Secondary } else { ButtonKind::Primary },
                    onclick: on_paste,
                    Icon { name: Icons::DocOnClipboard, size: 16 }
                    "Paste"
                }
            }
            {body}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_minimum_clears_estimates_but_keeps_item_ranks() {
        fn app() -> Element {
            let mut state = use_price_check_state();
            let item = ItemParser::parse(
                "Rarity: Rare\nTest\nGold Ring\n--------\n+80 to maximum Life\n+50 to maximum Mana",
            )
            .unwrap();
            let mut selection = PriceModifiers::from_item(&item);
            let ranks = selection.ranks.clone();
            let mut summary = PriceSummary::default();
            summary.modifier_contributions.insert(
                0,
                poe2holder_core::ModifierContribution {
                    with_median: 10.0,
                    without_median: 5.0,
                    with_count: 3,
                    without_count: 3,
                },
            );
            state.price_summary.set(Some(summary));
            let previous = (state.search_generation)();
            selection.filters.minimums.insert(0, Some(65.0));
            state.set_modifiers(selection);
            assert!(state.price_summary.peek().is_none());
            assert_eq!(state.enabled_mod_indices.peek().ranks, ranks);
            assert_ne!((state.search_generation)(), previous);
            rsx! {}
        }
        VirtualDom::new(app).rebuild_in_place();
    }
}
