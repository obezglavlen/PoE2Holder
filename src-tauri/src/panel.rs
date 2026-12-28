//! Floating panel windows: show/hide, backed payloads, and the clipboard / auto-copy flows.

use std::time::Duration;

use poe2holder_app::logger::log;
use poe2holder_core::{HotkeyAction, ItemParser, ParsedItem};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::models::{PanelCheckShowPayload, PanelShowPayload};
use crate::platform;
use crate::Backend;

pub const PRICE_PANEL: &str = "panel-price";
pub const CHECK_PANEL: &str = "panel-check";

/// Called on the main thread when handling controller input.
pub fn has_visible_panel(app: &AppHandle) -> bool {
    [PRICE_PANEL, CHECK_PANEL].iter().any(|label| {
        #[cfg(target_os = "macos")]
        {
            use tauri_nspanel::ManagerExt;
            if let Ok(panel) = app.get_webview_panel(label) {
                return panel.is_visible();
            }
        }
        app.get_webview_window(label)
            .is_some_and(|window| window.is_visible().unwrap_or(false))
    })
}

pub fn scroll_visible_panel(app: &AppHandle, amount: f64) {
    for label in [PRICE_PANEL, CHECK_PANEL] {
        #[cfg(target_os = "macos")]
        let visible = {
            use tauri_nspanel::ManagerExt;
            app.get_webview_panel(label)
                .map(|panel| panel.is_visible())
                .unwrap_or_else(|_| {
                    app.get_webview_window(label)
                        .is_some_and(|window| window.is_visible().unwrap_or(false))
                })
        };
        #[cfg(not(target_os = "macos"))]
        let visible = app
            .get_webview_window(label)
            .is_some_and(|window| window.is_visible().unwrap_or(false));
        if visible {
            if let Some(window) = app.get_webview_window(label) {
                let _ = window.eval(&format!(
                    "document.querySelector('.panel-body')?.scrollBy(0, {amount});"
                ));
            }
        }
    }
}

/// Send a controller action to visible panel controls without moving system focus.
pub fn navigate_visible_panel(app: &AppHandle, action: &str) {
    let script = include_str!("controller_navigation.js")
        .replace("CONTROLLER_ACTION", &format!("\"{action}\""));
    for label in [PRICE_PANEL, CHECK_PANEL] {
        #[cfg(target_os = "macos")]
        let visible = {
            use tauri_nspanel::ManagerExt;
            app.get_webview_panel(label)
                .map(|panel| panel.is_visible())
                .unwrap_or_else(|_| {
                    app.get_webview_window(label)
                        .is_some_and(|window| window.is_visible().unwrap_or(false))
                })
        };
        #[cfg(not(target_os = "macos"))]
        let visible = app
            .get_webview_window(label)
            .is_some_and(|window| window.is_visible().unwrap_or(false));
        if visible {
            if let Some(window) = app.get_webview_window(label) {
                let _ = window.eval(&script);
            }
        }
    }
}

pub fn panel_is_focused(app: &AppHandle) -> bool {
    [PRICE_PANEL, CHECK_PANEL].iter().any(|label| {
        app.get_webview_window(label)
            .is_some_and(|window| window.is_focused().unwrap_or(false))
    })
}

const EMPTY_CLIPBOARD: &str = "Clipboard is empty. Copy an item in-game first.";
const INVALID_CLIPBOARD: &str = "Clipboard does not contain a valid PoE2 item.";
const AUTO_COPY_MISSED: &str = if cfg!(target_os = "windows") {
    "Auto-copy did not reach the game. Keep the game focused and run it and Poe2Holder at the same privilege level, then try again — or copy the item manually and press Paste."
} else {
    "Auto-copy did not reach the game. Grant Accessibility permission and keep the game focused, then try again — or copy the item manually and press Paste."
};

enum Capture {
    Item(ParsedItem),
    NeedsAccessibility,
    Error(String),
}

// MARK: - Payloads and window visibility

pub fn price_panel_payload(
    app: &AppHandle,
    item: Option<ParsedItem>,
    error: Option<String>,
    needs_accessibility_permission: bool,
    auto_search: bool,
) -> PanelShowPayload {
    let backend = app.state::<Backend>();
    PanelShowPayload {
        kind: "priceCheck".to_string(),
        item,
        error,
        needs_accessibility_permission,
        auto_search,
        league: backend.data.league(),
        leagues: backend.leagues(),
    }
}

pub fn check_panel_payload(
    kind: &str,
    item: Option<ParsedItem>,
    error: Option<String>,
    needs_accessibility_permission: bool,
) -> PanelCheckShowPayload {
    PanelCheckShowPayload {
        kind: kind.to_string(),
        item,
        error,
        needs_accessibility_permission,
    }
}

