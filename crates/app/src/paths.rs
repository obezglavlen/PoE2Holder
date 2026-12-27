//! Resolves the per-user application support directory.

use std::path::PathBuf;

use directories::BaseDirs;

/// `<app_support>/Poe2Holder`:
/// `~/Library/Application Support/Poe2Holder` on macOS,
/// `%APPDATA%\Poe2Holder` on Windows.
pub fn app_support_dir() -> PathBuf {
    if let Some(base) = BaseDirs::new() {
        return base.data_dir().join("Poe2Holder");
    }
    // shortcut: no home directory discoverable (e.g. env-stripped daemon); writes land next to cwd.
    PathBuf::from("Poe2Holder")
}
