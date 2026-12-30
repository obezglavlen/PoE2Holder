//! App shell (port of `ContentView.swift` + `AppHeader`): window routing, the 32px header,
//! always-mounted tab/settings layers and backend event wiring (`app:navigate`,
//! `app:open-settings`).

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;

use crate::backend::{AppState, BackendHandle};
use crate::controls::{PoTabs, TabDef};
use crate::item_kit::AccessibilityGuideView;
use crate::screens::panel::{CheckPanel, PriceCheckPanel};
use crate::screens::trade::SELECTED_TAB;
use crate::screens::{CraftTab, ItemInfoTab, LiveSearchTab, OnboardingView, PriceCheckTab, SettingsView, TradeTab, WaystonesTab};

/// Main-window tabs (`AppModel.Tab` ids + labels).
pub const MAIN_TABS: [(&str, &str); 6] = [
    ("priceCheck", "Price check"),
    ("itemInfo", "Item info"),
    ("waystones", "Waystones"),
    ("trade", "Trade"),
    ("liveSearch", "Live search"),
    ("craft", "Craft"),
];

const SETTINGS_SECTIONS: [&str; 5] = ["game", "account", "hotkeys", "cache", "logs"];

// MARK: - Pure shell logic (unit-tested)

/// Which top-level window content a webview window label maps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowRoute {
    Main,
    PanelPrice,
    PanelCheck,
}

/// Route by Tauri window label (`panel-price` / `panel-check`, anything else is the main window).
pub fn route_for_label(label: &str) -> WindowRoute {
    match label {
        "panel-price" => WindowRoute::PanelPrice,
        "panel-check" => WindowRoute::PanelCheck,
        _ => WindowRoute::Main,
    }
}

/// Normalised main-tab id, or `None` when unknown.
pub fn normalize_main_tab(tab: &str) -> Option<&'static str> {
    MAIN_TABS
        .iter()
        .find(|(id, _)| *id == tab)
        .map(|(id, _)| *id)
}

/// Apply a tab id (e.g. from the tab strip or `app:navigate`) to the current selection.
/// Returns `false` and leaves the selection unchanged for unknown ids.
pub fn apply_tab_selection(current: &mut String, tab: &str) -> bool {
    match normalize_main_tab(tab) {
        Some(tab) => {
            *current = tab.to_string();
            true
        }
        None => false,
    }
}

/// Settings section id, falling back to `"game"` for unknown values.
pub fn normalize_settings_section(section: &str) -> &'static str {
    SETTINGS_SECTIONS
        .iter()
        .find(|id| **id == section)
        .copied()
        .unwrap_or("game")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsUiState {
    pub shows_settings: bool,
    pub section: String,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self {
            shows_settings: false,
            section: "game".to_string(),
        }
    }
}

impl SettingsUiState {
    /// Header Settings/Done button: toggle the layer and preserve the last section.
    pub fn toggle(&mut self) {
        self.shows_settings = !self.shows_settings;
    }

    /// Tray / ⌘, `app:open-settings`: show settings on the requested section.
    pub fn open_section(&mut self, section: &str) {
        self.shows_settings = true;
        self.section = normalize_settings_section(section).to_string();
    }

    pub fn set_section(&mut self, section: &str) {
        self.section = normalize_settings_section(section).to_string();
    }
}

/// Root screen for the main window: onboarding until setup is complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootScreen {
    Onboarding,
    Main,
}

pub fn root_screen(state: &AppState) -> RootScreen {
    if state.is_setup_complete {
        RootScreen::Main
    } else {
        RootScreen::Onboarding
    }
}

/// Flip the app state after `complete_onboarding` succeeds.
pub fn mark_setup_complete(state: &mut AppState) {
    state.is_setup_complete = true;
}

/// Panel window entry points for the Tauri window routing.
pub fn panel_price(backend: BackendHandle) -> Element {
    rsx! { PriceCheckPanel { backend } }
}

pub fn panel_check(backend: BackendHandle) -> Element {
    rsx! { CheckPanel { backend } }
}

/// Runs a backend event callback inside the captured Dioxus runtime and scope so `spawn` /
/// signal writes keep working when invoked from a raw JS listener.
pub(crate) fn in_runtime<T>(
    runtime: &Option<(Rc<dioxus::core::Runtime>, dioxus::core::ScopeId)>,
    f: impl FnOnce() -> T,
) -> T {
    match runtime {
        Some((runtime, scope)) => runtime.in_scope(*scope, f),
        None => f(),
    }
}

