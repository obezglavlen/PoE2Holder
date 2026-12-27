//! Windows platform glue (initial thin version).

use crate::models::DiscoveryResult;

/// Windows has no Accessibility trust prompt; synthesized input is governed by UIPI instead.
pub fn is_accessibility_trusted() -> bool {
    true
}

pub fn request_accessibility() {}

pub fn open_accessibility_settings() {}

pub fn send_advanced_copy() -> Result<(), String> {
    // todo: inject the copy chord via Win32 SendInput (`INPUT` with `type: INPUT_KEYBOARD`,
    // `KEYBDINPUT { wVk: VK_CONTROL, .. }`, `'C'` down/up with `KEYEVENTF_KEYUP`), targeting the
    // foreground window tracked with `GetForegroundWindow`. Note UIPI: if Path of Exile 2 runs
    // elevated and this app does not, synthesized input is blocked; the app never elevates.
    Err(
        "Auto-copy is not implemented on Windows yet. Copy the item in-game, then press Paste."
            .to_string(),
    )
}

/// Windows has no pasteboard change counter yet; auto-copy is unimplemented there.
pub fn clipboard_change_count() -> i64 {
    0
}

pub fn discover() -> Vec<DiscoveryResult> {
    // todo: probe Steam `libraryfolders.vdf` + `appmanifest_2694490.acf` and the registry install
    // path (`HKLM\SOFTWARE\WOW6432Node\Grinding Gear Games\Path of Exile 2`) for
    // PathOfExileSteam.exe / PathOfExile2.exe and derive `logs\Client.txt`.
    Vec::new()
}

pub fn validate_game_path(_path: &str) -> Option<DiscoveryResult> {
    // todo: accept a folder containing PathOfExileSteam.exe / PathOfExile2.exe.
    None
}

pub fn pick_folder() -> Option<String> {
    let script = "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.FolderBrowserDialog; if ($f.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { $f.SelectedPath }";
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", script])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if path.is_empty() {
        None
    } else {
        Some(path)
    }
}
