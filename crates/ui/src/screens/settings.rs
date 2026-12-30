//! Settings screen (port of `UI/SettingsView.swift`): five section tabs switched by the
//! settings `PoTabs` strip — Game, Account, Hotkeys, Cache, Logs.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;

use crate::backend::{BackendHandle, DiscoveryResult, HotkeySettings};
use crate::commerce::LeaguePicker;
use crate::controls::{ButtonKind, PoButton, PoModal, PoSelect, PoTabs, TabDef};
use crate::icons::{Icon, Icons};
use crate::primitives::{PoActivity, SectionRule};
use crate::screens::SETTINGS_LEAGUE;

const INVALID_FOLDER: &str = "Invalid game folder. Must contain PoE2 executables.";
const CACHE_DIR: &str = "~/Library/Application Support/Poe2Holder/cache/";
const CACHE_RULES: &str = "Cache durations are automatic:\n• Trade data: 24 hours\n• Price checks: 5 minutes\n• Currency rates: 15 minutes\n• Empty results: 2 minutes";
const MAX_LOG_CHARS: usize = 200_000;

/// Swift `NSEvent.ModifierFlags` bitmasks used by `set_hotkey` and `HotkeySettings`.
const MOD_OPTION: i64 = 1_048_576;
const MOD_CONTROL: i64 = 524_288;
const MOD_COMMAND: i64 = 262_144;
const MOD_SHIFT: i64 = 131_072;

/// `HotkeyEditor.currentSettings`: modifier flags → `HotkeySettings`.
fn build_hotkey(
    key: &str,
    option: bool,
    control: bool,
    command: bool,
    shift: bool,
) -> HotkeySettings {
    let mut modifiers = 0;
    if option {
        modifiers |= MOD_OPTION;
    }
    if control {
        modifiers |= MOD_CONTROL;
    }
    if command {
        modifiers |= MOD_COMMAND;
    }
    if shift {
        modifiers |= MOD_SHIFT;
    }
    HotkeySettings {
        key: key.to_string(),
        modifiers,
    }
}

/// `HotkeyEditor.availableKeys`: A–Z then 1–9 then 0.
fn available_keys() -> Vec<String> {
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ1234567890"
        .chars()
        .map(|c| c.to_string())
        .collect()
}

/// `CacheSettingsView.refreshSize`: `%.1f MB` above 1 MiB, `%.1f KB` above 1 KiB, else bytes.
fn format_cache_size(bytes: u64) -> String {
    if bytes > 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes > 1_024 {
        format!("{:.1} KB", bytes as f64 / 1_024.0)
    } else {
        format!("{bytes} B")
    }
}

/// `LogViewerView.refresh`: keep the last 200 000 characters. `read_log` already caps the
/// text, so reaching the cap is also treated as truncated.
fn log_view(raw: &str) -> (String, bool) {
    let count = raw.chars().count();
    if count > MAX_LOG_CHARS {
        (raw.chars().skip(count - MAX_LOG_CHARS).collect(), true)
    } else {
        (raw.to_string(), count >= MAX_LOG_CHARS)
    }
}

fn log_truncation_note(log_text: &str, truncated: bool) -> Option<String> {
    truncated.then(|| format!("(showing last {} characters)", log_text.chars().count()))
}

fn path_basename(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
}

// MARK: - Settings container

const SETTINGS_STYLE: &str = r#"
.settings {
  --font-mono: ui-monospace, "SF Mono", SFMono-Regular, Menlo, Monaco, monospace;
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  background: var(--background);
}
.settings__body {
  position: relative;
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  scrollbar-width: thin;
}
/* The clear-cache confirmation lives inside the settings body, below the tab strip. */
.settings__body .po-modal {
  position: absolute;
}
.settings__tabpanel {
  display: flex;
  flex-direction: column;
  min-height: 100%;
}
.settings__section {
  display: flex;
  flex-direction: column;
  gap: 16px;
  padding: 16px;
}
.settings__panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px;
}
.settings__panel--tight {
  gap: 12px;
}
.settings__panel-title {
  color: var(--text-primary);
  font-family: var(--font-serif);
  font-size: 16px;
  font-weight: 600;
}
.settings__path-well {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 12px;
}
.settings__path-icon {
  flex: none;
  color: var(--success);
}
.settings__warning-icon {
  flex: none;
  color: var(--warning);
}
.settings__path-text {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}
.settings__path-title {
  color: var(--text-primary);
  font-family: var(--font-sans);
  font-size: 14px;
  font-weight: 500;
}
.settings__path-value {
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
  overflow-wrap: anywhere;
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 13px;
}
.settings__path-log {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text-muted);
  font-family: var(--font-sans);
  font-size: 13px;
}
.settings__path-empty {
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 14px;
}
.settings__actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.settings__scanning {
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 13px;
}
.settings__scanning-spinner {
  width: 8px;
  height: 8px;
}
.settings__result {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  box-sizing: border-box;
  width: 100%;
  padding: 8px;
  border: 1px solid var(--border-subtle);
  border-radius: 4px;
  background: var(--well);
  text-align: left;
  cursor: pointer;
  transition:
    background-color 90ms ease-out,
    border-color 90ms ease-out;
}
.settings__result:hover {
  border-color: var(--border);
}
.settings__result--selected {
  border-color: var(--accent);
  background: var(--surface-high);
}
.settings__result-text {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}
.settings__result-title {
  color: var(--text-primary);
  font-family: var(--font-sans);
  font-size: 13px;
}
.settings__result-path {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 13px;
}
.settings__result-check {
  flex: none;
  color: var(--accent);
}
.settings__error {
  color: var(--corrupted);
  font-family: var(--font-sans);
  font-size: 13px;
  line-height: 1.35;
  overflow-wrap: anywhere;
}
.settings__league-row {
  display: flex;
  align-items: center;
  gap: 8px;
}
.settings__league-label {
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 14px;
}
.settings__league-field {
  width: 160px;
  flex: none;
}
.settings__description {
  margin: 0;
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 13px;
  line-height: 1.4;
}
.settings__secure {
  flex: none;
}
.settings__secure-input {
  -webkit-text-security: disc;
}
.settings__saved {
  color: var(--success);
  font-family: var(--font-sans);
  font-size: 13px;
}