/// Captures the active Dioxus runtime + scope (call from a component effect/handler).
pub(crate) fn capture_runtime() -> Option<(Rc<dioxus::core::Runtime>, dioxus::core::ScopeId)> {
    dioxus::core::Runtime::try_current().map(|runtime| {
        let scope = runtime.current_scope_id();
        (runtime, scope)
    })
}

// MARK: - Tauri window helpers (label / chrome / panel backdrop)

#[cfg(target_arch = "wasm32")]
fn tauri_window_label() -> Option<String> {
    use wasm_bindgen::JsValue;
    let global = js_sys::global();
    let internals = js_sys::Reflect::get(&global, &JsValue::from_str("__TAURI_INTERNALS__")).ok()?;
    let metadata = js_sys::Reflect::get(&internals, &JsValue::from_str("metadata")).ok()?;
    let window = js_sys::Reflect::get(&metadata, &JsValue::from_str("currentWindow")).ok()?;
    let label = js_sys::Reflect::get(&window, &JsValue::from_str("label")).ok()?;
    label.as_string()
}

/// Current webview window label (`__TAURI_INTERNALS__.metadata`); `"main"` outside Tauri.
pub fn current_window_label() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        tauri_window_label().unwrap_or_else(|| "main".to_string())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        "main".to_string()
    }
}

/// Sets `body[data-window="panel"]` so panel windows show the transparent backdrop.
pub fn mark_panel_window() {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsValue;
        let global = js_sys::global();
        let Ok(document) = js_sys::Reflect::get(&global, &JsValue::from_str("document")) else {
            return;
        };
        let Ok(body) = js_sys::Reflect::get(&document, &JsValue::from_str("body")) else {
            return;
        };
        let Ok(dataset) = js_sys::Reflect::get(&body, &JsValue::from_str("dataset")) else {
            return;
        };
        let _ = js_sys::Reflect::set(
            &dataset,
            &JsValue::from_str("window"),
            &JsValue::from_str("panel"),
        );
    }
}

#[cfg(target_arch = "wasm32")]
fn window_invoke(command: &str) {
    use wasm_bindgen::{JsCast, JsValue};
    let global = js_sys::global();
    let Ok(internals) = js_sys::Reflect::get(&global, &JsValue::from_str("__TAURI_INTERNALS__")) else {
        return;
    };
    let Some(invoke) = js_sys::Reflect::get(&internals, &JsValue::from_str("invoke"))
        .ok()
        .and_then(|value| value.dyn_into::<js_sys::Function>().ok())
    else {
        return;
    };
    let args = js_sys::Object::new();
    if let Some(label) = tauri_window_label() {
        let _ = js_sys::Reflect::set(
            &args,
            &JsValue::from_str("label"),
            &JsValue::from_str(&label),
        );
    }
    let _ = invoke.call2(&internals, &JsValue::from_str(command), &args);
}

fn window_minimize() {
    #[cfg(target_arch = "wasm32")]
    window_invoke("plugin:window|minimize");
}

fn window_close() {
    #[cfg(target_arch = "wasm32")]
    window_invoke("plugin:window|close");
}

// MARK: - Root window

/// Main-window root: loads `app_state`, shows Onboarding until setup is complete, then the
/// shell.
#[component]
pub fn MainWindow(#[props(default)] backend: BackendHandle) -> Element {
    let mut app_state = use_signal(|| None::<AppState>);
    let mut accessibility_granted = use_signal(|| false);

    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            let backend = backend.clone();
            spawn(async move {
                let state = backend.0.app_state().await;
                crate::screens::SETTINGS_LEAGUE
                    .signal()
                    .set(Some(state.league.clone()));
                app_state.set(Some(state));
                let trusted = backend.0.check_accessibility().await;
                accessibility_granted.set(trusted);
            });
        });
    }

    let backend_recheck = backend.clone();
    let on_recheck_accessibility = EventHandler::new(move |_| {
        let backend = backend_recheck.clone();
        spawn(async move {
            let trusted = backend.0.check_accessibility().await;
            accessibility_granted.set(trusted);
        });
    });

    let on_onboarding_complete = move |_| {
        let mut state = app_state;
        if let Some(mut current) = state() {
            mark_setup_complete(&mut current);
            state.set(Some(current));
        }
    };

    if let Some(warning) = app_state().and_then(|state| state.settings_warning) {
        return rsx! {
            div { class: "app-shell",
                div { style: "display: flex; flex-direction: column; gap: 16px; padding: 16px; overflow-wrap: anywhere;",
                    crate::item_kit::PoErrorBanner { message: warning }
                    crate::controls::PoButton {
                        onclick: move |_| {
                            if let Some(state) = app_state.write().as_mut() {
                                state.settings_warning = None;
                            }
                        },
                        "Continue"
                    }
                }
            }
        };
    }

    match app_state() {
        None => rsx! { div { class: "app-shell" } },
        Some(state) => match root_screen(&state) {
            RootScreen::Onboarding => rsx! {
                div { class: "onboarding-host",
                    OnboardingView { backend: backend.clone(), on_complete: on_onboarding_complete }
                }
            },
            RootScreen::Main => rsx! {
                ContentView {
                    backend: backend.clone(),
                    auto_copy_enabled: state.auto_copy_enabled,
                    accessibility_granted: accessibility_granted(),
                    is_windows: state.is_windows,
                    on_recheck_accessibility,
                }
            },
        },
    }
}

