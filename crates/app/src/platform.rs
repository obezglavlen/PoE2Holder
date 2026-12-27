//! Platform integration stubs (Windows Win32 / macOS AppKit).
//!
//! Every function is a placeholder; implement with the OS APIs named in each
//! doc comment when platform services are ported.

/// Global hotkey registration.
pub mod hotkeys {
    /// Register a system-wide hotkey (`key` + modifier bitmask) and return its id.
    ///
    /// Windows: `RegisterHotKey` and dispatch `WM_HOTKEY` from the window message loop.
    /// macOS: Carbon `RegisterEventHotKey` + `InstallEventHandler` (or the `global-hotkey` crate).
    pub fn register(_key: &str, _modifiers: u32) -> Result<u32, String> {
        todo!("hotkeys::register")
    }

    /// Unregister a hotkey previously returned by [`register`].
    ///
    /// Windows: `UnregisterHotKey`.
    /// macOS: `UnregisterEventHotKey`.
    pub fn unregister(_id: u32) -> Result<(), String> {
        todo!("hotkeys::unregister")
    }
}

/// Clipboard access.
pub mod clipboard {
    /// Clipboard change counter, cheap to poll for auto-copy.
    ///
    /// Windows: `GetClipboardSequenceNumber`.
    /// macOS: NSPasteboard `changeCount`.
    pub fn sequence_number() -> u64 {
        todo!("clipboard::sequence_number")
    }

    /// Read Unicode text from the clipboard.
    ///
    /// Windows: `OpenClipboard` + `GetClipboardData(CF_UNICODETEXT)` + `GlobalLock`, `CloseClipboard`.
    /// macOS: NSPasteboard `string(forType: .string)`.
    pub fn read_text() -> Option<String> {
        todo!("clipboard::read_text")
    }

    /// Replace the clipboard contents with Unicode text.
    ///
    /// Windows: `OpenClipboard` + `EmptyClipboard` + `SetClipboardData(CF_UNICODETEXT)`.
    /// macOS: NSPasteboard `clearContents` + `setString(_:forType:)`.
    pub fn set_text(_text: &str) -> Result<(), String> {
        todo!("clipboard::set_text")
    }
}

/// Synthesizing the copy keystroke for auto-copy.
pub mod auto_copy {
    /// Whether the app may synthesize input.
    ///
    /// Windows: always true; optionally check `GetForegroundWindow`.
    /// macOS: `AXIsProcessTrusted()` (Accessibility permission).
    pub fn is_permitted() -> bool {
        todo!("auto_copy::is_permitted")
    }

    /// Send a copy keystroke to the focused window.
    ///
    /// Windows: `SendInput` with Ctrl+C `KEYBDINPUT` events.
    /// macOS: `CGEventCreateKeyboardEvent` + `CGEventPost` with Command+C.
    pub fn copy_selection() -> Result<(), String> {
        todo!("auto_copy::copy_selection")
    }
}

/// Native Path of Exile 2 install discovery (no NivoVK on Windows).
pub mod game_discovery {
    #[derive(Debug, Clone, PartialEq, Eq, Default)]
    pub struct DiscoveryResult {
        pub game_path: String,
        pub log_path: Option<String>,
        pub prefix_path: Option<String>,
    }

    /// Locate the native PoE2 install and its log file.
    ///
    /// Windows: Steam `libraryfolders.vdf` + registry install path + `Content.ggpk` / `Client.log` probes.
    /// macOS: `/Applications/Path of Exile 2.app` and Steam `steamapps` paths.
    pub fn discover() -> Option<DiscoveryResult> {
        todo!("game_discovery::discover")
    }
}
