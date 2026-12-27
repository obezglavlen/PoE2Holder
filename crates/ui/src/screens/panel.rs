//! Floating panels (port of `UI/FloatingPanel.swift`): the Price Check (`panel-price`) and
//! Item / Waystone Check (`panel-check`) window contents.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use poe2holder_core::{ParsedItem, Rarity, WaystoneAnalyzer};

use crate::backend::{
    BackendHandle, BaseStatFilters, PanelCheckShowPayload, PanelShowPayload, Poe2ScoutPricePoint,
    PriceCheckPayload, PriceSummary,
};
use crate::commerce::PriceSummaryView;
use crate::controls::{ButtonKind, PoButton};
use crate::icons::{Icon, Icons};
use crate::item_kit::{
    requires_mod_selection, relevant_base_stat_indices, AccessibilityGuideView, BaseStatFilter,
    BaseStatFiltersExt, BaseStatsEditorView, BaseStatsReadOnlyView, ItemCardView, ItemDetailsCard,
    ModsListView, ModsReadOnlyView, PoEmptyState, PoErrorBanner,
};
use crate::primitives::PoActivity;
use crate::screens::waystones::WaystoneDetailView;
use crate::shell::{capture_runtime, in_runtime, mark_panel_window};

/// Title for the Item / Waystone Check panel header (`CheckKind.title`).
pub fn check_panel_title(kind: &str) -> &'static str {
    match normalize_check_kind(kind) {
        "waystone" => "Waystone Check",
        _ => "Item Check",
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
    enabled_mods: Signal<HashSet<usize>>,
    base_stats: Signal<Vec<BaseStatFilter>>,
    needs_accessibility: Signal<bool>,
    league: Signal<String>,
    history: Signal<Vec<Poe2ScoutPricePoint>>,
    history_currency: Signal<String>,
    generation: Signal<u64>,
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
        self.history.set(Vec::new());
    }

    fn reset(mut self) {
        self.invalidate();
        self.item.set(None);
        self.enabled_mods.set(HashSet::new());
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
        let enabled: HashSet<usize> = item
            .as_ref()
            .map(|item| (0..item.all_mods().len()).collect())
            .unwrap_or_default();
        self.item.set(item.clone());
        self.enabled_mods.set(enabled);
        self.base_stats.set(BaseStatFilter::hydrated(item.as_ref()));
        self.needs_accessibility
            .set(needs_accessibility_permission);
        self.league.set(league.clone());
        self.error.set(error.clone());
        if auto_search
            && error.is_none()
            && !needs_accessibility_permission
            && item.is_some()
        {
            self.run_search(backend);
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
        history.set(Vec::new());
        let mut history_currency = self.history_currency;
        let mut indices: Vec<usize> = (self.enabled_mods)().into_iter().collect();
        indices.sort_unstable();
        let payload = PriceCheckPayload {
            item: item.clone(),
            selected_mod_indices: Some(indices),
            base_stats: BaseStatFilters::from_rows(&(self.base_stats)()),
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
                    let history_item = value.source_item.clone().unwrap_or(item);
                    let want_history =
                        matches!(history_item.rarity, Rarity::Unique | Rarity::Currency);
                    let points = if want_history {
                        backend
                            .0
                            .scout_price_history(&history_item, &value.league, "divine")
                            .await
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    if next != generation() {
                        return;
                    }
                    if want_history {
                        history_currency.set("Divine Orb".to_string());
                    }
                    history.set(points);
                    summary.set(Some(value));
                    loading.set(false);
                }
                Err(message) => {
                    error.set(Some(message));
                    loading.set(false);
                }
            }
        });
    }

    fn toggle_mod(self, index: usize) {
        let mut signal = self.enabled_mods;
        let mut enabled = signal();
        if !enabled.remove(&index) {
            enabled.insert(index);
        }
        signal.set(enabled);
        self.invalidate();
    }

    fn set_all_mods(self, all: bool) {
        let Some(item) = (self.item)() else {
            return;
        };
        let mut signal = self.enabled_mods;
        signal.set(if all {
            (0..item.all_mods().len()).collect()
        } else {
            HashSet::new()
        });
        self.invalidate();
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

    fn recheck_accessibility(self, backend: BackendHandle) {
        let mut needs_accessibility = self.needs_accessibility;
        spawn(async move {
            if backend.0.check_accessibility().await {
                needs_accessibility.set(false);
            }
        });
    }
}

