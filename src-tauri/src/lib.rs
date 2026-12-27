//! Thin Tauri shell: windows, tray, global hotkeys and the IPC command/event surface
//! documented in `docs/IPC_CONTRACT.md`.

pub mod commands;
pub mod convert;
pub mod models;
pub mod panel;
pub mod platform;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use poe2holder_app::cache::CacheStore;
use poe2holder_app::live_search::{secret_store_session_provider, SessionProvider};
use poe2holder_app::live_search_store::LiveSearchStore;
use poe2holder_app::logger::log;
use poe2holder_app::price_estimator::PriceEstimator;
use poe2holder_app::scout::Poe2ScoutClient;
use poe2holder_app::secrets::{default_store, SecretStore};
use poe2holder_app::store::DataStore;
use poe2holder_app::trade::{LeagueInfo, TradeClient};
use poe2holder_core::{HotkeyAction, HotkeySettings, ModMatcher};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

use crate::models::LiveSearchEntryView;

/// Latest panel payloads (for `panel_current`), reset by `panel_hide`.
#[derive(Default)]
pub struct PanelState {
    pub price: Option<serde_json::Value>,
    pub check: Option<serde_json::Value>,
}

/// Shared backend services managed as Tauri state.
pub struct Backend {
    pub cache: Arc<CacheStore>,
    pub trade: Arc<TradeClient>,
    pub scout: Arc<Poe2ScoutClient>,
    pub estimator: Arc<PriceEstimator>,
    pub live_searches: Arc<LiveSearchStore>,
    pub data: Arc<DataStore>,
    pub secrets: Arc<dyn SecretStore>,
    pub panels: Mutex<PanelState>,
    pub hotkeys: Mutex<Hotkeys>,
}

impl Backend {
    /// League list for pickers: cached trade leagues or the Standard/Hardcore fallback,
    /// always including the current league (inserted first when missing).
    pub fn leagues(&self) -> Vec<String> {
        let current = self.data.league();
        let mut list: Vec<String> = self
            .cache
            .get::<Vec<LeagueInfo>>("trade:leagues")
            .map(|leagues| leagues.into_iter().map(|league| league.id).collect())
            .unwrap_or_default();
        if list.is_empty() {
            list = vec!["Standard".to_string(), "Hardcore".to_string()];
        }
        if !list.iter().any(|league| league == &current) {
            list.insert(0, current);
        }
        list
    }

    pub fn live_snapshot(&self) -> Vec<LiveSearchEntryView> {
        self.live_searches
            .entries()
            .iter()
            .map(|entry| crate::convert::live_search_entry_view(entry))
            .collect()
    }
}

/// Broadcasts the current live-search snapshot to all windows.
pub fn emit_live_snapshot(app: &AppHandle) {
    if let Some(backend) = app.try_state::<Backend>() {
        let snapshot = backend.live_snapshot();
        let _ = app.emit("live_search:snapshot", snapshot);
    }
}

/// Pushes `live_search:snapshot` whenever the entries/statuses/results change.
fn spawn_live_search_poller(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last = None;
        loop {
            if let Some(backend) = app.try_state::<Backend>() {
                let snapshot = backend.live_snapshot();
                if last.as_ref() != Some(&snapshot) {
                    if last.is_some() || !snapshot.is_empty() {
                        let _ = app.emit("live_search:snapshot", &snapshot);
                    }
                    last = Some(snapshot);
                }
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    });
}

// MARK: - Global hotkeys

fn key_to_code(key: &str) -> Option<Code> {
    let mut chars = key.trim().chars();
    let ch = chars.next()?.to_ascii_lowercase();
    if chars.next().is_some() {
        return None;
    }
    let name = match ch {
        'a'..='z' => format!("Key{}", ch.to_ascii_uppercase()),
        '0'..='9' => format!("Digit{ch}"),
        '=' => "Equal".to_string(),
        '-' => "Minus".to_string(),
        '[' => "BracketLeft".to_string(),
        ']' => "BracketRight".to_string(),
        '\\' => "Backslash".to_string(),
        ';' => "Semicolon".to_string(),
        '\'' => "Quote".to_string(),
        ',' => "Comma".to_string(),
        '.' => "Period".to_string(),
        '/' => "Slash".to_string(),
        _ => return None,
    };
    name.parse().ok()
}

