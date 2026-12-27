use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeySettings {
    pub key: String,
    pub modifiers: i64,
}

impl Default for HotkeySettings {
    fn default() -> Self {
        HotkeySettings {
            key: "d".to_string(),
            modifiers: 1_048_576 | 524_288, // option + control
        }
    }
}

impl HotkeySettings {
    pub fn new(key: impl Into<String>, modifiers: i64) -> Self {
        Self {
            key: key.into(),
            modifiers,
        }
    }

    pub fn quick_trade() -> Self {
        HotkeySettings::new("s", 1_048_576 | 524_288)
    }

    pub fn item_check() -> Self {
        HotkeySettings::new("c", 1_048_576 | 524_288)
    }

    pub fn waystone_check() -> Self {
        HotkeySettings::new("w", 1_048_576 | 524_288)
    }

    pub fn display_for_windows(&self) -> String {
        let mut parts = Vec::new();
        for (flag, label) in [
            (524_288, "Ctrl"),
            (1_048_576, "Alt"),
            (262_144, "Win"),
            (131_072, "Shift"),
        ] {
            if self.modifiers & flag != 0 {
                parts.push(label.to_string());
            }
        }
        parts.push(self.key.to_uppercase());
        parts.join("+")
    }

    pub fn display_string(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.modifiers & 1_048_576 != 0 {
            parts.push("⌥".to_string());
        }
        if self.modifiers & 524_288 != 0 {
            parts.push("⌃".to_string());
        }
        if self.modifiers & 262_144 != 0 {
            parts.push("⌘".to_string());
        }
        if self.modifiers & 131_072 != 0 {
            parts.push("⇧".to_string());
        }
        parts.push(self.key.to_uppercase());
        parts.concat()
    }
}

/// The global hotkey actions the app can register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    PriceCheck = 1,
    QuickTrade = 2,
    ItemCheck = 3,
    WaystoneCheck = 4,
}

impl HotkeyAction {
    pub fn all_cases() -> [HotkeyAction; 4] {
        [
            HotkeyAction::PriceCheck,
            HotkeyAction::QuickTrade,
            HotkeyAction::ItemCheck,
            HotkeyAction::WaystoneCheck,
        ]
    }

    pub fn raw_value(&self) -> u32 {
        *self as u32
    }
}
