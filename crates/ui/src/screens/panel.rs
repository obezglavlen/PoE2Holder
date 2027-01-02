//! Floating panels (port of `UI/FloatingPanel.swift`): the Price Check (`panel-price`) and
//! Item / Waystone Check (`panel-check`) window contents.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use poe2holder_core::{ParsedItem, WaystoneAnalyzer};

use crate::backend::{
    BackendHandle, BaseStatFilters, PanelCheckShowPayload, PanelShowPayload, PriceCheckPayload,
    PriceSummary,
};
use crate::commerce::{load_price_history, PriceHistory, PriceSummaryView};
use crate::controls::{ButtonKind, PoButton, PoSwitch};
use crate::icons::{Icon, Icons};
use crate::item_card::{
    ItemCard, ItemCardData, ItemCardModToggles, ItemCardStatEditor, PriceModifiers,
};
use crate::item_kit::{
    relevant_base_stat_indices, requires_mod_selection, AccessibilityGuideView, BaseStatFilter,
    BaseStatFiltersExt, ItemDetailsCard, PoEmptyState, PoErrorBanner,
};
use crate::primitives::PoActivity;
use crate::screens::waystones::WaystoneDetailView;
use crate::shell::{capture_runtime, in_runtime, mark_panel_window};

/// Title for the Item / Waystone Check panel header (`CheckKind.title`).
pub fn check_panel_title(kind: &str) -> &'static str {
    match normalize_check_kind(kind) {
        "waystone" => "Waystone check",
        _ => "Item check",
    }
}

/// Normalised check kind: anything other than `"waystone"` is the item panel.
pub fn normalize_check_kind(kind: &str) -> &'static str {
    if kind == "waystone" {
        "waystone"
    } else {
        "item"
    }
}

// MARK: - Price Check panel

#[derive(Clone, Copy)]
struct PricePanelState {
    item: Signal<Option<ParsedItem>>,
    summary: Signal<Option<PriceSummary>>,
    loading: Signal<bool>,
    error: Signal<Option<String>>,
    enabled_mods: Signal<PriceModifiers>,
    base_stats: Signal<Vec<BaseStatFilter>>,
    filter_equipment_stats: Signal<bool>,
    filter_by_base: Signal<bool>,
    smart_search: Signal<bool>,
    needs_accessibility: Signal<bool>,
    league: Signal<String>,
    history: Signal<PriceHistory>,
    generation: Signal<u64>,
}

fn use_price_panel_state() -> PricePanelState {
    PricePanelState {
        item: use_signal(|| None),
        summary: use_signal(|| None),
        loading: use_signal(|| false),
        error: use_signal(|| None),
        enabled_mods: use_signal(PriceModifiers::default),
        base_stats: use_signal(|| BaseStatFilter::hydrated(None)),
        filter_equipment_stats: use_signal(|| true),
        filter_by_base: use_signal(|| true),
        smart_search: use_signal(|| true),
        needs_accessibility: use_signal(|| false),
        league: use_signal(|| "Standard".to_string()),
        history: use_signal(PriceHistory::default),
        generation: use_signal(|| 0),
    }
}

impl PricePanelState {
    /// Drop results and ignore any in-flight search after an input / league / payload change.
    fn invalidate(mut self) {
        let mut generation = self.generation;
        let next = generation() + 1;
        generation.set(next);
        self.loading.set(false);
        self.summary.set(None);
        self.error.set(None);
        self.history.set(PriceHistory::Hidden);
    }

    fn reset(mut self) {
        self.invalidate();
        self.item.set(None);
        self.enabled_mods.set(PriceModifiers::default());
        self.base_stats.set(BaseStatFilter::hydrated(None));
        self.needs_accessibility.set(false);
    }

    fn apply_payload(mut self, backend: BackendHandle, payload: PanelShowPayload) {
        let PanelShowPayload {
            item,
            error,
            needs_accessibility_permission,
            auto_search,
            league,
            ..
        } = payload;
        self.invalidate();
        self.item.set(item.clone());
        self.enabled_mods.set(
            item.as_ref()
                .map(PriceModifiers::from_item)
                .unwrap_or_default(),
        );
        self.base_stats.set(
            item.as_ref()
                .map(BaseStatFilter::for_price_check)
                .unwrap_or_else(|| BaseStatFilter::hydrated(None)),
        );
        self.needs_accessibility.set(needs_accessibility_permission);
        self.league.set(league.clone());
        self.error.set(error.clone());
        if let Some(item) = item {
            if error.is_some() || needs_accessibility_permission {
                return;
            }
            let generation = (self.generation)();
            self.loading.set(true);
            spawn(async move {
                let defaults = backend.0.price_modifier_defaults(item).await;
                if generation != (self.generation)() {
                    return;
                }
                self.enabled_mods.set(defaults);
                self.loading.set(false);
                if auto_search {
                    self.run_search(backend);
                }
            });
        }
    }

