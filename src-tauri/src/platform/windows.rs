//! Windows platform glue (initial thin version).

use std::ptr::null;

use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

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

pub use super::windows_path::validate_game_path;

pub fn open_url(url: &str) -> Result<(), String> {
    let target: Vec<u16> = url.encode_utf16().chain([0]).collect();
    // ShellExecuteW receives the URL as one UTF-16 string with no command-line arguments.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            null(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        return Err(format!(
            "Could not open URL (ShellExecuteW error {}).",
            result as isize
        ));
    }
    Ok(())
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
