//! OS-specific glue: accessibility trust, auto-copy key injection, game discovery,
//! folder picker and opening external URLs.

use crate::models::DiscoveryResult;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as imp;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as imp;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod other;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use other as imp;

pub fn is_accessibility_trusted() -> bool {
    imp::is_accessibility_trusted()
}

pub fn request_accessibility() {
    imp::request_accessibility();
}

pub fn open_accessibility_settings() {
    imp::open_accessibility_settings();
}

/// Sends the in-game advanced-copy key chord to the foreground window.
pub fn send_advanced_copy() -> Result<(), String> {
    imp::send_advanced_copy()
}

/// Pasteboard change counter (monotonic; increments on every clipboard write).
pub fn clipboard_change_count() -> i64 {
    imp::clipboard_change_count()
}

pub fn discover() -> Vec<DiscoveryResult> {
    imp::discover()
}

pub fn validate_game_path(path: &str) -> Option<DiscoveryResult> {
    imp::validate_game_path(path)
}

pub fn pick_folder() -> Option<String> {
    imp::pick_folder()
}

/// Opens an `https://` URL in the default browser; anything else is rejected.
pub fn open_external(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("Only https URLs can be opened.".to_string());
    }
    open_raw(url)
}

/// Opens any URL / scheme with the OS handler (only for backend-constructed URLs).
pub(crate) fn open_raw(target: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut c = std::process::Command::new("open");
        c.arg(target);
        c
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", target]);
        c
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut command = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(target);
        c
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Could not open URL: {error}"))
}