pub fn emit_price_panel(app: &AppHandle, payload: PanelShowPayload) {
    if let Some(backend) = app.try_state::<Backend>() {
        let value = serde_json::to_value(&payload).ok();
        backend
            .panels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .price = value;
    }
    let app_for_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        present_panel(&app_for_main, PRICE_PANEL, "panel:show", &payload);
    });
}

pub fn emit_check_panel(app: &AppHandle, payload: PanelCheckShowPayload) {
    if let Some(backend) = app.try_state::<Backend>() {
        let value = serde_json::to_value(&payload).ok();
        backend
            .panels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .check = value;
    }
    let app_for_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        present_panel(&app_for_main, CHECK_PANEL, "panel:check-show", &payload);
    });
}

/// Shows the panel on the main thread and emits the panel event to it.
fn present_panel<S: serde::Serialize>(app: &AppHandle, label: &str, event: &str, payload: &S) {
    #[cfg(target_os = "macos")]
    {
        use tauri_nspanel::ManagerExt;
        if let Ok(panel) = app.get_webview_panel(label) {
            // makeKeyAndOrderFront (like Swift FloatingPanelController): the nonactivating style
            // mask keeps the app itself from activating over the game.
            panel.make_key_and_order_front();
            let _ = app.emit(event, payload);
            return;
        }
    }
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.show();
        #[cfg(not(target_os = "macos"))]
        let _ = window.set_focus();
    }
    let _ = app.emit(event, payload);
}

pub fn hide_panel_window(app: &AppHandle, label: &str) {
    let app = app.clone();
    let label = label.to_string();
    let _ = app.clone().run_on_main_thread(move || {
        #[cfg(target_os = "macos")]
        {
            use tauri_nspanel::ManagerExt;
            if let Ok(panel) = app.get_webview_panel(&label) {
                panel.hide();
                return;
            }
        }
        if let Some(window) = app.get_webview_window(&label) {
            let _ = window.hide();
        }
    });
}

/// Hide both panels and reset the backed payloads.
pub fn hide_all(app: &AppHandle) {
    hide_panel_window(app, PRICE_PANEL);
    hide_panel_window(app, CHECK_PANEL);
    if let Some(backend) = app.try_state::<Backend>() {
        let mut panels = backend.panels.lock().unwrap_or_else(|e| e.into_inner());
        panels.price = None;
        panels.check = None;
    }
}

/// Latest emitted payload for a panel, so a freshly mounted panel window can catch up.
pub fn current_payload(app: &AppHandle, kind: &str) -> Option<serde_json::Value> {
    let backend = app.try_state::<Backend>()?;
    let panels = backend.panels.lock().unwrap_or_else(|e| e.into_inner());
    match kind {
        "priceCheck" | "price" | PRICE_PANEL => panels.price.clone(),
        "item" | "waystone" | CHECK_PANEL => panels.check.clone(),
        _ => None,
    }
}

// MARK: - Clipboard capture

fn read_clipboard_text(app: &AppHandle) -> Option<String> {
    app.clipboard()
        .read_text()
        .ok()
        .filter(|text| !text.is_empty())
}

fn read_clipboard_item(app: &AppHandle, context: &str) -> Result<ParsedItem, String> {
    let Some(text) = read_clipboard_text(app) else {
        log(&format!("{context}: clipboard empty"));
        return Err(EMPTY_CLIPBOARD.to_string());
    };
    match ItemParser::parse(&text) {
        Some(item) => Ok(item),
        None => {
            log(&format!("{context}: item parse failed"));
            Err(INVALID_CLIPBOARD.to_string())
        }
    }
}

