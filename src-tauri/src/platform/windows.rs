//! Windows platform glue (initial thin version).

use std::ptr::null;

use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::models::DiscoveryResult;

pub fn is_game_focused() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let window = GetForegroundWindow();
        if window.is_null() { return false; }
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() { return false; }
        let mut buffer = [0u16; 32768];
        let mut len = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut len) != 0;
        CloseHandle(process);
        if !ok { return false; }
        let path = String::from_utf16_lossy(&buffer[..len as usize]);
        path.rsplit(['\\', '/']).next().is_some_and(|name| super::EXECUTABLE_NAMES.iter().any(|expected| name.eq_ignore_ascii_case(expected)))
    }
}

/// Windows has no Accessibility trust prompt; synthesized input is governed by UIPI instead.
pub fn is_accessibility_trusted() -> bool {
    true
}

pub fn request_accessibility() {}

pub fn open_accessibility_settings() {}

pub fn send_advanced_copy() -> Result<(), String> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
        VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    // Wait for the global shortcut's modifiers to be released before sending our chord.
    for _ in 0..100 {
        if [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, b'C' as u16]
            .iter()
            .all(|key| unsafe { GetAsyncKeyState(*key as i32) } >= 0)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, b'C' as u16]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(*key as i32) } < 0)
    {
        return Err("Release the shortcut keys and try auto-copy again.".into());
    }
    let keys = [
        (VK_CONTROL, false),
        (VK_MENU, false),
        (b'C' as u16, false),
        (b'C' as u16, true),
        (VK_MENU, true),
        (VK_CONTROL, true),
    ];
    let inputs: Vec<INPUT> = keys
        .into_iter()
        .map(|(key, up)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: key,
                    wScan: 0,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        })
        .collect();
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if sent != inputs.len() as u32 {
        return Err("Could not send auto-copy to the game. Check that the game and Poe2Holder run at the same privilege level.".into());
    }
    Ok(())
}

pub fn clipboard_change_count() -> i64 {
    unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() as i64 }
}

pub fn discover() -> Vec<DiscoveryResult> {
    use std::path::PathBuf;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY};
    use winreg::RegKey;

    let mut steam_roots = Vec::new();
    let mut game_roots = Vec::new();
    let read_paths = |hive, key: &str, value: &str, destination: &mut Vec<PathBuf>| {
        for view in [KEY_WOW64_32KEY, KEY_WOW64_64KEY] {
            if let Ok(registry) = RegKey::predef(hive).open_subkey_with_flags(key, KEY_READ | view) {
                if let Ok(path) = registry.get_value::<String, _>(value) {
                    if !path.is_empty() {
                        destination.push(PathBuf::from(path));
                    }
                }
            }
        }
    };
    read_paths(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath", &mut steam_roots);
    read_paths(HKEY_LOCAL_MACHINE, r"Software\Valve\Steam", "InstallPath", &mut steam_roots);
    for hive in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        for value in ["InstallLocation", "InstallPath", "Path"] {
            read_paths(hive, r"Software\Grinding Gear Games\Path of Exile 2", value, &mut game_roots);
        }
    }
    for variable in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(root) = std::env::var_os(variable) {
            let root = PathBuf::from(root);
            steam_roots.push(root.join("Steam"));
            game_roots.push(root.join("Grinding Gear Games").join("Path of Exile 2"));
        }
    }
    super::windows_path::discover_from_roots(&steam_roots, &game_roots)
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
