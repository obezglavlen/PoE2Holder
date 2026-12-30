//! OS-specific glue: accessibility trust, auto-copy key injection, game discovery,
//! folder picker and opening external URLs.

use crate::models::DiscoveryResult;

#[cfg(any(target_os = "macos", target_os = "windows", test))]
const EXECUTABLE_NAMES: [&str; 3] = [
    "PathOfExileSteam.exe",
    "PathOfExile2.exe",
    "PathOfExile2_x64.exe",
];

#[cfg(any(target_os = "windows", test))]
mod windows_path;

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

pub fn is_game_focused() -> bool {
    imp::is_game_focused()
}

pub fn request_accessibility() {
    imp::request_accessibility();
}

pub fn open_accessibility_settings() {
    imp::open_accessibility_settings();
}

pub fn is_input_monitoring_granted() -> bool {
    #[cfg(target_os = "macos")]
    { return macos::is_input_monitoring_granted(); }
    #[cfg(not(target_os = "macos"))]
    { true }
}

pub fn open_input_monitoring_settings() {
    #[cfg(target_os = "macos")]
    macos::open_input_monitoring_settings();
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
    let parsed = parse_https_url(url)?;
    #[cfg(target_os = "windows")]
    return windows::open_url(parsed.as_str());
    #[cfg(not(target_os = "windows"))]
    open_raw(parsed.as_str())
}

fn parse_https_url(url: &str) -> Result<url::Url, String> {
    let invalid = || "Enter a valid HTTPS URL with a host.".to_owned();
    let authority = url.strip_prefix("https://").ok_or_else(invalid)?;
    if authority.starts_with(['/', '\\']) || url.chars().any(char::is_control) {
        return Err(invalid());
    }
    let parsed = url::Url::parse(url).map_err(|_| invalid())?;
    if !parsed.has_host() {
        return Err(invalid());
    }
    Ok(parsed)
}

/// Opens any URL / scheme with the OS handler (only for backend-constructed URLs).
#[cfg(not(target_os = "windows"))]
pub(crate) fn open_raw(target: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut c = std::process::Command::new("open");
        c.arg(target);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_urls_require_https_and_a_valid_host() {
        for invalid in [
            "http://example.com",
            "file:///tmp/test",
            "https://",
            "https:///missing-host",
            "https://bad host",
            "https://example.com/\0",
            "https://example.com/\n",
        ] {
            assert!(parse_https_url(invalid).is_err(), "{invalid:?}");
        }
        let url = "https://example.com/trade?a=1&b=2";
        assert_eq!(parse_https_url(url).unwrap().as_str(), url);
    }
}
