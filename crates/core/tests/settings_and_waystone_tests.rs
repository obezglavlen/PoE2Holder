use poe2holder_core::hotkey::{HotkeyAction, HotkeySettings};
use poe2holder_core::item::ItemParser;
use poe2holder_core::waystone::WaystoneAnalyzer;

#[test]
fn test_is_waystone_by_rarity() {
    let text = r#"Waystone (Tier 11)
--------
Area Level: 75"#;
    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.rarity, poe2holder_core::Rarity::Waystone);
    assert!(WaystoneAnalyzer::is_waystone(&item));
}

#[test]
fn test_is_waystone_by_name_containing_waystone() {
    let text = r#"Rarity: Unique
Waystone Band
Gold Ring
--------
Item Level: 80"#;
    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.rarity, poe2holder_core::Rarity::Unique);
    assert!(item.name.to_lowercase().contains("waystone"));
    assert!(WaystoneAnalyzer::is_waystone(&item));
}

#[test]
fn test_non_waystone_is_not_waystone() {
    let text = r#"Rarity: Rare
Doom Loop
Gold Ring
--------
Item Level: 80"#;
    let item = ItemParser::parse(text).unwrap();
    assert!(!WaystoneAnalyzer::is_waystone(&item));
}

#[test]
fn test_default_hotkeys_use_option_control_and_expected_keys() {
    let option_control = 1_048_576 | 524_288;
    let default = HotkeySettings::default();
    assert_eq!(default.key, "d");
    assert_eq!(default.modifiers, option_control);
    assert_eq!(HotkeySettings::quick_trade().key, "s");
    assert_eq!(HotkeySettings::quick_trade().modifiers, option_control);
    assert_eq!(HotkeySettings::item_check().key, "c");
    assert_eq!(HotkeySettings::item_check().modifiers, option_control);
    assert_eq!(HotkeySettings::waystone_check().key, "w");
    assert_eq!(HotkeySettings::waystone_check().modifiers, option_control);
}

#[test]
fn test_display_strings() {
    assert_eq!(HotkeySettings::default().display_string(), "⌥⌃D");
    assert_eq!(HotkeySettings::quick_trade().display_string(), "⌥⌃S");
    assert_eq!(HotkeySettings::item_check().display_string(), "⌥⌃C");
    assert_eq!(HotkeySettings::waystone_check().display_string(), "⌥⌃W");
}

#[test]
fn test_hotkey_action_cases() {
    assert_eq!(
        HotkeyAction::all_cases(),
        [
            HotkeyAction::PriceCheck,
            HotkeyAction::QuickTrade,
            HotkeyAction::ItemCheck,
            HotkeyAction::WaystoneCheck,
        ]
    );
    assert_eq!(HotkeyAction::ItemCheck.raw_value(), 3);
    assert_eq!(HotkeyAction::WaystoneCheck.raw_value(), 4);
}

#[test]
fn windows_hotkeys_show_windows_modifier_names() {
    assert_eq!(
        HotkeySettings::default().display_for_windows(),
        "Ctrl+Alt+D"
    );
    assert_eq!(
        HotkeySettings::new("a", 1_048_576 | 524_288 | 262_144 | 131_072).display_for_windows(),
        "Ctrl+Alt+Win+Shift+A"
    );
    assert_eq!(HotkeySettings::new("z", 0).display_for_windows(), "Z");
}