// MARK: - App header

/// Draggable title bar with settings and window controls.
#[component]
pub fn AppHeader(shows_settings: bool, on_toggle_settings: EventHandler<()>, backend: BackendHandle) -> Element {
    let settings_label = if shows_settings { "Done" } else { "Settings" };
    let settings_help = if shows_settings { "Close settings" } else { "Settings" };
    rsx! {
        header {
            class: "app-header",
            "data-tauri-drag-region": "true",
            span { class: "app-header__seal", "aria-hidden": "true", "data-tauri-drag-region": "true", "P₂H" }
            span { class: "app-header__title", "data-tauri-drag-region": "true", "PoE2 Holder" }
            span { class: "app-header__spacer", "data-tauri-drag-region": "true" }
            button {
                r#type: "button",
                class: "app-header__button app-header__button--label",
                title: "Support Poe2Holder on Donatello",
                "aria-label": "Donate on Donatello",
                onclick: move |_| {
                    let backend = backend.clone();
                    spawn(async move { backend.0.open_external("https://donatello.to/obezglavlen".to_owned()).await; });
                },
                "Donate"
            }
            button {
                r#type: "button",
                class: "app-header__button app-header__button--label",
                title: "{settings_help}",
                "aria-label": "{settings_help}",
                onclick: move |_| on_toggle_settings.call(()),
                "{settings_label}"
            }
            span { class: "app-header__separator", "aria-hidden": "true" }
            button {
                r#type: "button",
                class: "app-header__button",
                title: "Minimise",
                "aria-label": "Minimise window",
                onclick: move |_| window_minimize(),
                span { class: "app-header__glyph-minimize", "aria-hidden": "true" }
            }
            button {
                r#type: "button",
                class: "app-header__button",
                title: "Close",
                "aria-label": "Close window",
                onclick: move |_| window_close(),
                svg {
                    class: "app-header__glyph-close",
                    width: "9",
                    height: "9",
                    view_box: "0 0 9 9",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1",
                    "aria-hidden": "true",
                    path { d: "M0 0L9 9M9 0L0 9" }
                }
            }
        }
    }
}

// MARK: - Main shell (ContentView)

