//! Persistent app settings (port of `Services/DataStore.swift`), backed by
//! `<app_support>/Poe2Holder/settings.json` instead of `UserDefaults`.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use poe2holder_core::controller::ControllerBinding;
use poe2holder_core::HotkeySettings;
use serde::{Deserialize, Serialize};

use crate::paths::{app_support_dir, atomic_write};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    #[serde(rename = "controllerBindings")]
    controller_bindings: BTreeMap<String, ControllerBinding>,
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
    #[serde(rename = "autoUpdateEnabled")]
    auto_update_enabled: bool,
    #[serde(rename = "priceHistoryCurrency")]
    price_history_currency: String,
    #[serde(rename = "hasPoesessid")]
    has_poesessid: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            controller_bindings: BTreeMap::new(),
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
            auto_update_enabled: true,
            price_history_currency: "divine".into(),
            has_poesessid: false,
        }
    }
}

pub struct DataStore {
    path: PathBuf,
    settings: Mutex<Settings>,
    warning: Option<String>,
    write_blocked: bool,
}

impl DataStore {
    pub fn new() -> Self {
        Self::open(app_support_dir().join("settings.json"))
    }

    pub fn open(path: PathBuf) -> Self {
        let mut warning = None;
        let mut write_blocked = false;
        let settings = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(settings) => settings,
                Err(error) => {
                    let backup =
                        path.with_extension(format!("invalid-{}.json", uuid::Uuid::new_v4()));
                    let message = match atomic_write(&backup, &bytes) {
                        Ok(()) => format!(
                            "Settings could not be parsed. Defaults loaded. Original saved at {}.",
                            backup.display()
                        ),
                        Err(backup_error) => {
                            write_blocked = true;
                            format!(
                                "Settings could not be parsed ({error}) or backed up ({backup_error}). Saving is disabled."
                            )
                        }
                    };
                    warning = Some(message);
                    Settings::default()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(error) => {
                write_blocked = true;
                warning = Some(format!(
                    "Settings could not be read ({error}). Saving is disabled."
                ));
                Settings::default()
            }
        };
        if let Some(message) = &warning {
            crate::logger::log(message);
        }
        Self {
            path,
            settings: Mutex::new(settings),
            warning,
            write_blocked,
        }
    }

    pub fn warning(&self) -> Option<String> {
        self.warning.clone()
    }

    fn read<R>(&self, f: impl FnOnce(&Settings) -> R) -> R {
        let guard = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        f(&guard)
    }

    fn update(&self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        if self.write_blocked {
            return Err(self
                .warning
                .clone()
                .unwrap_or_else(|| "Saving is disabled.".into()));
        }
        let mut guard = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = guard.clone();
        change(&mut next);
        let json = serde_json::to_vec_pretty(&next)
            .map_err(|error| format!("Could not encode settings: {error}"))?;
        atomic_write(&self.path, &json)
            .map_err(|error| format!("Could not save settings: {error}"))?;
        *guard = next;
        Ok(())
    }

    // MARK: - Game Path

    pub fn controller_bindings(&self) -> BTreeMap<String, ControllerBinding> {
        self.read(|settings| settings.controller_bindings.clone())
    }

    /// Persist the complete validated set atomically, retaining prior settings on failure.
    pub fn set_controller_bindings(
        &self,
        bindings: BTreeMap<String, ControllerBinding>,
    ) -> Result<(), String> {
        const ACTIONS: [&str; 5] = [
            "priceCheck",
            "quickTrade",
            "itemCheck",
            "waystoneCheck",
            "closePanel",
        ];
        for (action, binding) in &bindings {
            if !ACTIONS.contains(&action.as_str()) {
                return Err("Unknown controller action.".into());
            }
            if binding.0.is_empty()
                || binding.0.len() > 4
                || binding
                    .0
                    .iter()
                    .any(|input| input.is_empty() || input.len() > 80)
            {
                return Err("Invalid controller combination.".into());
            }
            if bindings.iter().any(|(other_action, other)| {
                action != other_action && binding.conflicts_with(other)
            }) {
                return Err("Controller combinations cannot overlap.".into());
            }
        }
        self.update(|settings| settings.controller_bindings = bindings)
    }

    pub fn game_path(&self) -> Option<String> {
        self.read(|s| s.game_path.clone())
    }

    pub fn set_game_path(&self, value: Option<&str>) -> Result<(), String> {
        self.update(|s| s.game_path = value.map(str::to_owned))
    }

    pub fn log_path(&self) -> Option<String> {
        self.read(|s| s.log_path.clone())
    }