/* HotkeyEditor */
.hotkey-editor {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.hotkey-editor__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
}
.hotkey-editor__titles {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}
.hotkey-editor__title {
  color: var(--text-primary);
  font-family: var(--font-sans);
  font-size: 13px;
  font-weight: 600;
}
.hotkey-editor__subtitle {
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 13px;
  line-height: 1.3;
}
.hotkey-editor__display {
  flex: none;
  padding: 4px 8px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--well);
  color: var(--accent);
  font-family: var(--font-sans);
  font-size: 13px;
  font-weight: 500;
  white-space: nowrap;
}
.hotkey-editor__controls {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.hotkey-editor__mods {
  display: flex;
  align-items: center;
  gap: 4px;
}
.hotkey-editor__key {
  width: 72px;
}
.hotkey-chip {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  box-sizing: border-box;
  min-width: 24px;
  height: 28px;
  padding: 0 8px;
  border: 1px solid color-mix(in srgb, var(--bevel) 70%, transparent);
  border-radius: 4px;
  background: var(--well);
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 14px;
  line-height: 1;
  cursor: pointer;
  transition:
    background-color 90ms ease-out,
    border-color 90ms ease-out,
    color 90ms ease-out;
}
.hotkey-chip:hover {
  border-color: var(--border);
  color: var(--text-primary);
}
.hotkey-chip--on {
  border-color: var(--accent);
  background: color-mix(in srgb, var(--accent) 14%, var(--well));
  color: var(--accent);
}

/* Auto-copy */
.settings__switch-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  width: 100%;
  padding: 4px 0;
  border: none;
  background: transparent;
  color: var(--text-primary);
  font-family: var(--font-sans);
  font-size: 14px;
  text-align: left;
  cursor: pointer;
}
.settings__switch {
  position: relative;
  flex: none;
  box-sizing: border-box;
  width: 36px;
  height: 20px;
  border: 1px solid color-mix(in srgb, var(--bevel) 70%, transparent);
  border-radius: 10px;
  background: var(--well);
  transition:
    background-color 90ms ease-out,
    border-color 90ms ease-out;
}
.settings__switch--on {
  border-color: var(--accent);
  background: var(--accent);
}
.settings__switch-knob {
  position: absolute;
  top: 3px;
  left: 3px;
  width: 12px;
  height: 12px;
  border-radius: 50%;
  background: var(--text-muted);
  transition: transform 90ms ease-out, background-color 90ms ease-out;
}
.settings__switch--on .settings__switch-knob {
  transform: translateX(16px);
  background: var(--ink);
}
.settings__row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.settings__row-label {
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 14px;
}
.settings__status {
  font-family: var(--font-sans);
  font-size: 14px;
  font-weight: 500;
}
.settings__status--granted {
  color: var(--success);
}
.settings__status--denied {
  color: var(--warning);
}
.settings__note {
  color: var(--text-muted);
  font-family: var(--font-sans);
  font-size: 13px;
  line-height: 1.35;
}