/// Hotkey flow: auto-copy when enabled (needs Accessibility), otherwise read the clipboard.
fn capture_for_hotkey(app: &AppHandle, context: &str) -> Capture {
    let auto_copy = app.state::<Backend>().data.auto_copy_enabled();
    if !auto_copy {
        log(&format!(
            "{context}: auto-copy disabled; reading clipboard directly"
        ));
        return match read_clipboard_item(app, context) {
            Ok(item) => Capture::Item(item),
            Err(message) => Capture::Error(message),
        };
    }
    if !platform::is_accessibility_trusted() {
        log(&format!(
            "{context}: Accessibility permission not granted; showing guide"
        ));
        platform::request_accessibility();
        return Capture::NeedsAccessibility;
    }

    let before = platform::clipboard_change_count();
    if let Err(message) = crate::send_advanced_copy(app) {
        log(&format!("{context}: auto-copy failed: {message}"));
        return Capture::Error(message);
    }
    log(&format!("Auto-copy sent ({context})"));

    // Wait up to ~2s for the pasteboard to change (Swift: 40 * 50ms).
    let mut changed = false;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        if platform::clipboard_change_count() != before {
            changed = true;
            break;
        }
    }
    if !changed {
        log(&format!("{context}: auto-copy did not change clipboard"));
        return Capture::Error(AUTO_COPY_MISSED.to_string());
    }

    // The clipboard can change before the item text is fully written; retry parse briefly.
    for attempt in 0..20 {
        if let Some(text) = read_clipboard_text(app) {
            if let Some(item) = ItemParser::parse(&text) {
                return Capture::Item(item);
            }
            if attempt == 0 {
                log(&format!(
                    "{context}: item parse failed; retrying (clipboard sync)"
                ));
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    log(&format!("{context}: item parse failed after auto-copy"));
    match read_clipboard_item(app, context) {
        Ok(item) => Capture::Item(item),
        Err(message) => Capture::Error(message),
    }
}

fn log_parsed_item(context: &str, item: &ParsedItem) {
    log(&format!(
        "{context}: Parsed item: {} {} ({}), mods: {}",
        item.rarity.as_str(),
        item.name,
        item.base_type,
        item.all_mods().len()
    ));
}

// MARK: - Hotkey entry point

/// Runs the hotkey capture flow off the main thread and emits the panel payload.
pub fn handle_hotkey(app: &AppHandle, action: HotkeyAction) {
    let app = app.clone();
    std::thread::spawn(move || {
        log(&format!("Hotkey triggered: {action:?}"));
        match action {
            HotkeyAction::PriceCheck => match capture_for_hotkey(&app, "Hotkey") {
                Capture::Item(item) => {
                    log_parsed_item("Hotkey", &item);
                    let payload = price_panel_payload(&app, Some(item), None, false, true);
                    emit_price_panel(&app, payload);
                }
                Capture::NeedsAccessibility => {
                    let payload = price_panel_payload(&app, None, None, true, false);
                    emit_price_panel(&app, payload);
                }
                Capture::Error(message) => {
                    let payload = price_panel_payload(&app, None, Some(message), false, false);
                    emit_price_panel(&app, payload);
                }
            },
            HotkeyAction::QuickTrade => match capture_for_hotkey(&app, "Quick trade") {
                Capture::Item(item) => {
                    log_parsed_item("Quick trade", &item);
                    let payload = price_panel_payload(&app, Some(item), None, false, false);
                    emit_price_panel(&app, payload);
                }
                Capture::NeedsAccessibility => {
                    let payload = price_panel_payload(&app, None, None, true, false);
                    emit_price_panel(&app, payload);
                }
                Capture::Error(message) => {
                    let payload = price_panel_payload(&app, None, Some(message), false, false);
                    emit_price_panel(&app, payload);
                }
            },
            HotkeyAction::ItemCheck => handle_check_hotkey(&app, "item", "Item check"),
            HotkeyAction::WaystoneCheck => handle_check_hotkey(&app, "waystone", "Waystone check"),
        }
    });
}

fn handle_check_hotkey(app: &AppHandle, kind: &str, context: &str) {
    match capture_for_hotkey(app, context) {
        Capture::Item(item) => {
            log_parsed_item(context, &item);
            let payload = check_panel_payload(kind, Some(item), None, false);
            emit_check_panel(app, payload);
        }
        Capture::NeedsAccessibility => {
            let payload = check_panel_payload(kind, None, None, true);
            emit_check_panel(app, payload);
        }
        Capture::Error(message) => {
            let payload = check_panel_payload(kind, None, Some(message), false);
            emit_check_panel(app, payload);
        }
    }
}

// MARK: - Panel Paste button

/// Paste reads the current clipboard directly (no auto-copy, no Accessibility permission).
pub fn paste_into_panel(app: &AppHandle, kind: &str) {
    match kind {
        "item" | "waystone" => match read_clipboard_item(app, "Panel paste") {
            Ok(item) => {
                log_parsed_item("Panel paste", &item);
                emit_check_panel(app, check_panel_payload(kind, Some(item), None, false));
            }
            Err(message) => {
                emit_check_panel(app, check_panel_payload(kind, None, Some(message), false));
            }
        },
        _ => match read_clipboard_item(app, "Price panel paste") {
            Ok(item) => {
                log_parsed_item("Price panel paste", &item);
                let payload = price_panel_payload(app, Some(item), None, false, true);
                emit_price_panel(app, payload);
            }
            Err(message) => {
                let payload = price_panel_payload(app, None, Some(message), false, false);
                emit_price_panel(app, payload);
            }
        },
    }
}