    pub fn set_log_path(&self, value: Option<&str>) -> Result<(), String> {
        self.update(|s| s.log_path = value.map(str::to_owned))
    }

    pub fn prefix_path(&self) -> Option<String> {
        self.read(|s| s.prefix_path.clone())
    }

    pub fn set_prefix_path(&self, value: Option<&str>) -> Result<(), String> {
        self.update(|s| s.prefix_path = value.map(str::to_owned))
    }

    // MARK: - League & Status

    pub fn league(&self) -> String {
        self.read(|s| s.league.clone())
    }

    pub fn set_league(&self, value: &str) -> Result<(), String> {
        self.update(|s| s.league = value.to_owned())
    }

    pub fn is_setup_complete(&self) -> bool {
        self.read(|s| s.is_setup_complete)
    }

    pub fn set_is_setup_complete(&self, value: bool) -> Result<(), String> {
        self.update(|s| s.is_setup_complete = value)
    }

    pub fn auto_copy_enabled(&self) -> bool {
        self.read(|s| s.auto_copy_enabled)
    }

    pub fn set_auto_copy_enabled(&self, value: bool) -> Result<(), String> {
        self.update(|s| s.auto_copy_enabled = value)
    }

    pub fn auto_update_enabled(&self) -> bool {
        self.read(|s| s.auto_update_enabled)
    }

    pub fn set_auto_update_enabled(&self, value: bool) -> Result<(), String> {
        self.update(|s| s.auto_update_enabled = value)
    }

    /// Non-secret flag: whether a POESESSID was saved, so Settings never reads the secret store.
    pub fn has_poesessid(&self) -> bool {
        self.read(|s| s.has_poesessid)
    }

    pub fn set_has_poesessid(&self, value: bool) -> Result<(), String> {
        self.update(|s| s.has_poesessid = value)
    }

    /// Reference currency apiId for Price History charts (defaults to divine).
    pub fn price_history_currency(&self) -> String {
        self.read(|s| s.price_history_currency.clone())
    }

    pub fn set_price_history_currency(&self, value: &str) -> Result<(), String> {
        self.update(|s| s.price_history_currency = value.to_owned())
    }

    // MARK: - Hotkeys

    pub fn hotkey(&self) -> HotkeySettings {
        self.read(|s| resolve_hotkey(&s.hotkey_key, s.hotkey_modifiers, HotkeySettings::default))
    }