/* Cache */
.settings__cache-meta {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}
.settings__cache-label {
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 13px;
}
.settings__cache-value {
  color: var(--text-primary);
  font-family: var(--font-sans);
  font-size: 13px;
}
.settings__cache-dir {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.settings__size-row {
  display: flex;
  align-items: center;
  gap: 8px;
}
.settings__rules {
  margin: 0;
  padding: 16px;
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 13px;
  line-height: 1.45;
  white-space: pre-line;
}

/* Logs */
.settings__log {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  min-height: 0;
  background: var(--background);
}
.settings__log-header {
  display: flex;
  flex: none;
  align-items: center;
  gap: 8px;
  padding: 12px;
  background: var(--surface-high);
}
.settings__log-truncation {
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 13px;
}
.settings__log-spacer {
  flex: 1 1 0;
  min-width: 0;
}
.settings__log-divider {
  flex: none;
  height: 1px;
  background: var(--border);
}
.settings__log-empty {
  flex: 1;
  padding: 40px 0;
  background: var(--surface);
  color: var(--text-muted);
  font-family: var(--font-sans);
  font-size: 13px;
  text-align: center;
}
.settings__log-text {
  flex: 1 1 auto;
  margin: 0;
  padding: 12px;
  background: var(--surface);
  color: var(--text-primary);
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.45;
  text-align: left;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  user-select: text;
  -webkit-user-select: text;
}

/* Keyboard focus for non-standard reliquary controls. */
.settings__result:focus-visible,
.settings__switch-row:focus-visible,
.hotkey-chip:focus-visible {
  outline: 1px solid var(--accent);
  outline-offset: 2px;
}
"#;

/// Settings layer: section tab strip + the active section (Game / Account / Hotkeys / Cache /
/// Logs). The clear-cache confirmation lives below the strip inside the settings body.
#[component]
pub fn SettingsView(
    #[props(default)] backend: BackendHandle,
    #[props(default)] initial_section: String,
    /// Controlled section id from the shell (so `app:open-settings` can switch it while mounted).
    #[props(default)]
    section: Option<String>,
    #[props(default)] on_section_change: Option<EventHandler<String>>,
) -> Element {
    let initial = match initial_section.as_str() {
        "account" | "hotkeys" | "cache" | "logs" => initial_section,
        _ => "game".to_string(),
    };
    let mut internal_section = use_signal(move || initial);
    let mut show_clear_confirmation = use_signal(|| false);
    let cache_clear_count = use_signal(|| 0u64);

    let tabs = vec![
        TabDef::new("game", "Game"),
        TabDef::new("account", "Account"),
        TabDef::new("hotkeys", "Hotkeys"),
        TabDef::new("cache", "Cache"),
        TabDef::new("logs", "Logs"),
    ];
    let current = section.unwrap_or_else(|| internal_section());
    let panel_id = format!("tabpanel-{current}");
    let labelled_by = format!("po-tab-{current}");

    let on_change_section = move |id: String| {
        show_clear_confirmation.set(false);
        internal_section.set(id.clone());
        if let Some(callback) = on_section_change {
            callback.call(id);
        }
    };

    let content: Element = match current.as_str() {
        "account" => rsx! { AccountSettingsView { backend: backend.clone() } },
        "hotkeys" => rsx! { HotkeySettingsView { backend: backend.clone() } },
        "cache" => rsx! {
            CacheSettingsView {
                backend: backend.clone(),
                clear_count: cache_clear_count(),
                on_clear_request: move |()| show_clear_confirmation.set(true),
            }
        },
        "logs" => rsx! { LogViewerView { backend: backend.clone() } },
        _ => rsx! { GameSettingsView { backend: backend.clone() } },
    };

    let backend_clear = backend.clone();
    let on_confirm_clear = move |()| {
        show_clear_confirmation.set(false);
        let backend = backend_clear.clone();
        let mut count = cache_clear_count;
        spawn(async move {
            backend.0.clear_cache().await;
            count.set(count() + 1);
        });
    };
    let on_cancel_clear = move |()| show_clear_confirmation.set(false);

    rsx! {
        style { dangerous_inner_html: SETTINGS_STYLE }
        div { class: "settings",
            PoTabs {
                tabs,
                selected: current.clone(),
                onchange: on_change_section,
                height: 36.0,
                aria_label: "Settings sections",
            }
            div { class: "settings__body",
                div {
                    id: "{panel_id}",
                    class: "settings__tabpanel",
                    role: "tabpanel",
                    "aria-labelledby": "{labelled_by}",
                    {content}
                }
                PoModal {
                    open: show_clear_confirmation(),
                    title: "Clear cache?",
                    message: "This will remove all cached trade data, price checks, and currency rates. Nothing is lost — it will be re-fetched as needed.",
                    confirm_label: "Clear all",
                    destructive: true,
                    onconfirm: on_confirm_clear,
                    oncancel: on_cancel_clear,
                }
            }
        }
    }
}

// MARK: - Game

/// Game tab: configured game/log path, Rescan / Browse / Clear, discovered installations,
/// validation errors and the league field.
#[component]
pub fn GameSettingsView(#[props(default)] backend: BackendHandle) -> Element {
    let mut game_path = use_signal(|| None::<String>);
    let mut log_path = use_signal(|| None::<String>);
    let league = SETTINGS_LEAGUE().unwrap_or_else(|| "Standard".to_string());
    let mut league_error = use_signal(|| None::<String>);
    let mut leagues = use_signal(|| vec!["Standard".to_string(), "Hardcore".to_string()]);
    let mut validation_message = use_signal(|| None::<String>);
    let mut discovered_results = use_signal(Vec::<DiscoveryResult>::new);
    let mut is_scanning = use_signal(|| false);
    let mut scan_generation = use_signal(|| 0u64);
    let mut path_generation = use_signal(|| 0u64);

    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            let backend = backend.clone();
            let expected = path_generation() + 1;
            path_generation.set(expected);
            spawn(async move {
                let state = backend.0.app_state().await;
                if expected != path_generation() {
                    return;
                }
                game_path.set(state.game_path);
                log_path.set(state.log_path);
                if !state.leagues.is_empty() {
                    leagues.set(state.leagues);
                }
            });
        });
    }

    let backend_rescan = backend.clone();
    let on_rescan = move |_| {
        let backend = backend_rescan.clone();
        let expected = scan_generation() + 1;
        scan_generation.set(expected);
        is_scanning.set(true);
        discovered_results.set(Vec::new());
        validation_message.set(None);
        spawn(async move {
            let results = backend.0.rescan_games().await;
            if expected != scan_generation() {
                return;
            }
            discovered_results.set(results);
            is_scanning.set(false);
        });
    };

    let backend_browse = backend.clone();
    let on_browse = move |_| {
        let backend = backend_browse.clone();
        spawn(async move {
            let Some(folder) = backend.0.pick_folder().await else {
                return;
            };
            let expected = path_generation() + 1;
            path_generation.set(expected);
            let validated = backend.0.validate_game_path(folder).await;
            if expected != path_generation() {
                return;
            }
            match validated {
                Some(discovery) => {
                    let result = backend.0.save_game_discovery(discovery.clone()).await;
                    if expected != path_generation() {
                        return;
                    }
                    if result.is_ok() {
                        game_path.set(Some(discovery.game_path));
                        log_path.set(discovery.log_path);
                    }
                    validation_message.set(result.err());
                }
                None => validation_message.set(Some(INVALID_FOLDER.to_string())),
            }
        });
    };

    let backend_clear = backend.clone();
    let on_clear = move |_| {
        let backend = backend_clear.clone();
        let expected = path_generation() + 1;
        path_generation.set(expected);
        spawn(async move {
            let result = backend.0.clear_game_path().await;
            if expected != path_generation() {
                return;
            }
            if result.is_ok() {
                game_path.set(None);
                log_path.set(None);
            }
            validation_message.set(result.err());
        });
    };

    let backend_league = backend.clone();
    let on_league_input = move |value: String| {
        let backend = backend_league.clone();
        spawn(async move {
            league_error.set(super::change_league(&backend, value).await.err());
        });
    };

    let scanning = is_scanning();
    let has_game_path = game_path().is_some();
    let rescan_label = if scanning { "Scanning..." } else { "Rescan" };

    let configured: Element = match game_path() {
        Some(path) => {
            let log = log_path();
            rsx! {
                div { class: "po-well settings__path-well",
                    Icon {
                        name: Icons::CheckmarkSealFill,
                        size: 16,
                        class: "settings__path-icon".to_string(),
                    }
                    div { class: "settings__path-text",
                        span { class: "settings__path-title", "Path of Exile 2" }
                        span { class: "settings__path-value", "{path}" }
                        if let Some(log) = log {
                            span { class: "settings__path-log", "Log: {log}" }
                        }
                    }
                }
            }
        }
        None => rsx! {
            div { class: "settings__path-empty",
                Icon {
                    name: Icons::ExclamationmarkTriangleFill,
                    size: 16,
                    class: "settings__warning-icon".to_string(),
                }
                span { "No game location configured" }
            }
        },
    };

    let path_changed = game_path();
    let result_rows: Vec<Element> = discovered_results()
        .into_iter()
        .map(|result| {
            let selected = path_changed.as_deref() == Some(result.game_path.as_str());
            let row_class = if selected {
                "settings__result settings__result--selected"
            } else {
                "settings__result"
            };
            let title = path_basename(&result.game_path).to_string();
            let full_path = result.game_path.clone();
            let backend_select = backend.clone();
            let mut game_path_sig = game_path;
            let mut log_path_sig = log_path;
            let mut validation_sig = validation_message;
            let onclick = move |_| {
                let backend = backend_select.clone();
                let discovery = result.clone();
                let expected = path_generation() + 1;
                path_generation.set(expected);
                spawn(async move {
                    let result = backend.0.save_game_discovery(discovery.clone()).await;
                    if expected != path_generation() {
                        return;
                    }
                    if result.is_ok() {
                        game_path_sig.set(Some(discovery.game_path));
                        log_path_sig.set(discovery.log_path);
                    }
                    validation_sig.set(result.err());
                });
            };
            rsx! {
                button {
                    key: "{full_path}",
                    r#type: "button",
                    class: "{row_class}",
                    "aria-pressed": if selected { "true" } else { "false" },
                    onclick,
                    div { class: "settings__result-text",
                        span { class: "settings__result-title", "{title}" }
                        span { class: "settings__result-path", "{full_path}" }
                    }
                    if selected {
                        Icon {
                            name: Icons::CheckmarkCircleFill,
                            size: 16,
                            class: "settings__result-check".to_string(),
                        }
                    }
                }
            }
        })
        .collect();

    let validation: Element = match validation_message() {
        Some(message) => rsx! {
            div { class: "settings__error", role: "status", "aria-live": "polite", "{message}" }
        },
        None => rsx! {},
    };

    rsx! {
        div { class: "settings__section",
            SectionRule { title: "Path of Exile 2" }

            div { class: "po-panel settings__panel",
                span { class: "settings__panel-title", "Game location" }
                {configured}
                div { class: "settings__actions",
                    PoButton {
                        kind: ButtonKind::Secondary,
                        disabled: scanning,
                        onclick: on_rescan,
                        "{rescan_label}"
                    }
                    PoButton {
                        kind: ButtonKind::Secondary,
                        onclick: on_browse,
                        "Browse"
                    }
                    if has_game_path {
                        PoButton {
                            kind: ButtonKind::Destructive,
                            onclick: on_clear,
                            "Clear"
                        }
                    }
                }
                if scanning {
                    div { class: "settings__scanning", role: "status", "aria-live": "polite",
                        PoActivity { class: "settings__scanning-spinner".to_string() }
                        span { "Scanning NivoVK prefix..." }
                    }
                }
                for row in result_rows {
                    {row}
                }
                {validation}
            }

            SectionRule { title: "League" }
            if let Some(message) = league_error() {
                div { class: "settings__error", role: "alert", "{message}" }
            }

            div { class: "po-panel settings__panel",
                div { class: "settings__league-row",
                    span { class: "settings__league-label", "League:" }
                    div { class: "settings__league-field",
                        LeaguePicker {
                            league: league.clone(),
                            leagues: leagues(),
                            on_select: on_league_input,
                            show_label: false,
                        }
                    }
                }
            }

            UpdateSettings { backend: backend.clone() }
        }
    }
}