    fn run_search(self, backend: BackendHandle) {
        if *self.loading.peek() || self.item.peek().is_none() {
            return;
        }
        let Some(item) = (self.item)() else {
            return;
        };
        let mut generation = self.generation;
        let next = generation() + 1;
        generation.set(next);
        let mut loading = self.loading;
        loading.set(true);
        let mut error = self.error;
        error.set(None);
        let mut summary = self.summary;
        summary.set(None);
        let mut history = self.history;
        history.set(PriceHistory::Hidden);
        let selection = (self.enabled_mods)();
        let mut indices: Vec<usize> = selection.enabled_indices.into_iter().collect();
        indices.sort_unstable();
        let payload = PriceCheckPayload {
            item: item.clone(),
            selected_mod_indices: Some(indices),
            modifier_filters: selection.filters,
            base_stats: self.equipment_filters(),
            filter_by_base: (self.filter_by_base)(),
            smart_search: (self.smart_search)(),
            league: (self.league)(),
        };
        let backend = backend.clone();
        spawn(async move {
            let result = backend.0.price_check(payload).await;
            // Drop stale responses: a newer request or an input/league change bumped the generation.
            if next != generation() {
                return;
            }
            match result {
                Ok(value) => {
                    let league = value.league.clone();
                    summary.set(Some(value));
                    loading.set(false);
                    load_price_history(backend, item, league, history, generation, next).await;
                }
                Err(message) => {
                    error.set(Some(message));
                    loading.set(false);
                }
            }
        });
    }

    fn set_base_stat(self, index: usize, min: String, max: String) {
        let mut signal = self.base_stats;
        let mut rows = signal();
        if let Some(row) = rows.get_mut(index) {
            row.min = min;
            row.max = max;
        }
        signal.set(rows);
        self.invalidate();
    }

    fn equipment_filters(self) -> BaseStatFilters {
        equipment_filters(&(self.base_stats)(), (self.filter_equipment_stats)())
    }

    fn set_filter_equipment_stats(self, enabled: bool) {
        let mut signal = self.filter_equipment_stats;
        signal.set(enabled);
        self.invalidate();
    }

    fn recheck_accessibility(self, backend: BackendHandle) {
        let mut needs_accessibility = self.needs_accessibility;
        spawn(async move {
            if backend.0.check_accessibility().await {
                needs_accessibility.set(false);
            }
        });
    }
}

fn equipment_filters(rows: &[BaseStatFilter], enabled: bool) -> BaseStatFilters {
    if enabled {
        BaseStatFilters::from_rows(rows)
    } else {
        BaseStatFilters::default()
    }
}

#[cfg(test)]
mod price_panel_tests {
    use super::*;

    #[test]
    fn equipment_edits_invalidate_contributions_and_pending_results() {
        fn app() -> Element {
            let mut state = use_price_panel_state();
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
            state.summary.set(Some(summary));
            let previous = (state.generation)();
            state.set_base_stat(3, "100".into(), String::new());
            assert!(state.summary.peek().is_none());
            assert_ne!((state.generation)(), previous);
            rsx! {}
        }
        VirtualDom::new(app).rebuild_in_place();
    }

    #[test]
    fn equipment_filter_switch_preserves_values_when_reenabled() {
        let mut rows = BaseStatFilter::hydrated(None);
        rows[3].min = "100".into();
        rows[3].max = "200".into();
        assert!(equipment_filters(&rows, false).is_empty());
        let restored = equipment_filters(&rows, true);
        let armour = restored.ar.unwrap();
        assert_eq!(armour.min, Some(100.0));
        assert_eq!(armour.max, Some(200.0));
    }
}

