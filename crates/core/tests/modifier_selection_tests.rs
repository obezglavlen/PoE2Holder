use poe2holder_core::{ItemParser, ModMatcher, ModType, StatEntry};
use std::collections::HashSet;

#[test]
fn spear_selects_damage_and_skill_levels_without_the_rune() {
    let item = ItemParser::parse(
        r#"Item Class: Spears
Rarity: Rare
Grim Impaler
Hunting Spear
--------
Physical Damage: 45-84 (augmented)
Attacks per Second: 1.60 (augmented)
--------
Grants Skill: Spear Throw
--------
10% increased Attack Speed (rune)
--------
+3 to Level of all Melee Skills
120% increased Physical Damage
Adds 10 to 16 Fire Damage
+148 to Accuracy Rating
+25% to Critical Damage Bonus"#,
    )
    .unwrap();
    let matcher = ModMatcher::new();
    matcher.load_stats(&[
        StatEntry::new(
            "explicit.melee",
            "# to Level of all Melee Skills",
            Some("explicit"),
        ),
        StatEntry::new(
            "explicit.physical",
            "#% increased Physical Damage",
            Some("explicit"),
        ),
        StatEntry::new(
            "explicit.critical",
            "#% to Critical Damage Bonus",
            Some("explicit"),
        ),
        StatEntry::new(
            "explicit.accuracy",
            "# to Accuracy Rating (Local)",
            Some("explicit"),
        ),
        StatEntry::new(
            "rune.speed",
            "#% increased Attack Speed (Local)",
            Some("augment"),
        ),
    ]);
    let defaults = matcher.price_modifiers(&item);
    assert_eq!(defaults.enabled_indices, HashSet::from([1, 2, 5]));
    assert_eq!(defaults.rolls[3], None);
}

#[test]
fn ring_uses_resistance_total_and_ignores_low_tier_life() {
    let item = ItemParser::parse(
        r#"Item Class: Rings
Rarity: Rare
Vortex Loop
Sapphire Ring
--------
{ Implicit Modifier — Elemental, Cold, Resistance }
+25(20-30)% to Cold Resistance (implicit)
--------
{ Prefix Modifier "Precise" (Tier: 3) — Attack }
+152(124-167) to Accuracy Rating
{ Prefix Modifier "Hale" (Tier: 6) — Life }
+34(30-39) to maximum Life
{ Suffix Modifier "of the Salamander" (Tier: 7) — Elemental, Fire, Resistance }
+12(11-15)% to Fire Resistance
{ Suffix Modifier "of the Squall" (Tier: 6) — Lightning, Resistance }
+16(16-20)% to Lightning Resistance"#,
    )
    .unwrap();
    let (selected, filters) = item.default_modifier_filters();
    assert_eq!(selected, HashSet::from([1]));
    assert_eq!(filters.total_elemental_resistance, Some(53.0));
    assert_eq!(item.explicit_mods[0].roll_range, Some([124.0, 167.0]));
}

#[test]
fn unique_ranks_variable_rolls_and_skips_flavour_text() {
    let item = ItemParser::parse(
        r#"Item Class: Amulets
Rarity: Unique
Test
Stellar Amulet
--------
+13(10-15) to all Attributes (implicit)
--------
+94(50-100) to all Attributes
+80(60-80) to maximum Life
+2(1-2) to Level of all Spell Skills
-4(-5--3) Physical Damage taken from Attack Hits
--------
Witnessed by the stars,
the oath that sealed fate."#,
    )
    .unwrap();
    assert_eq!(item.explicit_mods.len(), 4);
    assert_eq!(item.explicit_mods[3].roll_range, Some([-5.0, -3.0]));
    assert_eq!(item.default_modifier_filters().0, HashSet::from([1, 2, 3]));
}

#[test]
fn advanced_copy_keeps_groups_and_drops_reminders() {
    let item = ItemParser::parse(
        r#"Item Class: Rings
Rarity: Rare
Doom Loop
Gold Ring
--------
{ Desecrated Modifier "Veiled" (Tier: 1) }
+23(20–25)% to Cold Resistance
(An explanation
on two lines). (enchant)
--------
+17 to maximum Life (rune)
--------
{ Prefix Modifier "Corrupted Blood" (Tier: 2) }
+25 to maximum Life
(Incomplete explanation
+33% to Fire Resistance"#,
    )
    .unwrap();
    assert_eq!(item.desecrated_mods[0].roll_range, Some([20.0, 25.0]));
    assert_eq!(item.rune_mods.len(), 1);
    assert!(item
        .explicit_mods
        .iter()
        .any(|m| m.text == "+33% to Fire Resistance"));
    assert_eq!(item.explicit_mods[0].tier, Some(2));
    let matcher = ModMatcher::new();
    matcher.load_stats(&[
        StatEntry::new("explicit.life", "# to maximum Life", Some("explicit")),
        StatEntry::new("rune.life", "# to maximum Life", Some("augment")),
        StatEntry::new("explicit.cold", "#% to Cold Resistance", Some("explicit")),
        StatEntry::new(
            "desecrated.cold",
            "#% to Cold Resistance",
            Some("desecrated"),
        ),
    ]);
    let (matched, _) = matcher.match_all(&item, None);
    assert_eq!(matched[1].result.stat_id, "rune.life");
    assert_eq!(matched[2].r#type, ModType::Desecrated);
    assert_eq!(matched[2].result.stat_id, "desecrated.cold");
}

#[test]
fn fixed_numbers_and_staff_hash_select_the_correct_template() {
    let item = ItemParser::parse(
        r#"Item Class: Staves
Rarity: Rare
Agony Cry
Pyrophyte Staff
--------
+4 to Level of all Fire Spells
25% more Spell Damage
Every 4 seconds, Recover 4 Life for every 0.2 Life Recovery per second from Regeneration"#,
    )
    .unwrap();
    let matcher = ModMatcher::new();
    matcher.load_stats(&[
        StatEntry::new("explicit.fire", "# to Level of all Fire Spell Skills", Some("explicit")),
        StatEntry::new("explicit.stat_1", "#% more Spell Damage", Some("explicit")),
        StatEntry::new("explicit.stat_2886964002", "#% more Spell Damage", Some("explicit")),
        StatEntry::new("explicit.wrong", "Every 2 seconds, Recover 4 Life for every # Life Recovery per second from Regeneration", Some("explicit")),
        StatEntry::new("explicit.right", "Every 4 seconds, Recover 4 Life for every # Life Recovery per second from Regeneration", Some("explicit")),
    ]);
    let (matched, unmatched) = matcher.match_all(&item, None);
    assert!(unmatched.is_empty());
    assert_eq!(matched[0].result.stat_id, "explicit.fire");
    assert_eq!(matched[1].result.stat_id, "explicit.stat_2886964002");
    assert_eq!(matched[2].result.stat_id, "explicit.right");
    assert_eq!(matched[2].trade_value(), Some(0.2));
}

#[test]
fn waystone_rewards_replace_hazards_and_duplicate_summary_rolls() {
    let item = ItemParser::parse(
        r#"Item Class: Waystones
Rarity: Rare
Test
Waystone (Tier 15)
--------
Monster Pack Size: +12%
Revives Available: 0 (augmented)
--------
12% increased Pack Size in Map
23% increased Rarity of Items found in Map
Monsters deal 21% of Damage as Extra Lightning
Area has patches of Ignited Ground"#,
    )
    .unwrap();
    assert_eq!(item.waystone_pack_size, Some(12));
    assert_eq!(item.default_modifier_filters().0, HashSet::from([1]));
}