#[component]
fn UpdateSettings(backend: BackendHandle) -> Element {
    let mut version = use_signal(String::new);
    let mut enabled = use_signal(|| true);
    let mut available = use_signal(|| false);
    let mut loaded = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut saving = use_signal(|| false);
    let mut update_version = use_signal(|| None::<String>);
    let mut status = use_signal(|| None::<String>);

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
                version.set(state.app_version);
                enabled.set(state.auto_update_enabled);
                available.set(state.updater_available);
                loaded.set(true);
            });
        });
    }

    let toggle_backend = backend.clone();
    let on_toggle = move |_| {
        let backend = toggle_backend.clone();
        let next = !enabled();
        saving.set(true);
        status.set(None);
        spawn(async move {
            match backend.0.set_auto_update(next).await {
                Ok(()) => enabled.set(next),
                Err(error) => status.set(Some(error)),
            }
            saving.set(false);
        });
    };

    let check_backend = backend.clone();
    let on_check = move |_| {
        let backend = check_backend.clone();
        busy.set(true);
        update_version.set(None);
        status.set(Some("Checking for updates...".to_string()));
        spawn(async move {
            match backend.0.check_updates().await {
                Ok(Some(version)) => {
                    status.set(Some(format!("Version {version} is available.")));
                    update_version.set(Some(version));
                }
                Ok(None) => status.set(Some("You're up to date.".to_string())),
                Err(error) => status.set(Some(error)),
            }
            busy.set(false);
        });
    };

    let install_backend = backend.clone();
    let on_install = move |_| {
        let Some(version) = update_version() else {
            return;
        };
        let backend = install_backend.clone();
        busy.set(true);
        status.set(Some("Installing update...".to_string()));
        spawn(async move {
            if let Err(error) = backend.0.install_update(version).await {
                status.set(Some(error));
                update_version.set(None);
            }
            busy.set(false);
        });
    };

    let switch_class = if enabled() {
        "settings__switch settings__switch--on"
    } else {
        "settings__switch"
    };

    rsx! {
        SectionRule { title: "Updates" }
        div { class: "po-panel settings__panel",
            div { class: "settings__row",
                span { class: "settings__row-label", "Version" }
                span { class: "settings__status", if loaded() { "{version}" } else { "Loading..." } }
            }
            button {
                r#type: "button",
                class: "settings__switch-row",
                role: "checkbox",
                "aria-checked": if enabled() { "true" } else { "false" },
                "aria-label": "Auto-update",
                disabled: !loaded() || saving() || !available(),
                onclick: on_toggle,
                span { "Auto-update" }
                span { class: "{switch_class}", "aria-hidden": "true",
                    span { class: "settings__switch-knob" }
                }
            }
            div { class: "settings__actions",
                PoButton {
                    kind: ButtonKind::Secondary,
                    disabled: !loaded() || !available() || busy(),
                    onclick: on_check,
                    "Check for updates"
                }
                if update_version().is_some() {
                    PoButton {
                        kind: ButtonKind::Secondary,
                        disabled: busy(),
                        onclick: on_install,
                        "Install and restart"
                    }
                }
            }
            if loaded() && !available() {
                span { class: "settings__note", "Updates are unavailable in this build." }
            }
            if let Some(message) = status() {
                span { class: "settings__note", role: "status", "aria-live": "polite", "{message}" }
            }
        }
    }
}

// MARK: - Account

/// Account tab: write-only POESESSID field (`has_poesessid` / `save_poesessid` /
/// `clear_poesessid`; there is no get command). The typed value only lives in the local
/// input signal and is cleared as soon as the save succeeds.
#[component]
pub fn AccountSettingsView(#[props(default)] backend: BackendHandle) -> Element {
    let mut session_id = use_signal(String::new);
    let mut has_session = use_signal(|| false);
    let mut saved = use_signal(|| false);
    let mut error_message = use_signal(|| None::<String>);
    let mut generation = use_signal(|| 0u64);

    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            session_id.set(String::new());
            saved.set(false);
            error_message.set(None);
            let backend = backend.clone();
            let expected = generation() + 1;
            generation.set(expected);
            spawn(async move {
                let has = backend.0.has_poesessid().await;
                if expected != generation() {
                    return;
                }
                has_session.set(has);
            });
        });
    }

    let backend_save = backend.clone();
    let on_save = move |_| {
        let trimmed = session_id().trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        let backend = backend_save.clone();
        let expected = generation() + 1;
        generation.set(expected);
        let mut session_signal = session_id;
        let mut has_signal = has_session;
        let mut saved_signal = saved;
        let mut error_signal = error_message;
        spawn(async move {
            let result = backend.0.save_poesessid(trimmed).await;
            if expected != generation() {
                return;
            }
            match result {
                Ok(()) => {
                    // Drop the secret from the input signal right after a successful save.
                    session_signal.set(String::new());
                    has_signal.set(true);
                    saved_signal.set(true);
                    error_signal.set(None);
                }
                Err(status) => {
                    saved_signal.set(false);
                    error_signal.set(Some(status));
                }
            }
        });
    };

    let backend_clear = backend.clone();
    let on_clear = move |_| {
        let backend = backend_clear.clone();
        let expected = generation() + 1;
        generation.set(expected);
        let mut session_signal = session_id;
        let mut has_signal = has_session;
        let mut saved_signal = saved;
        let mut error_signal = error_message;
        spawn(async move {
            let result = backend.0.clear_poesessid().await;
            if expected != generation() {
                return;
            }
            match result {
                Ok(()) => {
                    session_signal.set(String::new());
                    has_signal.set(false);
                    saved_signal.set(false);
                    error_signal.set(None);
                }
                Err(status) => {
                    error_signal.set(Some(status));
                }
            }
        });
    };

    let session_value = session_id();
    let can_save = !session_value.trim().is_empty();
    let show_saved = saved() && has_session();
    let error = error_message();

    rsx! {
        div { class: "settings__section",
            SectionRule { title: "Path of Exile account" }

            div { class: "po-panel settings__panel settings__panel--tight",
                span { class: "settings__panel-title", "POESESSID" }
                p { class: "settings__description",
                    "Optional — only live search needs your Path of Exile 2 session cookie. Sign in at pathofexile2.com (the PoE2 trade site), open the browser developer tools → Application → Cookies → pathofexile2.com, and copy the POESESSID value. The old pathofexile.com cookie won't work for live search. It is stored in your macOS Keychain, only read when you add or start a live search, and only sent to pathofexile2.com."
                }
                div { class: "po-field po-well settings__secure",
                    input {
                        r#type: "password",
                        class: "po-field__input settings__secure-input",
                        value: "{session_value}",
                        autocomplete: "off",
                        spellcheck: "false",
                        "aria-label": "POESESSID",
                        oninput: move |e| session_id.set(e.value()),
                    }
                }
                div { class: "settings__actions",
                    PoButton {
                        kind: ButtonKind::Primary,
                        disabled: !can_save,
                        onclick: on_save,
                        "Save"
                    }
                    if has_session() {
                        PoButton {
                            kind: ButtonKind::Destructive,
                            onclick: on_clear,
                            "Clear"
                        }
                    }
                    if show_saved {
                        span { class: "settings__saved", role: "status", "aria-live": "polite", "Saved to Keychain" }
                    }
                }
                if let Some(message) = error {
                    div { class: "settings__error", role: "status", "aria-live": "polite", "{message}" }
                }
            }
        }
    }
}

