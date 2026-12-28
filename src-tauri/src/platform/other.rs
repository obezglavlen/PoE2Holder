//! Fallback platform glue for platforms other than macOS / Windows (compile-only).

use crate::models::DiscoveryResult;

pub fn is_game_focused() -> bool { false }

pub fn is_accessibility_trusted() -> bool {
    false
}

pub fn request_accessibility() {}

pub fn open_accessibility_settings() {}

pub fn send_advanced_copy() -> Result<(), String> {
    Err(
        "Auto-copy is not supported on this platform. Copy the item in-game, then press Paste."
            .to_string(),
    )
}

/// Auto-copy is unsupported here; no pasteboard change counter.
pub fn clipboard_change_count() -> i64 {
    0
}

pub fn discover() -> Vec<DiscoveryResult> {
    Vec::new()
}

pub fn validate_game_path(_path: &str) -> Option<DiscoveryResult> {
    None
}

pub fn pick_folder() -> Option<String> {
    None
}