/// Swift `NSEvent.ModifierFlags` bitmask -> `global-hotkey` modifiers.
fn shortcut_from_settings(settings: &HotkeySettings) -> Option<Shortcut> {
    if settings.modifiers == 0 || settings.modifiers & !0x1e0000 != 0 {
        return None;
    }
    let mut modifiers = Modifiers::empty();
    if settings.modifiers & 1_048_576 != 0 {
        modifiers |= Modifiers::ALT;
    }
    if settings.modifiers & 524_288 != 0 {
        modifiers |= Modifiers::CONTROL;
    }
    if settings.modifiers & 262_144 != 0 {
        modifiers |= Modifiers::SUPER;
    }
    if settings.modifiers & 131_072 != 0 {
        modifiers |= Modifiers::SHIFT;
    }
    Some(Shortcut::new(Some(modifiers), key_to_code(&settings.key)?))
}

struct Binding {
    shortcut: Shortcut,
    enabled: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Hotkeys {
    active: HashMap<HotkeyAction, Binding>,
    errors: HashMap<String, String>,
}

fn hotkey_label(action: HotkeyAction) -> &'static str {
    match action {
        HotkeyAction::PriceCheck => "Price Check",
        HotkeyAction::QuickTrade => "Quick Trade Search",
        HotkeyAction::ItemCheck => "Item Check",
        HotkeyAction::WaystoneCheck => "Waystone Check",
    }
}

impl Hotkeys {
    fn candidate(
        &self,
        action: HotkeyAction,
        settings: &HotkeySettings,
    ) -> Result<Shortcut, String> {
        let shortcut = shortcut_from_settings(settings)
            .ok_or_else(|| "Choose a supported key and at least one modifier.".to_owned())?;
        for (&other, binding) in &self.active {
            if other != action && binding.shortcut == shortcut {
                return Err(format!(
                    "This shortcut is already assigned to {}.",
                    hotkey_label(other)
                ));
            }
        }
        Ok(shortcut)
    }