// MARK: - Hotkeys

/// Hotkeys tab: four [`HotkeyEditor`] panels (each change persists via `set_hotkey`), plus
/// the Auto-copy switch and Accessibility status row.
#[component]
pub fn HotkeySettingsView(#[props(default)] backend: BackendHandle) -> Element {
    let mut price_hotkey = use_signal(HotkeySettings::default);
    let mut quick_trade_hotkey = use_signal(HotkeySettings::quick_trade);
    let mut item_check_hotkey = use_signal(HotkeySettings::item_check);
    let mut waystone_check_hotkey = use_signal(HotkeySettings::waystone_check);
    let mut auto_copy_supported = use_signal(|| true);
    let mut is_windows = use_signal(|| false);
    let mut errors = use_signal(std::collections::HashMap::<String, String>::new);
    let mut saving = use_signal(|| false);
    let mut auto_copy = use_signal(|| true);
    let mut accessibility_granted = use_signal(|| false);
    let mut input_monitoring = use_signal(|| None::<bool>);
    let mut accessibility_generation = use_signal(|| 0u64);
    let mut loaded = use_signal(|| false);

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
                price_hotkey.set(state.hotkey.clone());
                quick_trade_hotkey.set(state.quick_trade_hotkey.clone());
                item_check_hotkey.set(state.item_check_hotkey.clone());
                waystone_check_hotkey.set(state.waystone_check_hotkey.clone());
                errors.set(state.hotkey_errors);
                auto_copy_supported.set(state.auto_copy_supported);
                is_windows.set(state.is_windows);
                auto_copy.set(state.auto_copy_enabled);
                accessibility_granted.set(state.accessibility_trusted);
                loaded.set(true);
                if !state.is_windows {
                    input_monitoring.set(Some(backend.0.check_input_monitoring().await));
                }
            });
        });
    }

    let save = |which: &'static str, title: &'static str, mut binding: Signal<HotkeySettings>| {
        let backend = backend.clone();
        move |settings: HotkeySettings| {
            if saving() {
                return;
            }
            saving.set(true);
            let backend = backend.clone();
            spawn(async move {
                let result = backend
                    .0
                    .set_hotkey(which.to_owned(), settings.key.clone(), settings.modifiers)
                    .await;
                match result {
                    Ok(()) => {
                        binding.set(settings);
                        errors.write().remove(title);
                    }
                    Err(error) => {
                        errors.write().insert(title.to_owned(), error);
                    }
                }
                saving.set(false);
            });
        }
    };
    let on_price_save = save("priceCheck", "Price check", price_hotkey);
    let on_quick_save = save("quickTrade", "Quick trade search", quick_trade_hotkey);
    let on_item_save = save("itemCheck", "Item check", item_check_hotkey);
    let on_waystone_save = save("waystoneCheck", "Waystone check", waystone_check_hotkey);

    let backend_auto_copy = backend.clone();
    let on_toggle_auto_copy = move |_| {
        if saving() {
            return;
        }
        saving.set(true);
        let next = !auto_copy();
        let backend = backend_auto_copy.clone();
        spawn(async move {
            match backend.0.set_auto_copy(next).await {
                Ok(()) => {
                    auto_copy.set(next);
                    errors.write().remove("Auto-copy");
                }
                Err(error) => {
                    errors.write().insert("Auto-copy".to_owned(), error);
                }
            }
            saving.set(false);
        });
    };

    let backend_open_accessibility = backend.clone();
    let on_open_accessibility = move |_| {
        let backend = backend_open_accessibility.clone();
        spawn(async move {
            backend.0.open_accessibility_settings().await;
        });
    };

    let backend_recheck = backend.clone();
    let on_recheck = move |_| {
        let backend = backend_recheck.clone();
        let expected = accessibility_generation() + 1;
        accessibility_generation.set(expected);
        spawn(async move {
            let granted = backend.0.check_accessibility().await;
            if expected != accessibility_generation() {
                return;
            }
            accessibility_granted.set(granted);
        });
    };

    let backend_input_settings = backend.clone();
    let on_open_input_settings = move |_| {
        let backend = backend_input_settings.clone();
        spawn(async move { backend.0.open_input_monitoring_settings().await; });
    };
    let backend_input_recheck = backend.clone();
    let on_recheck_input = move |_| {
        let backend = backend_input_recheck.clone();
        spawn(async move { input_monitoring.set(Some(backend.0.check_input_monitoring().await)); });
    };

    if !loaded() {
        return rsx! {};
    }

    let granted = accessibility_granted();
    let status_class = if granted {
        "settings__status settings__status--granted"
    } else {
        "settings__status settings__status--denied"
    };
    let status_text = if granted { "Granted" } else { "Not granted" };
    let auto_copy_on = auto_copy();
    let switch_class = if auto_copy_on {
        "settings__switch settings__switch--on"
    } else {
        "settings__switch"
    };

    rsx! {
        div { class: "settings__section",
            SectionRule { title: "Global hotkeys" }
            if !is_windows() {
                div { class: "po-panel settings__panel settings__panel--tight",
                    div { class: "settings__row",
                        span { class: "settings__row-label", "Input Monitoring" }
                        span {
                            class: if input_monitoring() == Some(true) { "settings__status settings__status--granted" } else { "settings__status settings__status--denied" },
                            role: "status", "aria-live": "polite",
                            if input_monitoring() == Some(true) { "Granted" } else if input_monitoring() == Some(false) { "Not granted" } else { "Checking…" }
                        }
                    }
                    if input_monitoring() == Some(false) {
                        div { class: "po-error-banner", role: "status",
                            span { class: "po-error-banner__label", "Input Monitoring needed" }
                            span { class: "po-error-banner__message", "Escape may not close the overlay without Input Monitoring and Accessibility. Enable both, then restart PoE2 Holder." }
                        }
                    }
                    div { class: "settings__actions",
                        PoButton { kind: ButtonKind::Secondary, onclick: on_open_input_settings, "Open Input Monitoring settings" }
                        PoButton { kind: ButtonKind::Secondary, onclick: on_recheck_input, "Re-check" }
                    }
                    span { class: "settings__note", "macOS may require a restart after permission changes or an app update." }
                }
            }
            if !auto_copy_supported() {
                span { class: "settings__note", "Copy the item in-game with Ctrl+C, then press a hotkey to read it from the clipboard." }
            }

            div { class: "po-panel settings__panel",
                HotkeyEditor {
                    title: "Price check",
                    subtitle: "Reads the clipboard, opens the floating panel and searches all mods",
                    settings: price_hotkey(),
                    is_windows: is_windows(),
                    disabled: saving(),
                    on_save: on_price_save,
                }
            }
            div { class: "po-panel settings__panel",
                HotkeyEditor {
                    title: "Quick trade search",
                    subtitle: "Opens the floating panel without searching so you can pick mods",
                    settings: quick_trade_hotkey(),
                    is_windows: is_windows(),
                    disabled: saving(),
                    on_save: on_quick_save,
                }
            }
            div { class: "po-panel settings__panel",
                HotkeyEditor {
                    title: "Item check",
                    subtitle: "Opens a floating breakdown for the copied item",
                    settings: item_check_hotkey(),
                    is_windows: is_windows(),
                    disabled: saving(),
                    on_save: on_item_save,
                }
            }
            div { class: "po-panel settings__panel",
                HotkeyEditor {
                    title: "Waystone check",
                    subtitle: "Opens a floating analysis for the copied waystone",
                    settings: waystone_check_hotkey(),
                    is_windows: is_windows(),
                    disabled: saving(),
                    on_save: on_waystone_save,
                }
            }

            ControllerSettingsView { backend: backend.clone() }

            for (title, message) in errors() {
                div { class: "settings__error", role: "alert", "{title} — {message}" }
            }

            if auto_copy_supported() {
                SectionRule { title: "Auto-copy" }

                div { class: "po-panel settings__panel settings__panel--tight",
                    button {
                        r#type: "button",
                        class: "settings__switch-row",
                        role: "switch",
                        "aria-checked": if auto_copy_on { "true" } else { "false" },
                        "aria-label": "Auto-copy from game",
                        disabled: saving(),
                        onclick: on_toggle_auto_copy,
                        span { "Auto-copy from game" }
                        span { class: "{switch_class}", "aria-hidden": "true",
                            span { class: "settings__switch-knob" }
                        }
                    }
                    if !is_windows() {
                    div { class: "settings__row",
                        span { class: "settings__row-label", "Accessibility" }
                        span { class: status_class, role: "status", "aria-live": "polite", "{status_text}" }
                    }
                    div { class: "settings__actions",
                        PoButton {
                            kind: ButtonKind::Secondary,
                            onclick: on_open_accessibility,
                            "Open accessibility settings"
                        }
                        PoButton {
                            kind: ButtonKind::Secondary,
                            onclick: on_recheck,
                            "Re-check"
                        }
                    }
                    }
                    span { class: "settings__note",
                        if is_windows() { "Auto-copy sends Ctrl+Alt+C to the game before reading the clipboard." } else { "Auto-copy sends Control+Option+Command+C to the game before reading the clipboard." }
                    }
                }
            }
        }
    }
}