    pub fn set_hotkey(&self, value: &HotkeySettings) -> Result<(), String> {
        self.update(|s| {
            s.hotkey_key = Some(value.key.clone());
            s.hotkey_modifiers = value.modifiers;
        })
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

    pub fn set_quick_trade_hotkey(&self, value: &HotkeySettings) -> Result<(), String> {
        self.update(|s| {
            s.quick_hotkey_key = Some(value.key.clone());
            s.quick_hotkey_modifiers = value.modifiers;
        })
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

    pub fn set_item_check_hotkey(&self, value: &HotkeySettings) -> Result<(), String> {
        self.update(|s| {
            s.item_check_hotkey_key = Some(value.key.clone());
            s.item_check_hotkey_modifiers = value.modifiers;
        })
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

    pub fn set_waystone_check_hotkey(&self, value: &HotkeySettings) -> Result<(), String> {
        self.update(|s| {
            s.waystone_check_hotkey_key = Some(value.key.clone());
            s.waystone_check_hotkey_modifiers = value.modifiers;
        })
    }

    // MARK: - Lifecycle

    pub fn save_game_discovery(
        &self,
        game_path: &str,
        log_path: Option<&str>,
        prefix_path: Option<&str>,
    ) -> Result<(), String> {
        self.update(|s| {
            s.game_path = Some(game_path.to_owned());
            s.log_path = log_path.map(str::to_owned);
            s.prefix_path = prefix_path.map(str::to_owned);
            s.is_setup_complete = true;
        })
    }

    pub fn clear_game_path(&self) -> Result<(), String> {
        self.update(|s| {
            s.game_path = None;
            s.log_path = None;
            s.prefix_path = None;
            s.is_setup_complete = false;
        })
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

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_path() -> PathBuf {
        std::env::temp_dir()
            .join(uuid::Uuid::new_v4().to_string())
            .join("settings.json")
    }

    #[test]
    fn manually_selected_game_and_settings_survive_restart() {
        let path = settings_path();
        let store = DataStore::open(path.clone());
        let game = r"D:\Games\Path of Exile 2";
        let log = r"D:\Games\Path of Exile 2\logs\Client.txt";
        store.save_game_discovery(game, Some(log), None).unwrap();
        store.set_league("Hardcore").unwrap();
        store.set_auto_copy_enabled(false).unwrap();
        drop(store);

        let reopened = DataStore::open(path.clone());
        assert!(reopened.is_setup_complete());
        assert_eq!(reopened.game_path().as_deref(), Some(game));
        assert_eq!(reopened.log_path().as_deref(), Some(log));
        assert_eq!(reopened.league(), "Hardcore");
        assert!(!reopened.auto_copy_enabled());
        assert!(reopened.warning().is_none());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn controller_bindings_persist_and_reject_overlaps() {
        let path = settings_path();
        let store = DataStore::open(path.clone());
        assert!(store.controller_bindings().is_empty());
        let mut bindings = BTreeMap::new();
        bindings.insert(
            "priceCheck".to_owned(),
            ControllerBinding(["a".to_owned(), "left".to_owned()].into_iter().collect()),
        );
        store.set_controller_bindings(bindings.clone()).unwrap();
        assert_eq!(
            DataStore::open(path.clone()).controller_bindings(),
            bindings
        );
        let mut invalid = bindings.clone();
        invalid.insert(
            "itemCheck".to_owned(),
            ControllerBinding(["a".to_owned()].into_iter().collect()),
        );
        assert!(store.set_controller_bindings(invalid).is_err());
        assert_eq!(store.controller_bindings(), bindings);
        let mut with_close = bindings.clone();
        with_close.insert(
            "closePanel".to_owned(),
            ControllerBinding(
                ["rightshoulder".to_owned(), "east".to_owned()]
                    .into_iter()
                    .collect(),
            ),
        );
        store.set_controller_bindings(with_close.clone()).unwrap();
        assert_eq!(
            DataStore::open(path.clone()).controller_bindings(),
            with_close
        );
        let mut conflicting_close = bindings.clone();
        conflicting_close.insert(
            "closePanel".to_owned(),
            ControllerBinding(["a".to_owned()].into_iter().collect()),
        );
        assert!(store.set_controller_bindings(conflicting_close).is_err());
        assert_eq!(store.controller_bindings(), with_close);
        store.set_controller_bindings(bindings.clone()).unwrap();
        let mut unknown = bindings.clone();
        unknown.insert(
            "unexpected".to_owned(),
            ControllerBinding(["b".to_owned()].into_iter().collect()),
        );
        assert!(store.set_controller_bindings(unknown).is_err());
        assert_eq!(
            DataStore::open(path.clone()).controller_bindings(),
            bindings
        );
        store.set_controller_bindings(BTreeMap::new()).unwrap();
        assert!(DataStore::open(path.clone())
            .controller_bindings()
            .is_empty());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn auto_update_defaults_on_and_persists_changes() {
        let path = settings_path();
        let store = DataStore::open(path.clone());
        assert!(store.auto_update_enabled());
        store.set_auto_update_enabled(false).unwrap();
        assert!(!DataStore::open(path.clone()).auto_update_enabled());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn legacy_settings_default_auto_update_on() {
        let path = settings_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, br#"{"league":"Hardcore"}"#).unwrap();
        assert!(DataStore::open(path.clone()).auto_update_enabled());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn failed_write_keeps_last_committed_settings() {
        let path = settings_path();
        let store = DataStore::open(path.clone());
        store.set_league("Hardcore").unwrap();
        assert_eq!(DataStore::open(path.clone()).league(), "Hardcore");

        let original = path.with_extension("original");
        fs::rename(&path, &original).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(store.set_league("Standard").is_err());
        assert_eq!(store.league(), "Hardcore");
        assert_eq!(DataStore::open(original).league(), "Hardcore");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn corrupt_settings_survive_the_next_save() {
        let path = settings_path();
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir).unwrap();
        fs::write(&path, b"{truncated").unwrap();
        let store = DataStore::open(path.clone());
        assert!(store.warning().is_some());
        store.set_league("Hardcore").unwrap();
        let reopened = DataStore::open(path.clone());
        assert_eq!(reopened.league(), "Hardcore");
        assert!(reopened.warning().is_none());
        let backup = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|file| file != &path)
            .unwrap();
        assert_eq!(fs::read(backup).unwrap(), b"{truncated");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unreadable_settings_block_replacement() {
        let path = settings_path();
        fs::create_dir_all(&path).unwrap();
        let store = DataStore::open(path.clone());
        assert!(store.warning().is_some());
        assert!(store.set_league("Hardcore").is_err());
        assert!(path.is_dir());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
