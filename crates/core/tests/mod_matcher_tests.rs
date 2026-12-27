use std::collections::HashSet;

use poe2holder_core::item::{ItemParser, Mod, ParsedItem};
use poe2holder_core::mod_matcher::{ModMatcher, ModType, StatEntry};

fn make_stats() -> Vec<StatEntry> {
    vec![
        StatEntry::new("stat.life", "+# to maximum Life", Some("explicit")),
        StatEntry::new("stat.fire_res", "+#% to Fire Resistance", Some("explicit")),
        StatEntry::new("stat.cold_res", "+#% to Cold Resistance", Some("explicit")),
    ]
}

fn make_item() -> ParsedItem {
    let text = r#"Rarity: Rare
Doom Loop
Gold Ring
--------
Item Level: 80
--------
Explicit Modifiers:
+45 to maximum Life
+32% to Fire Resistance
+28% to Cold Resistance"#;
    ItemParser::parse(text).unwrap()
}

#[test]
fn test_match_all_matches_every_mod() {
    let matcher = ModMatcher::new();
    matcher.load_stats(&make_stats());

    let (matched, unmatched) = matcher.match_all(&make_item(), None);

    let ids: Vec<&str> = matched.iter().map(|m| m.result.stat_id.as_str()).collect();
    assert_eq!(ids, vec!["stat.life", "stat.fire_res", "stat.cold_res"]);
    assert!(unmatched.is_empty());
}

#[test]
fn test_match_all_honours_selected_indices() {
    let matcher = ModMatcher::new();
    matcher.load_stats(&make_stats());

    let selected: HashSet<usize> = [0, 2].into_iter().collect();
    let (matched, unmatched) = matcher.match_all(&make_item(), Some(&selected));

    let ids: Vec<&str> = matched.iter().map(|m| m.result.stat_id.as_str()).collect();
    assert_eq!(ids, vec!["stat.life", "stat.cold_res"]);
    assert!(unmatched.is_empty());
}

#[test]
fn test_match_all_before_load_returns_everything_unmatched() {
    let matcher = ModMatcher::new();
    let item = make_item();

    let (matched, unmatched) = matcher.match_all(&item, None);

    assert!(matched.is_empty());
    assert_eq!(unmatched.len(), item.all_mods().len());
}

#[test]
fn test_typed_mods_matches_all_mods_order() {
    let item = make_item();
    let all_mods = item.all_mods();
    let typed_mods = item.typed_mods();
    let typed_only: Vec<Mod> = typed_mods.iter().map(|(m, _)| m.clone()).collect();
    assert_eq!(typed_only, all_mods);
    assert_eq!(
        typed_mods.iter().map(|(_, t)| *t).collect::<Vec<_>>(),
        vec![ModType::Explicit, ModType::Explicit, ModType::Explicit]
    );
}

// The conditional "per socketed gem" stat is listed first and is longer; the plain stat must win.
fn cold_res_stats() -> Vec<StatEntry> {
    vec![
        StatEntry::new(
            "stat.cold_res_per_gem",
            "+#% to maximum Cold Resistance per blue Socketed Gem",
            Some("explicit"),
        ),
        StatEntry::new("stat.cold_res", "+#% to Cold Resistance", Some("explicit")),
    ]
}

#[test]
fn test_cold_resistance_prefers_plain_stat_over_per_socketed_gem() {
    let matcher = ModMatcher::new();
    matcher.load_stats(&cold_res_stats());

    let mod_ = Mod {
        text: "+24% to Cold Resistance".to_string(),
        tier: None,
        values: vec![24.0],
    };
    let result = matcher.match_mod(&mod_, ModType::Explicit).unwrap();

    assert_eq!(result.stat_id, "stat.cold_res");
}

#[test]
fn test_cold_resistance_fuzzy_score_rejects_per_socketed_gem() {
    let matcher = ModMatcher::new();
    matcher.load_stats(&cold_res_stats());

    // No leading "+", so the numeric-template shortcut does not apply and fuzzy scoring decides.
    let mod_ = Mod {
        text: "24% to Cold Resistance".to_string(),
        tier: None,
        values: vec![24.0],
    };
    let result = matcher.match_mod(&mod_, ModType::Explicit).unwrap();

    assert_eq!(result.stat_id, "stat.cold_res");
    assert_ne!(result.stat_id, "stat.cold_res_per_gem");
}