#[component]
fn ControllerSettingsView(backend: BackendHandle) -> Element {
    use poe2holder_core::controller::ControllerBinding;
    use std::collections::BTreeMap;

    let mut bindings = use_signal(BTreeMap::<String, ControllerBinding>::new);
    let mut devices = use_signal(Vec::<String>::new);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let refresh_backend = backend.clone();
    let refresh = EventHandler::new(move |_: ()| {
        let backend = refresh_backend.clone();
        spawn(async move {
            let state = backend.0.app_state().await;
            bindings.set(state.controller_bindings);
            devices.set(state.controller_devices);
            error.set(state.controller_error);
        });
    });
    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        use_effect(move || { if !initialized.replace(true) { refresh.call(()); } });
    }
    let record_backend = backend.clone();
    let record = EventHandler::new(move |which: &'static str| {
        if busy() { return; }
        busy.set(true);
        error.set(None);
        let backend = record_backend.clone();
        spawn(async move {
            match backend.0.record_controller_binding(which.to_owned()).await {
                Ok(binding) => { bindings.write().insert(which.to_owned(), binding); }
                Err(message) => error.set(Some(message)),
            }
            busy.set(false);
        });
    });
    let clear_backend = backend.clone();
    let clear = EventHandler::new(move |which: &'static str| {
        if busy() { return; }
        busy.set(true);
        let mut next = bindings();
        next.remove(which);
        let backend = clear_backend.clone();
        spawn(async move {
            match backend.0.set_controller_bindings(next.clone()).await {
                Ok(()) => { bindings.set(next); error.set(None); }
                Err(message) => error.set(Some(message)),
            }
            busy.set(false);
        });
    });
    let actions = [("priceCheck", "Price check"), ("quickTrade", "Quick trade search"), ("itemCheck", "Item check"), ("waystoneCheck", "Waystone check"), ("closePanel", "Close floating panel")];
    rsx! {
        SectionRule { title: "Controller shortcuts" }
        p { class: "settings__note", "Shortcuts work while Path of Exile 2 is focused. Controller buttons are also sent to the game." }
        p { class: "settings__note", "In floating panels, use the D-pad to select controls, A (Cross) to activate, X (Square) to paste, and Y (Triangle) to search trade. Use the sticks to scroll. Configured shortcuts take priority." }
        p { class: "settings__note", "Select Record, then hold the combination and release a button. Input availability depends on the controller and Steam Input." }
        p { class: "settings__note", "On macOS, controller shortcuts require Accessibility access to identify the focused game window. Auto-copy sends keyboard input and may change controller selection." }
        p { class: "settings__note", if devices().is_empty() { "No controller detected." } else { "Connected: {devices().join(\", \" )}" } }
        button { class: "po-btn po-btn--secondary po-btn--compact", r#type: "button", disabled: busy(), onclick: move |_| refresh.call(()), "Refresh controllers" }
        if let Some(message) = error() { div { class: "settings__error", role: "alert", "{message}" } }
        for (which, title) in actions {
            div { class: "po-panel settings__panel",
                div { class: "hotkey-editor",
                    span { class: "hotkey-editor__title", "{title}" }
                    span { class: "hotkey-editor__display", "{bindings().get(which).map(|binding| binding.0.iter().cloned().collect::<Vec<_>>().join(\" + \" )).unwrap_or_else(|| \"Not set\".to_owned())}" }
                    div { class: "hotkey-editor__controls",
                        button { class: "po-btn po-btn--secondary po-btn--compact", r#type: "button", disabled: busy(), onclick: move |_| record.call(which), if busy() { "Waiting…" } else { "Record" } }
                        button { class: "po-btn po-btn--secondary po-btn--compact", r#type: "button", disabled: busy() || !bindings().contains_key(which), onclick: move |_| clear.call(which), "Clear" }
                    }
                }
            }
        }
    }
}

/// Modifier chips + key picker for one global shortcut (`HotkeyEditor`). Autosaves on every
/// change through [`HotkeySettingsView`] (`set_hotkey`).
#[component]
pub fn HotkeyEditor(
    title: String,
    subtitle: String,
    settings: HotkeySettings,
    #[props(default)] is_windows: bool,
    #[props(default)] disabled: bool,
    on_save: EventHandler<HotkeySettings>,
) -> Element {
    let current_key = settings.key.to_lowercase();
    let option = settings.modifiers & MOD_OPTION != 0;
    let control = settings.modifiers & MOD_CONTROL != 0;
    let command = settings.modifiers & MOD_COMMAND != 0;
    let shift = settings.modifiers & MOD_SHIFT != 0;
    let display = if is_windows {
        settings.display_for_windows()
    } else {
        settings.display_string()
    };

    let toggle = EventHandler::new(move |modifier: i64| {
        on_save.call(HotkeySettings::new(
            &settings.key,
            settings.modifiers ^ modifier,
        ));
    });
    let on_key = move |selected: String| {
        on_save.call(build_hotkey(
            &selected.to_lowercase(),
            option,
            control,
            command,
            shift,
        ));
    };

    let chip_class = |on: bool| {
        if on {
            "hotkey-chip hotkey-chip--on"
        } else {
            "hotkey-chip"
        }
    };
    let option_class = chip_class(option);
    let control_class = chip_class(control);
    let command_class = chip_class(command);
    let shift_class = chip_class(shift);
    let option_label = format!("{title} {}", if is_windows { "Alt" } else { "Option" });
    let control_label = format!("{title} {}", if is_windows { "Ctrl" } else { "Control" });
    let command_label = format!("{title} {}", if is_windows { "Win" } else { "Command" });
    let shift_label = format!("{title} Shift");
    let key_label = format!("{title} key");

    rsx! {
        div { class: "hotkey-editor",
            div { class: "hotkey-editor__head",
                div { class: "hotkey-editor__titles",
                    span { class: "hotkey-editor__title", "{title}" }
                    span { class: "hotkey-editor__subtitle", "{subtitle}" }
                }
                span { class: "hotkey-editor__display", "{display}" }
            }
            div { class: "hotkey-editor__controls",
                div { class: "hotkey-editor__mods",
                    button {
                        r#type: "button",
                        class: "{option_class}",
                        role: "checkbox",
                        "aria-checked": if option { "true" } else { "false" },
                        "aria-label": "{option_label}",
                        disabled,
                        onclick: move |_| toggle.call(MOD_OPTION),
                        if is_windows { "Alt" } else { "⌥" }
                    }
                    button {
                        r#type: "button",
                        class: "{control_class}",
                        role: "checkbox",
                        "aria-checked": if control { "true" } else { "false" },
                        "aria-label": "{control_label}",
                        disabled,
                        onclick: move |_| toggle.call(MOD_CONTROL),
                        if is_windows { "Ctrl" } else { "⌃" }
                    }
                    button {
                        r#type: "button",
                        class: "{command_class}",
                        role: "checkbox",
                        "aria-checked": if command { "true" } else { "false" },
                        "aria-label": "{command_label}",
                        disabled,
                        onclick: move |_| toggle.call(MOD_COMMAND),
                        if is_windows { "Win" } else { "⌘" }
                    }
                    button {
                        r#type: "button",
                        class: "{shift_class}",
                        role: "checkbox",
                        "aria-checked": if shift { "true" } else { "false" },
                        "aria-label": "{shift_label}",
                        disabled,
                        onclick: move |_| toggle.call(MOD_SHIFT),
                        if is_windows { "Shift" } else { "⇧" }
                    }
                }
                PoSelect {
                    options: available_keys(),
                    value: current_key.to_uppercase(),
                    disabled,
                    onchange: on_key,
                    aria_label: key_label,
                    class: "hotkey-editor__key",
                }
            }
        }
    }
}

// MARK: - Cache

/// Cache tab: cache directory + estimated size, Clear All Cache (confirmation handled by
/// [`SettingsView`]) and the Cache Rules copy panel.
#[component]
pub fn CacheSettingsView(
    #[props(default)] backend: BackendHandle,
    #[props(default)] clear_count: u64,
    on_clear_request: EventHandler<()>,
) -> Element {
    let cache_size = use_signal(|| "—".to_string());
    let refresh_generation = use_hook(|| Rc::new(Cell::new(0u64)));

    {
        let backend = backend.clone();
        use_effect(move || {
            // Re-run on mount and whenever a confirmed clear increments `clear_count`.
            let _ = clear_count;
            let expected = refresh_generation.replace(refresh_generation.get() + 1);
            let backend = backend.clone();
            let generation = refresh_generation.clone();
            let mut size_signal = cache_size;
            spawn(async move {
                let bytes = backend.0.cache_size_bytes().await;
                if expected != generation.get() {
                    return;
                }
                size_signal.set(format_cache_size(bytes));
            });
        });
    }

    rsx! {
        div { class: "settings__section",
            SectionRule { title: "Cache management" }

            div { class: "po-panel settings__panel settings__panel--tight",
                div { class: "settings__cache-meta",
                    span { class: "settings__cache-label", "Cache directory:" }
                    span { class: "settings__cache-value settings__cache-dir", {CACHE_DIR} }
                }
                div { class: "settings__size-row",
                    span { class: "settings__cache-label", "Estimated size:" }
                    span { class: "settings__cache-value", role: "status", "aria-live": "polite", "{cache_size()}" }
                }
                div { class: "settings__actions",
                    PoButton {
                        kind: ButtonKind::Destructive,
                        onclick: move |_| on_clear_request.call(()),
                        "Clear all cache"
                    }
                }
            }

            SectionRule { title: "Cache rules" }

            p { class: "po-panel settings__rules", {CACHE_RULES} }
        }
    }
}

// MARK: - Logs

/// Read the log with a generation guard; a newer refresh / clear drops the stale response.
fn reload_log(
    backend: BackendHandle,
    mut log_text: Signal<String>,
    mut truncated: Signal<bool>,
    mut read_generation: Signal<u64>,
) {
    let expected = read_generation() + 1;
    read_generation.set(expected);
    spawn(async move {
        let raw = backend.0.read_log().await;
        if expected != read_generation() {
            return;
        }
        let (text, is_truncated) = log_view(&raw);
        log_text.set(text);
        truncated.set(is_truncated);
    });
}

/// Logs tab: header (truncation note, Refresh, Clear Log) and the only selectable text in
/// the app — the monospaced log body.
#[component]
pub fn LogViewerView(#[props(default)] backend: BackendHandle) -> Element {
    let mut log_text = use_signal(String::new);
    let mut truncated = use_signal(|| false);
    let mut read_generation = use_signal(|| 0u64);

    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            reload_log(backend.clone(), log_text, truncated, read_generation);
        });
    }

    let backend_refresh = backend.clone();
    let on_refresh = move |_| {
        reload_log(
            backend_refresh.clone(),
            log_text,
            truncated,
            read_generation,
        );
    };

    let backend_clear = backend.clone();
    let on_clear = move |_| {
        let backend = backend_clear.clone();
        let expected = read_generation() + 1;
        read_generation.set(expected);
        spawn(async move {
            backend.0.clear_log().await;
            let raw = backend.0.read_log().await;
            if expected != read_generation() {
                return;
            }
            let (text, is_truncated) = log_view(&raw);
            log_text.set(text);
            truncated.set(is_truncated);
        });
    };

    let text = log_text();
    let is_truncated = truncated();
    let note = log_truncation_note(&text, is_truncated);
    let body: Element = if text.is_empty() {
        rsx! { div { class: "settings__log-empty", "No log entries yet" } }
    } else {
        rsx! { pre { class: "settings__log-text", "{text}" } }
    };

    rsx! {
        div { class: "settings__log",
            div { class: "settings__log-header",
                if let Some(note) = note {
                    span { class: "settings__log-truncation", role: "status", "aria-live": "polite", "{note}" }
                }
                span { class: "settings__log-spacer" }
                PoButton {
                    kind: ButtonKind::Secondary,
                    compact: true,
                    onclick: on_refresh,
                    "Refresh"
                }
                PoButton {
                    kind: ButtonKind::Destructive,
                    compact: true,
                    onclick: on_clear,
                    "Clear log"
                }
            }
            div { class: "settings__log-divider" }
            {body}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_size_formatting_boundaries() {
        assert_eq!(format_cache_size(0), "0 B");
        assert_eq!(format_cache_size(1023), "1023 B");
        // Strict `>` boundaries from Swift: 1024 B / 1 MiB stay on the lower branch.
        assert_eq!(format_cache_size(1024), "1024 B");
        assert_eq!(format_cache_size(1025), "1.0 KB");
        assert_eq!(format_cache_size(1536), "1.5 KB");
        assert_eq!(format_cache_size(1_048_576), "1024.0 KB");
        assert_eq!(format_cache_size(1_048_577), "1.0 MB");
        assert_eq!(format_cache_size(5_242_880), "5.0 MB");
    }

    #[test]
    fn hotkey_display_string_uses_core_formatting() {
        // Core defaults: option + control.
        assert_eq!(HotkeySettings::default().display_string(), "⌥⌃D");
        assert_eq!(HotkeySettings::quick_trade().display_string(), "⌥⌃S");
        assert_eq!(HotkeySettings::item_check().display_string(), "⌥⌃C");
        assert_eq!(HotkeySettings::waystone_check().display_string(), "⌥⌃W");
        // Display order ⌥⌃⌘⇧ then the uppercased key, regardless of toggle order.
        let all = build_hotkey("d", true, true, true, true);
        assert_eq!(all.modifiers, 1_048_576 | 524_288 | 262_144 | 131_072);
        assert_eq!(all.display_string(), "⌥⌃⌘⇧D");
        assert_eq!(
            build_hotkey("a", false, false, true, false).display_string(),
            "⌘A"
        );
        assert_eq!(
            build_hotkey("7", false, false, false, true).display_string(),
            "⇧7"
        );
        assert_eq!(
            build_hotkey("z", false, false, false, false).display_string(),
            "Z"
        );
        let opt_ctrl = build_hotkey("d", true, true, false, false);
        assert_eq!(opt_ctrl.modifiers, 1_048_576 | 524_288);
        assert_eq!(opt_ctrl, HotkeySettings::default());
    }

    #[test]
    fn log_view_truncation_note_logic() {
        let short = "a".repeat(199_999);
        let (text, truncated) = log_view(&short);
        assert_eq!(text.chars().count(), 199_999);
        assert!(!truncated);
        assert_eq!(log_truncation_note(&text, truncated), None);

        // `read_log` returns at most 200 000 chars; hitting the cap is the truncation signal.
        let at_cap = "b".repeat(200_000);
        let (text, truncated) = log_view(&at_cap);
        assert_eq!(text.chars().count(), 200_000);
        assert!(truncated);
        assert_eq!(
            log_truncation_note(&text, truncated).as_deref(),
            Some("(showing last 200000 characters)")
        );

        // Raw text over the cap keeps only the last 200 000 chars.
        let raw = format!("x{}", "c".repeat(200_000));
        let (text, truncated) = log_view(&raw);
        assert_eq!(text.chars().count(), 200_000);
        assert!(text.chars().all(|c| c == 'c'));
        assert!(truncated);

        let (text, truncated) = log_view("");
        assert!(text.is_empty());
        assert!(!truncated);
    }

    #[test]
    fn path_basename_and_available_keys() {
        assert_eq!(path_basename("/Games/Path of Exile 2/"), "Path of Exile 2");
        assert_eq!(path_basename("PathOfExile2"), "PathOfExile2");
        let keys = available_keys();
        assert_eq!(keys.len(), 36);
        assert_eq!(keys.first().map(String::as_str), Some("A"));
        assert_eq!(keys.get(25).map(String::as_str), Some("Z"));
        assert_eq!(keys.last().map(String::as_str), Some("0"));
    }
}
