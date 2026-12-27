//! Persistent app settings (port of `Services/DataStore.swift`), backed by
//! `<app_support>/Poe2Holder/settings.json` instead of `UserDefaults`.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use poe2holder_core::HotkeySettings;
use serde::{Deserialize, Serialize};

use crate::paths::app_support_dir;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    #[serde(rename = "gamePath")]
    game_path: Option<String>,
    #[serde(rename = "logPath")]
    log_path: Option<String>,
    #[serde(rename = "prefixPath")]
    prefix_path: Option<String>,
    league: String,
    #[serde(rename = "hotkeyKey")]
    hotkey_key: Option<String>,
    #[serde(rename = "hotkeyModifiers")]
    hotkey_modifiers: i64,
    #[serde(rename = "quickHotkeyKey")]
    quick_hotkey_key: Option<String>,
    #[serde(rename = "quickHotkeyModifiers")]
    quick_hotkey_modifiers: i64,
    #[serde(rename = "itemCheckHotkeyKey")]
    item_check_hotkey_key: Option<String>,
    #[serde(rename = "itemCheckHotkeyModifiers")]
    item_check_hotkey_modifiers: i64,
    #[serde(rename = "waystoneCheckHotkeyKey")]
    waystone_check_hotkey_key: Option<String>,
    #[serde(rename = "waystoneCheckHotkeyModifiers")]
    waystone_check_hotkey_modifiers: i64,
    #[serde(rename = "isSetupComplete")]
    is_setup_complete: bool,
    #[serde(rename = "autoCopyEnabled")]
    auto_copy_enabled: bool,
    #[serde(rename = "priceHistoryCurrency")]
    price_history_currency: String,
    #[serde(rename = "hasPoesessid")]
    has_poesessid: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            game_path: None,
            log_path: None,
            prefix_path: None,
            league: "Standard".into(),
            hotkey_key: None,
            hotkey_modifiers: 0,
            quick_hotkey_key: None,
            quick_hotkey_modifiers: 0,
            item_check_hotkey_key: None,
            item_check_hotkey_modifiers: 0,
            waystone_check_hotkey_key: None,
            waystone_check_hotkey_modifiers: 0,
            is_setup_complete: false,
            auto_copy_enabled: true,
            price_history_currency: "divine".into(),
            has_poesessid: false,
        }
    }
}

pub struct DataStore {
    path: PathBuf,
    settings: Mutex<Settings>,
}

impl DataStore {
    pub fn new() -> Self {
        Self::open(app_support_dir().join("settings.json"))
    }