/// Main shell: header + two always-mounted crossfading layers (main tabs, settings).
#[component]
pub fn ContentView(
    #[props(default)] backend: BackendHandle,
    #[props(default)] auto_copy_enabled: bool,
    #[props(default)] accessibility_granted: bool,
    #[props(default)] is_windows: bool,
    #[props(default)] on_recheck_accessibility: EventHandler<()>,
) -> Element {
    let settings = use_signal(SettingsUiState::default);

    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            let runtime = capture_runtime();
            let navigate_runtime = runtime.clone();
            let navigate: Rc<dyn Fn(String)> = Rc::new(move |tab| {
                in_runtime(&navigate_runtime, || {
                    let mut signal = SELECTED_TAB.signal();
                    let mut current = signal().clone();
                    if apply_tab_selection(&mut current, &tab) {
                        signal.set(current);
                    }
                });
            });
            backend.0.subscribe_navigate(navigate);
            let open_settings: Rc<dyn Fn(String)> = Rc::new(move |section| {
                in_runtime(&runtime, || {
                    let mut settings = settings;
                    let mut next = settings();
                    next.open_section(&section);
                    settings.set(next);
                });
            });
            backend.0.subscribe_open_settings(open_settings);
        });
    }

    let selected = SELECTED_TAB();
    let settings_state = settings();

    let main_tabs: Vec<TabDef> = MAIN_TABS
        .iter()
        .map(|(id, title)| TabDef::new(*id, *title))
        .collect();
    let on_tab_change = move |id: String| {
        let mut signal = SELECTED_TAB.signal();
        let mut current = signal().clone();
        if apply_tab_selection(&mut current, &id) {
            signal.set(current);
        }
    };

    let mut settings_for_toggle = settings;
    let on_toggle_settings = move |_| {
        let mut current = settings_for_toggle();
        current.toggle();
        settings_for_toggle.set(current);
    };
    let mut settings_for_section = settings;
    let on_section_change = move |id: String| {
        let mut current = settings_for_section();
        current.set_section(&id);
        settings_for_section.set(current);
    };

    let backend_guide = backend.clone();
    let on_open_accessibility = move |_| {
        let backend = backend_guide.clone();
        spawn(async move {
            backend.0.open_accessibility_settings().await;
        });
    };

    let main_layer_class = if settings_state.shows_settings {
        "app-layer"
    } else {
        "app-layer app-layer--active"
    };
    let settings_layer_class = if settings_state.shows_settings {
        "app-layer app-layer--active"
    } else {
        "app-layer"
    };

    let page = |id: &'static str| -> String {
        if selected == id {
            "tab-page tab-page--active".to_string()
        } else {
            "tab-page".to_string()
        }
    };
    let aria_hidden = |active: bool| if active { "false" } else { "true" };
    // `inert: bool` serializes false to inert="false", which still makes the element inert.
    // Option emits the attribute only when true and removes it (None) otherwise.
    let inert_attr = |inert: bool| inert.then_some("");

    rsx! {
        div { class: "app-shell",
            AppHeader {
                shows_settings: settings_state.shows_settings,
                on_toggle_settings,
                backend: backend.clone(),
            }
            div { class: "app-shell__body",
                // Main layer: always mounted so tab state survives Settings visits.
                div {
                    class: main_layer_class,
                    "aria-hidden": if settings_state.shows_settings { "true" } else { "false" },
                    inert: inert_attr(settings_state.shows_settings),
                    if auto_copy_enabled && !accessibility_granted {
                        div { class: "app-layer__guide",
                            AccessibilityGuideView {
                                compact: true,
                                on_open_settings: on_open_accessibility,
                                on_recheck: Some(on_recheck_accessibility),
                            }
                        }
                    }
                    if !is_windows {
                        InputMonitoringBanner { backend: backend.clone() }
                    }
                    PoTabs {
                        tabs: main_tabs,
                        selected: selected.clone(),
                        onchange: on_tab_change,
                        height: 40.0,
                        aria_label: "Main sections".to_string(),
                    }
                    div { class: "app-layer__pages",
                        div {
                            id: "tabpanel-priceCheck",
                            class: page("priceCheck"),
                            role: "tabpanel",
                            "aria-labelledby": "po-tab-priceCheck",
                            "aria-hidden": aria_hidden(selected == "priceCheck"),
                            inert: inert_attr(selected != "priceCheck"),
                            PriceCheckTab { backend: backend.clone() }
                        }
                        div {
                            id: "tabpanel-itemInfo",
                            class: page("itemInfo"),
                            role: "tabpanel",
                            "aria-labelledby": "po-tab-itemInfo",
                            "aria-hidden": aria_hidden(selected == "itemInfo"),
                            inert: inert_attr(selected != "itemInfo"),
                            ItemInfoTab { backend: backend.clone() }
                        }
                        div {
                            id: "tabpanel-waystones",
                            class: page("waystones"),
                            role: "tabpanel",
                            "aria-labelledby": "po-tab-waystones",
                            "aria-hidden": aria_hidden(selected == "waystones"),
                            inert: inert_attr(selected != "waystones"),
                            WaystonesTab { backend: backend.clone() }
                        }
                        div {
                            id: "tabpanel-trade",
                            class: page("trade"),
                            role: "tabpanel",
                            "aria-labelledby": "po-tab-trade",
                            "aria-hidden": aria_hidden(selected == "trade"),
                            inert: inert_attr(selected != "trade"),
                            // Reads SELECTED_TAB when `active` is omitted.
                            TradeTab { backend: backend.clone() }
                        }
                        div {
                            id: "tabpanel-liveSearch",
                            class: page("liveSearch"),
                            role: "tabpanel",
                            "aria-labelledby": "po-tab-liveSearch",
                            "aria-hidden": aria_hidden(selected == "liveSearch"),
                            inert: inert_attr(selected != "liveSearch"),
                            LiveSearchTab { backend: backend.clone() }
                        }
                        div {
                            id: "tabpanel-craft",
                            class: page("craft"),
                            role: "tabpanel",
                            "aria-labelledby": "po-tab-craft",
                            "aria-hidden": aria_hidden(selected == "craft"),
                            inert: inert_attr(selected != "craft"),
                            CraftTab { backend: backend.clone() }
                        }
                    }
                }
                // Settings layer: always mounted, crossfaded over the main layer.
                div {
                    class: settings_layer_class,
                    "aria-hidden": if settings_state.shows_settings { "false" } else { "true" },
                    inert: inert_attr(!settings_state.shows_settings),
                    SettingsView {
                        backend: backend.clone(),
                        section: Some(settings_state.section.clone()),
                        on_section_change,
                    }
                }
            }
        }
    }
}