/// Price Check floating panel (`panel-price` window content).
#[component]
pub fn PriceCheckPanel(#[props(default)] backend: BackendHandle) -> Element {
    use_effect(move || mark_panel_window());

    let state = use_price_panel_state();

    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            let runtime = capture_runtime();
            let callback_backend = backend.clone();
            let callback: Rc<dyn Fn(PanelShowPayload)> = Rc::new(move |payload| {
                in_runtime(&runtime, || {
                    state.apply_payload(callback_backend.clone(), payload);
                });
            });
            let initial_generation = *state.generation.peek();
            backend.0.subscribe_panel_show(callback);
            let backend_current = backend.clone();
            spawn(async move {
                if let Some(value) = backend_current
                    .0
                    .panel_current("panel-price".to_string())
                    .await
                {
                    if *state.generation.peek() != initial_generation {
                        return;
                    }
                    if let Ok(payload) = serde_json::from_value::<PanelShowPayload>(value) {
                        state.apply_payload(backend_current.clone(), payload);
                    }
                }
            });
        });
    }

    let item_value = (state.item)();
    let loading = (state.loading)();
    let error_message = (state.error)();
    let summary = (state.summary)();
    let needs = (state.needs_accessibility)();

    let backend_paste = backend.clone();
    let on_paste = move |_| {
        let backend = backend_paste.clone();
        spawn(async move {
            backend.0.panel_paste("priceCheck".to_string()).await;
        });
    };
    let backend_close = backend.clone();
    let on_close = move |_| {
        state.reset();
        let backend = backend_close.clone();
        spawn(async move {
            backend.0.panel_hide().await;
        });
    };
    let mut content: Vec<Element> = Vec::new();

    if needs {
        let backend_open = backend.clone();
        let on_open_settings = move |_| {
            let backend = backend_open.clone();
            spawn(async move {
                backend.0.open_accessibility_settings().await;
            });
        };
        let backend_recheck = backend.clone();
        let on_recheck = EventHandler::new(move |_| state.recheck_accessibility(backend_recheck.clone()));
        content.push(rsx! {
            AccessibilityGuideView {
                compact: false,
                on_open_settings,
                on_recheck: Some(on_recheck),
            }
        });
    }

    if let Some(item) = item_value.clone() {
        let show_mod_toggles = (requires_mod_selection(&item)
            || item.rarity == poe2holder_core::Rarity::Unique)
            && item.identified
            && !item.all_mods().is_empty();
        let mod_toggles = show_mod_toggles.then(|| {
            ItemCardModToggles::new(
                &item,
                (state.enabled_mods)(),
                summary.as_ref(),
                EventHandler::new(move |selection| {
                    let mut signal = state.enabled_mods;
                    signal.set(selection);
                    state.invalidate();
                }),
            )
        });
        let stat_indices = relevant_base_stat_indices(Some(&item));
        let show_equipment_filter = requires_mod_selection(&item) && !stat_indices.is_empty();
        let filter_equipment_stats = (state.filter_equipment_stats)();
        let stat_editor = (show_equipment_filter && filter_equipment_stats).then(|| ItemCardStatEditor {
            filters: (state.base_stats)(),
            indices: stat_indices,
            on_change: EventHandler::new(move |(index, min, max): (usize, String, String)| {
                state.set_base_stat(index, min, max);
            }),
        });
        content.push(rsx! {
            ItemCard {
                data: ItemCardData::from_parsed(&item),
                stat_editor,
                mod_toggles,
            }
        });
        if show_equipment_filter {
            content.push(rsx! {
                PoSwitch {
                    label: "Filter by equipment stats",
                    checked: filter_equipment_stats,
                    onchange: move |checked| state.set_filter_equipment_stats(checked),
                }
            });
        }
        if item.rarity != poe2holder_core::Rarity::Waystone
            && item.rarity != poe2holder_core::Rarity::Magic
            && !item.is_tablet()
        {
            content.push(rsx! {
                PoSwitch {
                    label: "Filter by base",
                    checked: (state.filter_by_base)(),
                    onchange: move |checked| {
                        let mut signal = state.filter_by_base;
                        signal.set(checked);
                        state.invalidate();
                    },
                }
            });
        }
        if requires_mod_selection(&item)
            && item.rarity != poe2holder_core::Rarity::Waystone
            && !item.is_tablet()
        {
            content.push(rsx! {
                PoSwitch {
                    label: "Smart search",
                    checked: (state.smart_search)(),
                    onchange: move |checked| {
                        let mut signal = state.smart_search;
                        signal.set(checked);
                        state.invalidate();
                    },
                }
            });
        }
        let backend_search = backend.clone();
        content.push(rsx! {
            PoButton {
                kind: ButtonKind::Primary,
                class: "panel-search".to_string(),
                disabled: loading,
                onclick: move |_| state.run_search(backend_search.clone()),
                if loading {
                    PoActivity {}
                } else {
                    Icon { name: Icons::Magnifyingglass, size: 16 }
                }
                if loading { "Searching..." } else { "Search trade" }
            }
        });
    }

    if loading {
        content.push(rsx! {
            div { class: "panel-loading", role: "status", "aria-live": "polite",
                PoActivity { class: "po-activity--large".to_string() }
                span { class: "panel-loading__text", "Searching trade..." }
            }
        });
    } else if let Some(message) = error_message.clone() {
        content.push(rsx! { PoErrorBanner { message } });
    } else if let Some(summary) = summary.clone() {
        let backend_trade = backend.clone();
        let backend_copy = backend.clone();
        let backend_live = backend.clone();
        let trade_query = summary.trade_query.clone();
        let on_add_to_live_search = EventHandler::new(move |_| {
            let Some(item) = (state.item)() else {
                return;
            };
            let league = (state.league)();
            let backend = backend_live.clone();
            if let Some(query) = trade_query.clone() {
                spawn(async move {
                    let stats = backend
                        .0
                        .trade_metadata()
                        .await
                        .map(|m| m.stats)
                        .unwrap_or_default();
                    let mut config =
                        crate::trade_query_editor::trade_search_config_from_query(&query, &stats);
                    config.league = league;
                    config.rarity = item.rarity;
                    if config.name_input.is_empty() {
                        config.name_input = item.base_type.clone();
                    }
                    backend.0.live_search_add_trade(config).await;
                });
                return;
            }
            let mut indices: Vec<usize> =
                (state.enabled_mods)().enabled_indices.into_iter().collect();
            indices.sort_unstable();
            let base_stats = state.equipment_filters();
            spawn(async move {
                backend
                    .0
                    .live_search_add_item(item, indices, base_stats, league)
                    .await;
            });
        });
        let on_copy_whisper = EventHandler::new(move |text: String| {
            let backend = backend_copy.clone();
            spawn(async move {
                backend.0.copy_to_clipboard(text).await;
            });
        });
        content.push(rsx! {
            PriceSummaryView {
                summary,
                compact: true,
                history: (state.history)(),
                on_open_trade: move |(target_league, search_id): (String, Option<String>)| {
                    let backend = backend_trade.clone();
                    spawn(async move {
                        backend.0.open_trade_url(target_league, search_id).await;
                    });
                },
                on_add_to_live_search: Some(on_add_to_live_search),
                on_copy_whisper: Some(on_copy_whisper),
            }
        });
    }

    if item_value.is_none() && !loading && error_message.is_none() && !needs {
        content.push(rsx! {
            PoEmptyState {
                message: "Copy an item in game, then select Paste".to_string(),
                class: "panel-empty".to_string(),
            }
        });
    }

    rsx! {
        div { class: "floating-panel", role: "dialog", "aria-labelledby": "panel-title",
            div { class: "panel-header", "data-tauri-drag-region": "true",
                span { id: "panel-title", class: "panel-header__title", "data-tauri-drag-region": "true", "Price check" }
                span { class: "panel-header__spacer", "data-tauri-drag-region": "true" }
                PoButton {
                    kind: if item_value.is_some() { ButtonKind::Secondary } else { ButtonKind::Primary },
                    compact: true,
                    class: "controller-paste".to_string(),
                    onclick: on_paste,
                    Icon { name: Icons::DocOnClipboard, size: 16 }
                    "Paste"
                }
                button {
                    r#type: "button",
                    class: "panel-header__close",
                    "aria-label": "Close panel",
                    onclick: on_close,
                    Icon { name: Icons::XmarkCircleFill, size: 16 }
                }
            }
            div { class: "panel-body",
                div { class: "panel-content",
                    for node in content {
                        {node}
                    }
                }
            }
        }
    }
}

