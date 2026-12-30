//! macOS platform glue: ApplicationServices (Accessibility), CoreGraphics (CGEvent),
//! NivoVK / Steam install discovery (port of `Services/NivoVKLocator.swift`).

use std::collections::HashSet;
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicI32, Ordering};

use super::EXECUTABLE_NAMES;
use crate::models::DiscoveryResult;

// MARK: - Accessibility (ApplicationServices)

type CFTypeRef = *const c_void;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: CFTypeRef) -> u8;
    static kAXTrustedCheckOptionPrompt: CFTypeRef;
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementCopyAttributeValue(element: CFTypeRef, attribute: CFTypeRef, value: *mut CFTypeRef) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        num_values: isize,
        key_callbacks: CFTypeRef,
        value_callbacks: CFTypeRef,
    ) -> CFTypeRef;
    fn CFRelease(cf: CFTypeRef);
    static kCFBooleanTrue: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFStringCreateWithCString(allocator: CFTypeRef, value: *const std::ffi::c_char, encoding: u32) -> CFTypeRef;
    fn CFStringGetCString(value: CFTypeRef, buffer: *mut std::ffi::c_char, size: isize, encoding: u32) -> u8;
}

/// Wine may use the same executable for many games. Identify the foreground game by the
/// focused window's accessibility title, and fail closed when that title is unavailable.
pub fn is_game_focused() -> bool {
    use objc2_app_kit::NSWorkspace;
    let Some(app) = NSWorkspace::sharedWorkspace().frontmostApplication() else { return false; };
    if app.processIdentifier() == std::process::id() as i32 || app.isTerminated() { return false; }
    unsafe {
        const UTF8: u32 = 0x08000100;
        let application = AXUIElementCreateApplication(app.processIdentifier());
        if application.is_null() { return false; }
        let focused_key = CFStringCreateWithCString(std::ptr::null(), c"AXFocusedWindow".as_ptr(), UTF8);
        let title_key = CFStringCreateWithCString(std::ptr::null(), c"AXTitle".as_ptr(), UTF8);
        let mut window: CFTypeRef = std::ptr::null();
        let mut title: CFTypeRef = std::ptr::null();
        let ok = !focused_key.is_null() && !title_key.is_null()
            && AXUIElementCopyAttributeValue(application, focused_key, &mut window) == 0
            && !window.is_null()
            && AXUIElementCopyAttributeValue(window, title_key, &mut title) == 0
            && !title.is_null();
        let mut bytes = [0i8; 512];
        let result = ok && CFStringGetCString(title, bytes.as_mut_ptr(), bytes.len() as isize, UTF8) != 0
            && std::ffi::CStr::from_ptr(bytes.as_ptr()).to_string_lossy().trim().eq_ignore_ascii_case("Path of Exile 2");
        if !title.is_null() { CFRelease(title); }
        if !window.is_null() { CFRelease(window); }
        if !focused_key.is_null() { CFRelease(focused_key); }
        if !title_key.is_null() { CFRelease(title_key); }
        CFRelease(application);
        result
    }
}

pub fn is_accessibility_trusted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Prompts once via `AXIsProcessTrustedWithOptions` with `kAXTrustedCheckOptionPrompt = true`.
pub fn request_accessibility() {
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt];
        let values = [kCFBooleanTrue];
        let options = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks as *const _ as CFTypeRef,
            &kCFTypeDictionaryValueCallBacks as *const _ as CFTypeRef,
        );
        if !options.is_null() {
            let _ = AXIsProcessTrustedWithOptions(options);
            CFRelease(options);
        }
    }
}

pub fn open_accessibility_settings() {
    let _ = crate::platform::open_raw(
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
    );
}

pub fn is_input_monitoring_granted() -> bool {
    unsafe { CGPreflightListenEventAccess() }
}

pub fn open_input_monitoring_settings() {
    let _ = crate::platform::open_raw(
        "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent",
    );
}

// MARK: - Auto-copy (CoreGraphics CGEvent)

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightListenEventAccess() -> bool;
    fn CGEventSourceCreate(state_id: i32) -> *mut c_void;
    fn CGEventCreateKeyboardEvent(
        source: *mut c_void,
        virtual_key: u16,
        key_down: bool,
    ) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, event: *mut c_void);
    fn CGEventPostToPid(pid: i32, event: *mut c_void);
}