#[component]
fn InputMonitoringBanner(backend: BackendHandle) -> Element {
    let mut granted = use_signal(|| None::<bool>);
    let refresh_backend = backend.clone();
    let refresh = EventHandler::new(move |_: ()| {
        let backend = refresh_backend.clone();
        spawn(async move { granted.set(Some(backend.0.check_input_monitoring().await)); });
    });
    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        use_effect(move || {
            if !initialized.replace(true) { refresh.call(()); }
        });
    }
    let settings_backend = backend.clone();
    if granted() != Some(false) {
        return rsx! {};
    }
    rsx! {
        div { class: "app-layer__guide",
            div { class: "po-error-banner", role: "status",
                span { class: "po-error-banner__label", "Input Monitoring needed" }
                span { class: "po-error-banner__message", "To close overlays with Escape, enable Input Monitoring and Accessibility, then restart PoE2 Holder." }
                div { style: "display: flex; gap: 8px; flex-wrap: wrap;",
                    crate::controls::PoButton {
                        onclick: move |_| {
                            let backend = settings_backend.clone();
                            spawn(async move { backend.0.open_input_monitoring_settings().await; });
                        },
                        "Open Input Monitoring"
                    }
                    crate::controls::PoButton { onclick: move |_| refresh.call(()), "Re-check" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::trade::trade_tab_active;

    #[test]
    fn tab_selection_drives_trade_tab_active() {
        let mut selected = "priceCheck".to_string();
        assert!(!trade_tab_active(None, &selected));

        assert!(apply_tab_selection(&mut selected, "trade"));
        assert_eq!(selected, "trade");
        assert!(trade_tab_active(None, &selected));

        // Unknown ids are ignored; explicit `active` still wins for TradeTab.
        assert!(!apply_tab_selection(&mut selected, "bogus"));
        assert_eq!(selected, "trade");
        assert!(trade_tab_active(Some(true), "priceCheck"));
        assert!(!trade_tab_active(Some(false), "trade"));
    }

    #[test]
    fn settings_section_switch_toggles_layer_and_keeps_section() {
        let mut state = SettingsUiState::default();
        assert!(!state.shows_settings);
        assert_eq!(state.section, "game");

        state.open_section("hotkeys");
        assert!(state.shows_settings);
        assert_eq!(state.section, "hotkeys");

        state.toggle();
        assert!(!state.shows_settings);
        assert_eq!(state.section, "hotkeys");

        state.toggle();
        assert!(state.shows_settings);
        assert_eq!(state.section, "hotkeys");

        state.open_section("game");
        assert!(state.shows_settings);
        assert_eq!(state.section, "game");
        state.open_section("nonsense");
        assert_eq!(state.section, "game");
        state.set_section("logs");
        assert_eq!(state.section, "logs");
    }

    #[test]
    fn panel_kind_to_title_and_window_label_routing() {
        use crate::screens::panel::{check_panel_title, normalize_check_kind};
        assert_eq!(check_panel_title("item"), "Item check");
        assert_eq!(check_panel_title("waystone"), "Waystone check");
        assert_eq!(check_panel_title("other"), "Item check");
        assert_eq!(normalize_check_kind("waystone"), "waystone");
        assert_eq!(normalize_check_kind("item"), "item");
        assert_eq!(normalize_check_kind("priceCheck"), "item");

        assert_eq!(route_for_label("main"), WindowRoute::Main);
        assert_eq!(route_for_label("panel-price"), WindowRoute::PanelPrice);
        assert_eq!(route_for_label("panel-check"), WindowRoute::PanelCheck);
        assert_eq!(route_for_label("other"), WindowRoute::Main);
    }

    #[test]
    fn root_screen_switches_on_setup_complete() {
        let mut state = AppState::default();
        assert!(!state.is_setup_complete);
        assert_eq!(root_screen(&state), RootScreen::Onboarding);

        mark_setup_complete(&mut state);
        assert!(state.is_setup_complete);
        assert_eq!(root_screen(&state), RootScreen::Main);

        state.is_setup_complete = false;
        assert_eq!(root_screen(&state), RootScreen::Onboarding);
    }
}