    fn register(
        &mut self,
        app: &AppHandle,
        action: HotkeyAction,
        settings: &HotkeySettings,
        save: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let shortcut = self.candidate(action, settings)?;
        if self
            .active
            .get(&action)
            .is_some_and(|binding| binding.shortcut == shortcut)
        {
            return Ok(());
        }

        // The shortcut callback captures the action directly, so it never waits on
        // the settings lock while Tauri registers the shortcut on the main thread.
        let manager = app.global_shortcut();
        let enabled = Arc::new(AtomicBool::new(false));
        let handler_enabled = Arc::clone(&enabled);
        manager
            .on_shortcut(shortcut, move |app, _, event| {
                if event.state == ShortcutState::Pressed && handler_enabled.load(Ordering::Relaxed)
                {
                    panel::handle_hotkey(app, action);
                }
            })
            .map_err(|error| {
                format!(
                    "Could not register {}. Choose another shortcut. ({error})",
                    hotkey_label(action)
                )
            })?;

        if let Err(error) = save() {
            if let Err(cleanup) = manager.unregister(shortcut) {
                log(&format!("Could not release unsaved shortcut: {cleanup}"));
            }
            return Err(error);
        }
        // Disable obsolete callbacks even if the OS fails to release a registration.
        enabled.store(true, Ordering::Relaxed);
        if let Some(previous) = self.active.insert(action, Binding { shortcut, enabled }) {
            previous.enabled.store(false, Ordering::Relaxed);
            if let Err(error) = manager.unregister(previous.shortcut) {
                log(&format!("Could not release previous shortcut: {error}"));
            }
        }
        self.errors.remove(hotkey_label(action));
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn send_advanced_copy(app: &AppHandle) -> Result<(), String> {
    let backend = app.state::<Backend>();
    let mut hotkeys = backend.hotkeys.lock().unwrap_or_else(|e| e.into_inner());
    let copy = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyC);
    let action = hotkeys
        .active
        .iter()
        .find_map(|(&action, binding)| (binding.shortcut == copy).then_some(action));
    let manager = app.global_shortcut();
    if let Some(action) = action {
        let binding = hotkeys.active.get(&action).unwrap();
        binding.enabled.store(false, Ordering::Relaxed);
        if let Err(error) = manager.unregister(copy) {
            binding.enabled.store(true, Ordering::Relaxed);
            return Err(format!(
                "Could not temporarily release the auto-copy shortcut: {error}"
            ));
        }
    }
    let before = platform::clipboard_change_count();
    let result = platform::send_advanced_copy();
    if action.is_some() && result.is_ok() {
        for _ in 0..40 {
            if platform::clipboard_change_count() != before {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    if let Some(action) = action {
        let enabled = Arc::clone(&hotkeys.active.get(&action).unwrap().enabled);
        let handler_enabled = Arc::clone(&enabled);
        if let Err(error) = manager.on_shortcut(copy, move |app, _, event| {
            if event.state == ShortcutState::Pressed && handler_enabled.load(Ordering::Relaxed) {
                panel::handle_hotkey(app, action);
            }
        }) {
            hotkeys.active.remove(&action);
            hotkeys.errors.insert(
                hotkey_label(action).to_string(),
                format!("Could not restore shortcut: {error}"),
            );
            return Err(format!(
                "Could not restore {} shortcut: {error}",
                hotkey_label(action)
            ));
        }
        enabled.store(true, Ordering::Relaxed);
    }
    result
}

#[cfg(not(target_os = "windows"))]
fn send_advanced_copy(_app: &AppHandle) -> Result<(), String> {
    platform::send_advanced_copy()
}

/// Register each persisted shortcut independently so a conflict only affects that action.
pub fn register_hotkeys(app: &AppHandle, backend: &Backend) {
    let entries = [
        (HotkeyAction::PriceCheck, backend.data.hotkey()),
        (HotkeyAction::QuickTrade, backend.data.quick_trade_hotkey()),
        (HotkeyAction::ItemCheck, backend.data.item_check_hotkey()),
        (
            HotkeyAction::WaystoneCheck,
            backend.data.waystone_check_hotkey(),
        ),
    ];
    let mut hotkeys = backend.hotkeys.lock().unwrap_or_else(|e| e.into_inner());
    for (action, settings) in entries {
        if let Err(error) = hotkeys.register(app, action, &settings, || Ok(())) {
            let label = hotkey_label(action);
            log(&format!("Hotkey registration failed for {label}: {error}"));
            hotkeys.errors.insert(label.to_owned(), error);
        }
    }
}

// MARK: - Windows, tray

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Onboarding renders at a fixed 480×520; the main window otherwise uses its 440×700 default.
pub fn apply_main_window_size(app: &AppHandle, setup_complete: bool) {
    let (width, height) = if setup_complete {
        (440.0, 700.0)
    } else {
        (480.0, 520.0)
    };
    if let Some(window) = app.get_webview_window("main") {
        let size = tauri::Size::Logical(tauri::LogicalSize::new(width, height));
        let _ = window.set_min_size(Some(size));
        let _ = window.set_size(size);
    }
}

fn position_panels(app: &tauri::App) {
    let Ok(Some(monitor)) = app.primary_monitor() else {
        return;
    };
    let scale = monitor.scale_factor();
    let size = monitor.size();
    let position = monitor.position();
    let logical_w = size.width as f64 / scale;
    let logical_h = size.height as f64 / scale;
    let logical_x = position.x as f64 / scale;
    let logical_y = position.y as f64 / scale;
    let panel_w = 380.0;
    let panel_h = 580.0;
    // Right edge of the primary screen, vertically centred, ~40px margin (Swift FloatingPanelController).
    let x = logical_x + logical_w - panel_w - 40.0;
    let y = logical_y + (logical_h - panel_h) / 2.0;
    for label in [panel::PRICE_PANEL, panel::CHECK_PANEL] {
        if let Some(window) = app.get_webview_window(label) {
            let _ =
                window.set_position(tauri::Position::Logical(tauri::LogicalPosition::new(x, y)));
        }
    }
}

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    use tauri::tray::TrayIconBuilder;

    let show = MenuItem::with_id(app, "show", "Show Window", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &settings, &separator, &quit])?;

    let mut builder = TrayIconBuilder::with_id("poe2holder")
        .menu(&menu)
        .tooltip("PoE2 Holder")
        .title("P2H")
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "settings" => {
                show_main_window(app);
                let payload = models::OpenSettingsPayload {
                    section: "game".to_string(),
                };
                let _ = app.emit("app:open-settings", payload);
            }
            "quit" => {
                if let Some(backend) = app.try_state::<Backend>() {
                    backend.live_searches.stop_all();
                }
                app.exit(0);
            }
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

// MARK: - macOS NSPanel conversion

#[cfg(target_os = "macos")]
mod macos_panels {
    use poe2holder_app::logger::log;
    use tauri::Manager;
    use tauri_nspanel::{tauri_panel, CollectionBehavior, PanelLevel, StyleMask, WebviewWindowExt};

    tauri_panel! {
        panel!(FloatingPanel {
            config: {
                can_become_key_window: true,
                can_become_main_window: false,
                becomes_key_only_if_needed: false,
                is_floating_panel: true,
                hides_on_deactivate: false
            }
        })
    }

    /// Converts `panel-price` / `panel-check` into non-activating `NSPanel`s that float above
    /// a fullscreen game on every space without stealing focus.
    pub fn setup(app: &tauri::App) {
        for label in [crate::panel::PRICE_PANEL, crate::panel::CHECK_PANEL] {
            let Some(window) = app.get_webview_window(label) else {
                continue;
            };
            match window.to_panel::<FloatingPanel>() {
                Ok(panel) => {
                    panel.set_level(PanelLevel::Floating.value());
                    panel.set_collection_behavior(
                        CollectionBehavior::new()
                            .can_join_all_spaces()
                            .full_screen_auxiliary()
                            .stationary()
                            .ignores_cycle()
                            .value(),
                    );
                    panel.set_hides_on_deactivate(false);
                    panel.set_released_when_closed(false);
                    // Non-activating — clicks register without activating the app.
                    if let Err(error) =
                        panel.add_style_mask(StyleMask::empty().nonactivating_panel().into())
                    {
                        log(&format!("Style mask failed for {label}: {error}"));
                    }
                    panel.hide();
                }
                Err(error) => log(&format!("Panel conversion failed for {label}: {error}")),
            }
        }
    }
}

// Updates are signed by the release key embedded at build time. Development builds
// without a configured key do not contact the release server.
fn spawn_update_check(app: AppHandle) {
    #[cfg(all(not(debug_assertions), any(target_os = "macos", target_os = "windows")))]
    if let Some(key) = option_env!("POE2HOLDER_UPDATER_PUBLIC_KEY").filter(|key| !key.is_empty()) {
        use tauri_plugin_updater::UpdaterExt;
        tauri::async_runtime::spawn(async move {
            let result = async {
                let endpoint = "https://github.com/obezglavlen/PoE2Holder/releases/latest/download/latest.json"
                    .parse().expect("valid updater endpoint");
                let updater = app.updater_builder()
                    .pubkey(key)
                    .endpoints(vec![endpoint])?
                    .timeout(Duration::from_secs(30))
                    .build()?;
                if let Some(update) = updater.check().await? {
                    log(&format!("Installing update {}", update.version));
                    update.download_and_install(|_, _| {}, || {}).await?;
                    app.restart();
                }
                Ok::<(), tauri_plugin_updater::Error>(())
            }.await;
            if let Err(error) = result {
                log(&format!("Update check or installation failed: {error}"));
            }
        });
    }
    #[cfg(any(debug_assertions, not(any(target_os = "macos", target_os = "windows"))))]
    let _ = app;
}

// MARK: - Entry point

pub fn run() {
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(|app| {
            log("App started");

            let cache = Arc::new(CacheStore::new());
            let trade = Arc::new(TradeClient::new(Arc::clone(&cache)));
            let scout = Arc::new(Poe2ScoutClient::new(Arc::clone(&cache)));
            let mod_matcher = Arc::new(ModMatcher::new());
            let estimator = Arc::new(PriceEstimator::new(
                Arc::clone(&trade),
                Arc::clone(&scout),
                mod_matcher,
            ));
            let secrets: Arc<dyn SecretStore> = Arc::from(default_store());
            let data = Arc::new(DataStore::new());
            // The POESESSID is read only inside the live-search start/restore path.
            // Keep the non-secret `has_poesessid` flag in sync with each read result
            // (same rules as Swift: present -> true, missing/invalid -> false, read error -> unchanged).
            let read_session = secret_store_session_provider(Arc::clone(&secrets));
            let session_provider: SessionProvider = {
                let data = Arc::clone(&data);
                Arc::new(move || {
                    let result = read_session();
                    if let Ok(session) = &result {
                        let present = session.as_ref().is_some_and(|value| !value.is_empty());
                        if data.has_poesessid() != present {
                            if let Err(error) = data.set_has_poesessid(present) {
                                log(&error);
                            }
                        }
                    }
                    result
                })
            };
            let live_searches = Arc::new(LiveSearchStore::new(
                Arc::clone(&trade),
                Arc::clone(&estimator),
                session_provider,
            ));
            let league_warmer = Arc::clone(&trade);

            app.manage(Backend {
                cache,
                trade,
                scout,
                estimator,
                live_searches,
                data,
                secrets,
                panels: Mutex::new(PanelState::default()),
                hotkeys: Mutex::new(Hotkeys::default()),
            });

            // Warm `trade:leagues` once at launch so the league pickers see real leagues.
            std::thread::spawn(move || match league_warmer.get_leagues() {
                Ok(leagues) => log(&format!("Trade leagues loaded: {}", leagues.len())),
                Err(error) => log(&format!("Trade leagues fetch failed: {error}")),
            });

            position_panels(app);
            if let Some(backend) = app.try_state::<Backend>() {
                apply_main_window_size(app.handle(), backend.data.is_setup_complete());
            }
            #[cfg(target_os = "macos")]
            macos_panels::setup(app);

            setup_tray(app)?;

            let handle = app.handle().clone();
            if let Some(backend) = app.try_state::<Backend>() {
                register_hotkeys(&handle, &backend);
                if backend.data.auto_copy_enabled() && !platform::is_accessibility_trusted() {
                    log("Accessibility not trusted at launch; prompting");
                    platform::request_accessibility();
                }
            }
            spawn_live_search_poller(handle.clone());
            spawn_update_check(handle);

            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the main window hides it; the tray keeps the app alive.
            if window.label() == "main" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_state,
            commands::set_league,
            commands::set_auto_copy,
            commands::check_accessibility,
            commands::open_accessibility_settings,
            commands::open_external,
            commands::read_clipboard_text,
            commands::copy_to_clipboard,
            commands::pick_folder,
            commands::rescan_games,
            commands::validate_game_path,
            commands::save_game_discovery,
            commands::complete_onboarding,
            commands::clear_game_path,
            commands::has_poesessid,
            commands::save_poesessid,
            commands::clear_poesessid,
            commands::set_hotkey,
            commands::cache_size_bytes,
            commands::clear_cache,
            commands::read_log,
            commands::clear_log,
            commands::price_check,
            commands::open_trade_url,
            commands::scout_currencies,
            commands::scout_items,
            commands::scout_price_history,
            commands::set_history_currency,
            commands::trade_metadata,
            commands::trade_search,
            commands::trade_fetch,
            commands::listing_trade_url,
            commands::live_search_list,
            commands::live_search_add_trade,
            commands::live_search_add_item,
            commands::live_search_update,
            commands::live_search_remove,
            commands::live_search_clear,
            commands::live_search_restart,
            commands::live_search_import_config,
            commands::live_search_listing_trade_url,
            commands::craft_recipes,
            commands::craft_cost,
            commands::panel_paste,
            commands::panel_hide,
            commands::panel_current,
        ]);

    #[cfg(target_os = "macos")]
    {
        builder = builder.plugin(tauri_nspanel::init());
    }

    builder
        .build(tauri::generate_context!())
        .expect("error while building PoE2 Holder")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(backend) = app_handle.try_state::<Backend>() {
                    backend.live_searches.stop_all();
                }
                let _ = app_handle.global_shortcut().unregister_all();
                log("App terminated");
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{DiscoveryResult, PanelShowPayload, PriceCheckPayload, TradeTabQuery};

    #[test]
    fn hotkey_settings_map_to_global_shortcuts() {
        let shortcut = shortcut_from_settings(&HotkeySettings::default()).expect("default hotkey");
        assert_eq!(shortcut.key, Code::KeyD);
        assert!(shortcut.mods.contains(Modifiers::ALT));
        assert!(shortcut.mods.contains(Modifiers::CONTROL));
        assert!(shortcut_from_settings(&HotkeySettings::new("d", 0)).is_none());
        assert!(shortcut_from_settings(&HotkeySettings::new("?", 524_288)).is_none());
        assert!(shortcut_from_settings(&HotkeySettings::new("dd", 524_288)).is_none());
        assert!(shortcut_from_settings(&HotkeySettings::new("d", 1)).is_none());
    }

    #[test]
    fn hotkey_conflicts_compare_normalized_shortcuts() {
        let mut hotkeys = Hotkeys::default();
        let settings = HotkeySettings::default();
        let shortcut = shortcut_from_settings(&settings).unwrap();
        hotkeys.active.insert(
            HotkeyAction::PriceCheck,
            Binding {
                shortcut,
                enabled: Arc::new(AtomicBool::new(true)),
            },
        );
        let uppercase = HotkeySettings::new("D", settings.modifiers);
        assert!(hotkeys
            .candidate(HotkeyAction::QuickTrade, &uppercase)
            .unwrap_err()
            .contains("Price Check"));
        assert_eq!(
            hotkeys
                .candidate(HotkeyAction::PriceCheck, &uppercase)
                .unwrap(),
            shortcut
        );
        assert!(hotkeys
            .candidate(HotkeyAction::QuickTrade, &HotkeySettings::quick_trade())
            .is_ok());
    }

    #[test]
    fn panel_payload_uses_camel_case_keys() {
        let payload = PanelShowPayload {
            kind: "priceCheck".into(),
            item: None,
            error: Some("clipboard empty".into()),
            needs_accessibility_permission: false,
            auto_search: false,
            league: "Standard".into(),
            leagues: vec!["Standard".into()],
        };
        let value = serde_json::to_value(&payload).unwrap();
        assert!(value.get("needsAccessibilityPermission").is_some());
        assert!(value.get("autoSearch").is_some());
        assert!(value.get("needs_accessibility_permission").is_none());
    }

    #[test]
    fn discovery_and_price_payload_round_trip_camel_case() {
        let discovery: DiscoveryResult = serde_json::from_str(
            r#"{"gamePath":"/games/PoE2","logPath":"/games/PoE2/logs/Client.txt","prefixPath":null}"#,
        )
        .unwrap();
        assert_eq!(discovery.game_path, "/games/PoE2");
        assert!(discovery.prefix_path.is_none());

        let item =
            poe2holder_core::ParsedItem::new(poe2holder_core::Rarity::Rare, "Ring", "Gold Ring");
        let item_json = serde_json::to_string(&item).unwrap();
        let payload_json = format!(
            r#"{{"item":{item_json},"selectedModIndices":[1,2],"baseStats":{{"dps":{{"min":10.0}}}},"league":"Standard"}}"#
        );
        let payload: PriceCheckPayload = serde_json::from_str(&payload_json).unwrap();
        assert_eq!(payload.selected_mod_indices, Some(vec![1, 2]));
        assert_eq!(
            payload.base_stats.dps.as_ref().and_then(|range| range.min),
            Some(10.0)
        );
    }

    #[test]
    fn trade_tab_query_deserializes_and_reserializes_the_wire_shape() {
        let query: TradeTabQuery = serde_json::from_str(
            r#"{"query":{"status":{"option":"online"},"type":"Gold Ring","stats":[{"type":"and","filters":[{"id":"explicit.stat_1","value":{"min":10.0},"disabled":false}]}],"filters":{"type_filters":{"filters":{"rarity":{"option":"rare"}}}}},"sort":{"price":"asc"}}"#,
        )
        .unwrap();
        let value = serde_json::to_value(&query).unwrap();
        assert_eq!(value["query"]["status"]["option"], "online");
        assert_eq!(value["query"]["type"], "Gold Ring");
        assert_eq!(
            value["query"]["stats"][0]["filters"][0]["value"]["min"],
            10.0
        );
        assert!(value["query"]["stats"][0]["filters"][0]["value"]
            .get("max")
            .is_none());
        assert_eq!(
            value["query"]["filters"]["type_filters"]["filters"]["rarity"]["option"],
            "rare"
        );
        assert_eq!(value["sort"]["price"], "asc");
    }

    #[test]
    fn app_stat_sort_converts_to_single_key_wire_sort() {
        let query = poe2holder_app::trade_tab_query::TradeTabQuery {
            query: poe2holder_app::trade_tab_query::QueryBody {
                status: poe2holder_app::trade_query::StatusFilter {
                    option: "online".into(),
                },
                name: None,
                r#type: None,
                stats: None,
                filters: None,
            },
            sort: poe2holder_app::trade_query::SortCriteria::field(
                "stat.explicit.stat_3299347043",
                "desc",
            ),
        };
        let converted = convert::trade_tab_query_from_app(&query).unwrap();
        let value = serde_json::to_value(&converted).unwrap();
        assert_eq!(value["sort"]["stat.explicit.stat_3299347043"], "desc");
        assert!(value["sort"].get("price").is_none());
        assert_eq!(value["sort"].as_object().unwrap().len(), 1);
    }
}