const CG_EVENT_SOURCE_HID_SYSTEM_STATE: i32 = 1;
const CG_HID_EVENT_TAP: u32 = 0;
const FLAG_CONTROL: u64 = 0x0004_0000;
const FLAG_ALTERNATE: u64 = 0x0008_0000;
const FLAG_COMMAND: u64 = 0x0010_0000;
const KEY_CODE_C: u16 = 8;
const KEY_CODE_CONTROL: u16 = 59;
const KEY_CODE_OPTION: u16 = 58;
const KEY_CODE_COMMAND: u16 = 55;

/// Last non-Poe2Holder app seen frontmost, so the chord still reaches the game when our
/// panel took focus (port of `AutoCopy.lastExternalApp`).
static LAST_EXTERNAL_PID: AtomicI32 = AtomicI32::new(0);

fn resolve_target_pid() -> Option<i32> {
    use objc2_app_kit::NSWorkspace;
    let own_pid = std::process::id() as i32;
    if let Some(app) = NSWorkspace::sharedWorkspace().frontmostApplication() {
        let pid = app.processIdentifier();
        if !app.isTerminated() && pid != own_pid {
            LAST_EXTERNAL_PID.store(pid, Ordering::Relaxed);
            return Some(pid);
        }
    }
    let remembered = LAST_EXTERNAL_PID.load(Ordering::Relaxed);
    (remembered != 0).then_some(remembered)
}