    pub fn open(path: PathBuf) -> Self {
        let settings = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path,
            settings: Mutex::new(settings),
        }
    }

    fn read<R>(&self, f: impl FnOnce(&Settings) -> R) -> R {
        let guard = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        f(&guard)
    }

    fn update<R>(&self, f: impl FnOnce(&mut Settings) -> R) -> R {
        let mut guard = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        let out = f(&mut guard);
        self.save(&guard);
        out
    }

    fn save(&self, settings: &Settings) {
        if let Some(dir) = self.path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec_pretty(settings) {
            let _ = fs::write(&self.path, json);
        }
    }

    // MARK: - Game Path

    pub fn game_path(&self) -> Option<String> {
        self.read(|s| s.game_path.clone())
    }

    pub fn set_game_path(&self, value: Option<&str>) {
        self.update(|s| s.game_path = value.map(str::to_owned));
    }

    pub fn log_path(&self) -> Option<String> {
        self.read(|s| s.log_path.clone())
    }

    pub fn set_log_path(&self, value: Option<&str>) {
        self.update(|s| s.log_path = value.map(str::to_owned));
    }

    pub fn prefix_path(&self) -> Option<String> {
        self.read(|s| s.prefix_path.clone())
    }

    pub fn set_prefix_path(&self, value: Option<&str>) {
        self.update(|s| s.prefix_path = value.map(str::to_owned));
    }

    // MARK: - League & Status

    pub fn league(&self) -> String {
        self.read(|s| s.league.clone())
    }

    pub fn set_league(&self, value: &str) {
        self.update(|s| s.league = value.to_owned());
    }

    pub fn is_setup_complete(&self) -> bool {
        self.read(|s| s.is_setup_complete)
    }

    pub fn set_is_setup_complete(&self, value: bool) {
        self.update(|s| s.is_setup_complete = value);
    }

    pub fn auto_copy_enabled(&self) -> bool {
        self.read(|s| s.auto_copy_enabled)
    }

    pub fn set_auto_copy_enabled(&self, value: bool) {
        self.update(|s| s.auto_copy_enabled = value);
    }

    /// Non-secret flag: whether a POESESSID was saved, so Settings never reads the secret store.
    pub fn has_poesessid(&self) -> bool {
        self.read(|s| s.has_poesessid)
    }

    pub fn set_has_poesessid(&self, value: bool) {
        self.update(|s| s.has_poesessid = value);
    }

    /// Reference currency apiId for Price History charts (defaults to divine).
    pub fn price_history_currency(&self) -> String {
        self.read(|s| s.price_history_currency.clone())
    }

    pub fn set_price_history_currency(&self, value: &str) {
        self.update(|s| s.price_history_currency = value.to_owned());
    }

    // MARK: - Hotkeys

    pub fn hotkey(&self) -> HotkeySettings {
        self.read(|s| resolve_hotkey(&s.hotkey_key, s.hotkey_modifiers, HotkeySettings::default))
    }

    pub fn set_hotkey(&self, value: &HotkeySettings) {
        self.update(|s| {
            s.hotkey_key = Some(value.key.clone());
            s.hotkey_modifiers = value.modifiers;
        });
    }

    pub fn quick_trade_hotkey(&self) -> HotkeySettings {
        self.read(|s| {
            resolve_hotkey(
                &s.quick_hotkey_key,
                s.quick_hotkey_modifiers,
                HotkeySettings::quick_trade,
            )
        })
    }

    pub fn set_quick_trade_hotkey(&self, value: &HotkeySettings) {
        self.update(|s| {
            s.quick_hotkey_key = Some(value.key.clone());
            s.quick_hotkey_modifiers = value.modifiers;
        });
    }

    pub fn item_check_hotkey(&self) -> HotkeySettings {
        self.read(|s| {
            resolve_hotkey(
                &s.item_check_hotkey_key,
                s.item_check_hotkey_modifiers,
                HotkeySettings::item_check,
            )
        })
    }

    pub fn set_item_check_hotkey(&self, value: &HotkeySettings) {
        self.update(|s| {
            s.item_check_hotkey_key = Some(value.key.clone());
            s.item_check_hotkey_modifiers = value.modifiers;
        });
    }

    pub fn waystone_check_hotkey(&self) -> HotkeySettings {
        self.read(|s| {
            resolve_hotkey(
                &s.waystone_check_hotkey_key,
                s.waystone_check_hotkey_modifiers,
                HotkeySettings::waystone_check,
            )
        })
    }

    pub fn set_waystone_check_hotkey(&self, value: &HotkeySettings) {
        self.update(|s| {
            s.waystone_check_hotkey_key = Some(value.key.clone());
            s.waystone_check_hotkey_modifiers = value.modifiers;
        });
    }

    // MARK: - Lifecycle

    pub fn save_game_discovery(
        &self,
        game_path: &str,
        log_path: Option<&str>,
        prefix_path: Option<&str>,
    ) {
        self.update(|s| {
            s.game_path = Some(game_path.to_owned());
            s.log_path = log_path.map(str::to_owned);
            s.prefix_path = prefix_path.map(str::to_owned);
            s.is_setup_complete = true;
        });
    }

    pub fn clear_game_path(&self) {
        self.update(|s| {
            s.game_path = None;
            s.log_path = None;
            s.prefix_path = None;
            s.is_setup_complete = false;
        });
    }
}

impl Default for DataStore {
    fn default() -> Self {
        Self::new()
    }
}

fn resolve_hotkey(
    key: &Option<String>,
    modifiers: i64,
    default: fn() -> HotkeySettings,
) -> HotkeySettings {
    match key {
        Some(key) => HotkeySettings {
            key: key.clone(),
            modifiers,
        },
        None => default(),
    }
}