/// Price Check floating panel (`panel-price` window content).
#[component]
pub fn PriceCheckPanel(#[props(default)] backend: BackendHandle) -> Element {
    use_effect(move || mark_panel_window());

    let state = PricePanelState {
        item: use_signal(|| None::<ParsedItem>),
        summary: use_signal(|| None::<PriceSummary>),
        loading: use_signal(|| false),
        error: use_signal(|| None::<String>),
        enabled_mods: use_signal(HashSet::new),
        base_stats: use_signal(|| BaseStatFilter::hydrated(None)),
        needs_accessibility: use_signal(|| false),
        league: use_signal(|| "Standard".to_string()),
        history: use_signal(Vec::<Poe2ScoutPricePoint>::new),
        history_currency: use_signal(String::new),
        generation: use_signal(|| 0u64),
    };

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
            backend.0.subscribe_panel_show(callback);
            let backend_current = backend.clone();
            spawn(async move {
                if let Some(value) = backend_current
                    .0
                    .panel_current("panel-price".to_string())
                    .await
                {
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
        content.push(rsx! { ItemCardView { item: item.clone() } });
        let base_indices = relevant_base_stat_indices(Some(&item));
        if !base_indices.is_empty() {
            let on_base_change = move |(index, min, max): (usize, String, String)| {
                state.set_base_stat(index, min, max);
            };
            content.push(rsx! {
                BaseStatsEditorView {
                    filters: (state.base_stats)(),
                    indices: base_indices,
                    on_change: on_base_change,
                }
            });
        }
        if requires_mod_selection(&item) && !item.all_mods().is_empty() {
            content.push(rsx! {
                ModsListView {
                    item: item.clone(),
                    enabled_indices: (state.enabled_mods)(),
                    on_toggle: move |index| state.toggle_mod(index),
                    on_set_all: move |all| state.set_all_mods(all),
                }
            });
        }
        let can_search = !requires_mod_selection(&item) || !(state.enabled_mods)().is_empty();
        let backend_search = backend.clone();
        content.push(rsx! {
            PoButton {
                kind: ButtonKind::Primary,
                class: "panel-search".to_string(),
                disabled: loading || !can_search,
                onclick: move |_| state.run_search(backend_search.clone()),
                if loading {
                    PoActivity {}
                } else {
                    Icon { name: Icons::Magnifyingglass, size: 13 }
                }
                if loading { "Searching..." } else { "Search Trade" }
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
        let on_add_to_live_search = EventHandler::new(move |_| {
            let Some(item) = (state.item)() else {
                return;
            };
            let mut indices: Vec<usize> = (state.enabled_mods)().into_iter().collect();
            indices.sort_unstable();
            let base_stats = BaseStatFilters::from_rows(&(state.base_stats)());
            let league = (state.league)();
            let backend = backend_live.clone();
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
                history_currency: (state.history_currency)(),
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
                message: "Copy an item in-game, then press Paste".to_string(),
                class: "panel-empty".to_string(),
            }
        });
    }

    rsx! {
        div { class: "floating-panel", role: "dialog", "aria-labelledby": "panel-title",
            div { class: "panel-header", "data-tauri-drag-region": "true",
                span { id: "panel-title", class: "panel-header__title", "data-tauri-drag-region": "true", "Price Check" }
                span { class: "panel-header__spacer", "data-tauri-drag-region": "true" }
                PoButton {
                    kind: ButtonKind::Secondary,
                    compact: true,
                    onclick: on_paste,
                    Icon { name: Icons::DocOnClipboard, size: 12 }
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
                            message: "Not recognized as a Waystone".to_string(),
                            class: "panel-empty".to_string(),
                        }
                    }
                });
            }
        } else {
            let has_base_stats = !relevant_base_stat_indices(Some(&item)).is_empty();
            let has_mods = !item.typed_mods().is_empty();
            content.push(rsx! {
                div { class: "panel-content",
                    ItemCardView { item: item.clone() }
                    if has_base_stats {
                        BaseStatsReadOnlyView { item: item.clone() }
                    }
                    if has_mods {
                        ModsReadOnlyView { item: item.clone() }
                    }
                    ItemDetailsCard { item: item.clone() }
                }
            });
        }
    } else {
        let message = if kind == "waystone" {
            "Copy a Waystone in-game, then press Paste"
        } else {
            "Copy an item in-game, then press Paste"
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
                    kind: ButtonKind::Secondary,
                    compact: true,
                    onclick: on_paste,
                    Icon { name: Icons::DocOnClipboard, size: 12 }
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