fn activate_target(pid: i32) {
    use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
    let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) else {
        return;
    };
    if !app.isActive() {
        let _ = app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

/// Port of `AutoCopy.sendAdvancedCopy`: Control+Option+Command+C as real key-down/up events
/// (the game needs modifier key events, not just flags), posted to the target app's PID so the
/// copy reaches the game even if our panel was key.
pub fn send_advanced_copy() -> Result<(), String> {
    let target_pid = resolve_target_pid();
    if let Some(pid) = target_pid {
        activate_target(pid);
    }
    unsafe {
        let source = CGEventSourceCreate(CG_EVENT_SOURCE_HID_SYSTEM_STATE);
        let chord = FLAG_CONTROL | FLAG_ALTERNATE | FLAG_COMMAND;
        let control_option = FLAG_CONTROL | FLAG_ALTERNATE;
        let steps: [(u16, bool, u64); 8] = [
            (KEY_CODE_CONTROL, true, FLAG_CONTROL),
            (KEY_CODE_OPTION, true, control_option),
            (KEY_CODE_COMMAND, true, chord),
            (KEY_CODE_C, true, chord),
            (KEY_CODE_C, false, chord),
            (KEY_CODE_COMMAND, false, control_option),
            (KEY_CODE_OPTION, false, FLAG_CONTROL),
            (KEY_CODE_CONTROL, false, 0),
        ];
        for (index, (key, down, flags)) in steps.iter().enumerate() {
            let event = CGEventCreateKeyboardEvent(source, *key, *down);
            if event.is_null() {
                if !source.is_null() {
                    CFRelease(source);
                }
                return Err("Could not create the auto-copy key event.".to_string());
            }
            CGEventSetFlags(event, *flags);
            if let Some(pid) = target_pid {
                CGEventPostToPid(pid, event);
            } else {
                CGEventPost(CG_HID_EVENT_TAP, event);
            }
            CFRelease(event);
            if index + 1 < steps.len() {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        if !source.is_null() {
            CFRelease(source);
        }
    }
    Ok(())
}

/// Pasteboard change counter — detects a copy even when the same item text is copied twice
/// (port of `NSPasteboard.general.changeCount`).
pub fn clipboard_change_count() -> i64 {
    objc2_app_kit::NSPasteboard::generalPasteboard().changeCount() as i64
}

// MARK: - Folder picker

pub fn pick_folder() -> Option<String> {
    let output = Command::new("osascript")
        .args([
            "-e",
            "POSIX path of (choose folder with prompt \"Select the Path of Exile 2 folder\")",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = trimmed.trim_end_matches('/');
    if path.is_empty() {
        Some("/".to_string())
    } else {
        Some(path.to_string())
    }
}

// MARK: - Game discovery (NivoVK / Steam)

const POE2_APP_ID: &str = "2694490";

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn default_prefix() -> PathBuf {
    home_dir().join("Library/Application Support/NivoVK/prefix")
}

pub fn discover() -> Vec<DiscoveryResult> {
    let mut results = Vec::new();

    if let Some(prefix) = std::env::var_os("NIVOVK_PREFIX") {
        if let Some(result) = check_prefix(Path::new(&prefix)) {
            results.push(result);
        }
    }
    if let Some(home) = std::env::var_os("NIVOVK_HOME") {
        if let Some(result) = check_prefix(&Path::new(&home).join("prefix")) {
            results.push(result);
        }
    }
    let default_prefix = default_prefix();
    if let Some(result) = check_prefix(&default_prefix) {
        results.push(result);
    }
    results.extend(scan_nivovk_config());
    results.extend(scan_steam_library(&default_prefix));

    let mut seen: HashSet<String> = HashSet::new();
    results
        .into_iter()
        .filter(|result| seen.insert(result.game_path.clone()))
        .collect()
}

pub fn validate_game_path(path: &str) -> Option<DiscoveryResult> {
    let dir = Path::new(path);
    for name in EXECUTABLE_NAMES {
        if dir.join(name).is_file() {
            return build_result(&infer_prefix(dir), dir, name);
        }
    }
    if let Some(parent) = dir.parent() {
        for name in EXECUTABLE_NAMES {
            if parent.join(name).is_file() {
                return build_result(&infer_prefix(parent), parent, name);
            }
        }
    }
    None
}

fn check_prefix(prefix: &Path) -> Option<DiscoveryResult> {
    let drive_c = prefix.join("drive_c");
    if !drive_c.is_dir() {
        return None;
    }
    let search_paths = [
        drive_c.join("Program Files (x86)/Grinding Gear Games/Path of Exile 2"),
        drive_c.join("Program Files/Grinding Gear Games/Path of Exile 2"),
        drive_c.join("Program Files (x86)/Steam/steamapps/common/Path of Exile 2"),
    ];
    for path in search_paths {
        if let Some(result) = validate_game_path(&path.to_string_lossy()) {
            return Some(result);
        }
    }
    scan_steam_library(prefix).into_iter().next()
}

fn scan_nivovk_config() -> Vec<DiscoveryResult> {
    let config_path = home_dir().join("Library/Application Support/NivoVK/config.json");
    let Ok(data) = fs::read(&config_path) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&data) else {
        return Vec::new();
    };
    let Some(custom) = json.get("custom_games").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut results = Vec::new();
    for entry in custom {
        let Some(name) = entry.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(exe) = entry.get("exe").and_then(|v| v.as_str()) else {
            continue;
        };
        if !name.to_lowercase().contains("path of exile") {
            continue;
        }
        let exe_path = Path::new(exe);
        let Some(game_dir) = exe_path.parent() else {
            continue;
        };
        let executable = exe_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if let Some(result) = build_result(&infer_prefix(game_dir), game_dir, executable) {
            results.push(result);
        }
    }
    results
}

fn scan_steam_library(prefix: &Path) -> Vec<DiscoveryResult> {
    let steamapps = prefix.join("drive_c/Program Files (x86)/Steam/steamapps");
    let manifest = steamapps.join(format!("appmanifest_{POE2_APP_ID}.acf"));
    let Ok(content) = fs::read_to_string(&manifest) else {
        return scan_secondary_libraries(prefix);
    };
    let Some(install_dir) = parse_quoted_value(&content, "installdir") else {
        return Vec::new();
    };
    let game_path = steamapps.join("common").join(install_dir);
    validate_game_path(&game_path.to_string_lossy())
        .into_iter()
        .collect()
}

fn scan_secondary_libraries(prefix: &Path) -> Vec<DiscoveryResult> {
    let steamapps = prefix.join("drive_c/Program Files (x86)/Steam/steamapps");
    let Ok(vdf) = fs::read_to_string(steamapps.join("libraryfolders.vdf")) else {
        return Vec::new();
    };
    let mut results = Vec::new();
    for line in vdf.lines() {
        let trimmed = line.trim();
        let Some(win_path) = parse_quoted_value(trimmed, "path") else {
            continue;
        };
        let posix = wine_path_to_posix(win_path, prefix);
        let lib_steamapps = Path::new(&posix).join("steamapps");
        let manifest = lib_steamapps.join(format!("appmanifest_{POE2_APP_ID}.acf"));
        let Ok(content) = fs::read_to_string(manifest) else {
            continue;
        };
        let Some(install_dir) = parse_quoted_value(&content, "installdir") else {
            continue;
        };
        let game_path = lib_steamapps.join("common").join(install_dir);
        if let Some(result) = validate_game_path(&game_path.to_string_lossy()) {
            results.push(result);
        }
    }
    results
}

fn build_result(prefix: &Path, game_path: &Path, executable: &str) -> Option<DiscoveryResult> {
    if !game_path.is_dir() {
        return None;
    }
    let log_path = game_path.join("logs/Client.txt");
    let prefix_name = prefix
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    Some(DiscoveryResult {
        game_path: game_path.to_string_lossy().into_owned(),
        log_path: Some(log_path.to_string_lossy().into_owned()),
        prefix_path: Some(prefix.to_string_lossy().into_owned()),
        config_path: config_path(prefix).map(|path| path.to_string_lossy().into_owned()),
        executable: executable.to_string(),
        display_name: format!("PoE2 ({executable}) — {prefix_name}"),
    })
}

/// `drive_c/users/<user>/Documents/My Games/Path of Exile 2/poe2_production_Config.ini`.
fn config_path(prefix: &Path) -> Option<PathBuf> {
    const RELATIVE: &str = "Documents/My Games/Path of Exile 2/poe2_production_Config.ini";
    let users = prefix.join("drive_c/users");
    if let Ok(entries) = fs::read_dir(&users) {
        for entry in entries.flatten() {
            if matches!(
                entry.file_name().to_str(),
                Some("Public" | "Default" | "All Users")
            ) {
                continue;
            }
            let candidate = entry.path().join(RELATIVE);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let cross_user = users.join("crossover").join(RELATIVE);
    cross_user.is_file().then_some(cross_user)
}

fn infer_prefix(from: &Path) -> PathBuf {
    let mut current = from.to_path_buf();
    for _ in 0..10 {
        let Some(parent) = current.parent() else {
            break;
        };
        if parent == current || parent == Path::new("/") {
            break;
        }
        if parent.join("drive_c").is_dir() {
            return parent.to_path_buf();
        }
        current = parent.to_path_buf();
    }
    default_prefix()
}

/// Value of a VDF line like `"installdir"    "Path of Exile 2"` (the quoted 4th field).
fn parse_quoted_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let trimmed = line.trim();
    let prefix = format!("\"{key}\"");
    if !trimmed.starts_with(&prefix) {
        return None;
    }
    let parts: Vec<&str> = trimmed.split('"').collect();
    if parts.len() < 4 || parts[3].is_empty() {
        return None;
    }
    Some(parts[3])
}

fn wine_path_to_posix(win_path: &str, prefix: &Path) -> String {
    let p = win_path.replace("\\\\", "/").replace('\\', "/");
    if p.len() < 2 || !p.as_bytes()[1].eq(&b':') {
        return p;
    }
    let drive = p[..1].to_lowercase();
    let rest = p[2..].trim_start_matches('/').to_string();
    let dos_link = prefix.join("dosdevices").join(format!("{drive}:"));
    if let Ok(resolved) = fs::canonicalize(&dos_link) {
        if resolved != dos_link {
            return resolved.join(&rest).to_string_lossy().into_owned();
        }
    }
    if drive == "z" {
        return format!("/{rest}");
    }
    if drive == "c" {
        return prefix
            .join("drive_c")
            .join(rest)
            .to_string_lossy()
            .into_owned();
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vdf_quoted_values() {
        assert_eq!(
            parse_quoted_value("\t\"installdir\"\t\t\"Path of Exile 2\"", "installdir"),
            Some("Path of Exile 2")
        );
        assert_eq!(
            parse_quoted_value("\"path\"    \"C:\\Steam\"", "path"),
            Some("C:\\Steam")
        );
        assert_eq!(parse_quoted_value("\"other\" \"x\"", "path"), None);
    }

    #[test]
    fn validate_game_path_accepts_a_folder_with_the_executable() {
        let dir =
            std::env::temp_dir().join(format!("poe2holder-tauri-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        fs::write(dir.join("PathOfExile2.exe"), b"").unwrap();
        let result = validate_game_path(&dir.to_string_lossy()).expect("valid game path");
        assert_eq!(result.game_path, dir.to_string_lossy());
        assert!(result
            .log_path
            .expect("log path")
            .ends_with("logs/Client.txt"));
        let _ = fs::remove_dir_all(&dir);
    }
}