// MARK: - Item / Waystone Check panel

#[derive(Clone, Copy)]
struct CheckPanelState {
    kind: Signal<String>,
    item: Signal<Option<ParsedItem>>,
    error: Signal<Option<String>>,
    needs_accessibility: Signal<bool>,
}

impl CheckPanelState {
    fn apply_payload(mut self, payload: PanelCheckShowPayload) {
        self.kind
            .set(normalize_check_kind(&payload.kind).to_string());
        self.item.set(payload.item);
        self.error.set(payload.error);
        self.needs_accessibility
            .set(payload.needs_accessibility_permission);
    }

    fn clear(mut self) {
        self.item.set(None);
        self.error.set(None);
        self.needs_accessibility.set(false);
    }
}

/// Item / Waystone Check floating panel (`panel-check` window content).
#[component]
pub fn CheckPanel(#[props(default)] backend: BackendHandle) -> Element {
    use_effect(move || mark_panel_window());

    let state = CheckPanelState {
        kind: use_signal(|| "item".to_string()),
        item: use_signal(|| None::<ParsedItem>),
        error: use_signal(|| None::<String>),
        needs_accessibility: use_signal(|| false),
    };

    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            let runtime = capture_runtime();
            let callback: Rc<dyn Fn(PanelCheckShowPayload)> = Rc::new(move |payload| {
                in_runtime(&runtime, || {
                    state.apply_payload(payload);
                });
            });
            backend.0.subscribe_panel_check_show(callback);
            let backend_current = backend.clone();
            spawn(async move {
                if let Some(value) = backend_current
                    .0
                    .panel_current("panel-check".to_string())
                    .await
                {
                    if let Ok(payload) = serde_json::from_value::<PanelCheckShowPayload>(value) {
                        state.apply_payload(payload);
                    }
                }
            });
        });
    }

    let kind = (state.kind)();
    let item_value = (state.item)();
    let error_message = (state.error)();
    let needs = (state.needs_accessibility)();
    let title = check_panel_title(&kind);

    let backend_paste = backend.clone();
    let paste_kind = kind.clone();
    let on_paste = move |_| {
        let backend = backend_paste.clone();
        let kind = paste_kind.clone();
        spawn(async move {
            backend.0.panel_paste(kind).await;
        });
    };
    let backend_close = backend.clone();
    let on_close = move |_| {
        state.clear();
        let backend = backend_close.clone();
        spawn(async move {
            backend.0.panel_hide().await;
        });
    };

    let mut content: Vec<Element> = Vec::new();

    if needs {
        let backend_open = backend.clone();
        let on_open_settings = move |_| {
            let backend = backend_open.clone();
            spawn(async move {
                backend.0.open_accessibility_settings().await;
            });
        };
        let backend_recheck = backend.clone();
        let mut needs_accessibility = state.needs_accessibility;
        let on_recheck = EventHandler::new(move |_| {
            let backend = backend_recheck.clone();
            spawn(async move {
                if backend.0.check_accessibility().await {
                    needs_accessibility.set(false);
                }
            });
        });
        content.push(rsx! {
            div { class: "panel-section",
                AccessibilityGuideView {
                    compact: false,
                    on_open_settings,
                    on_recheck: Some(on_recheck),
                }
            }
        });
    } else if let Some(message) = error_message.clone() {
        content.push(rsx! {
            div { class: "panel-section",
                PoErrorBanner { message }
            }
        });
    } else if let Some(item) = item_value.clone() {
        if kind == "waystone" {
            if WaystoneAnalyzer::is_waystone(&item) {
                let ws = WaystoneAnalyzer::analyze_item(&item);
                content.push(rsx! {
                    WaystoneDetailView { ws, backend: backend.clone() }
                });
            } else {
                content.push(rsx! {
                    div { class: "panel-section",
                        PoEmptyState {
                            message: "Copy a waystone and try again".to_string(),
                            class: "panel-empty".to_string(),
                        }
                    }
                });
            }
        } else {
            content.push(rsx! {
                div { class: "panel-content",
                    ItemDetailsCard { item: item.clone() }
                }
            });
        }
    } else {
        let message = if kind == "waystone" {
            "Copy a waystone in game, then select Paste"
        } else {
            "Copy an item in game, then select Paste"
        };
        content.push(rsx! {
            div { class: "panel-section",
                PoEmptyState {
                    message: message.to_string(),
                    class: "panel-empty".to_string(),
                }
            }
        });
    }

    rsx! {
        div { class: "floating-panel", role: "dialog", "aria-labelledby": "panel-title",
            div { class: "panel-header", "data-tauri-drag-region": "true",
                span { id: "panel-title", class: "panel-header__title", "data-tauri-drag-region": "true", "{title}" }
                span { class: "panel-header__spacer", "data-tauri-drag-region": "true" }
                PoButton {
                    kind: if item_value.is_some() { ButtonKind::Secondary } else { ButtonKind::Primary },
                    compact: true,
                    class: "controller-paste".to_string(),
                    onclick: on_paste,
                    Icon { name: Icons::DocOnClipboard, size: 16 }
                    "Paste"
                }
                button {
                    r#type: "button",
                    class: "panel-header__close",
                    "aria-label": "Close panel",
                    onclick: on_close,
                    Icon { name: Icons::XmarkCircleFill, size: 16 }
                }
            }
            div { class: "panel-body",
                for node in content {
                    {node}
                }
            }
        }
    }
}
