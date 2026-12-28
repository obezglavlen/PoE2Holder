use poe2holder_core::item::{derive_property_stats, ItemParser, Rarity};
use poe2holder_core::stat_templates::StatTemplates;
use poe2holder_core::waystone::WaystoneAnalyzer;

#[test]
fn parses_catalyst_quality_and_keeps_quality_type() {
    let text = r#"Item Class: Rings
Rarity: Rare
Agony Eye
Iron Ring
--------
Quality (Fire Modifiers): +40% (augmented)
--------
Item Level: 80
--------
Adds 37 to 57 Fire Damage to Attacks"#;
    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.quality, Some(40));
    assert!(item
        .properties
        .iter()
        .any(|p| p.name == "Quality (Fire Modifiers)"));
    assert!(item
        .explicit_mods
        .iter()
        .any(|m| m.values == vec![37.0, 57.0]));
}


#[test]
fn test_parse_rare_body_armour() {
    let text = r#"Rarity: Rare
Viper Ward
Expert Hexer's Robe
--------
Item Level: 78
Quality: 20
--------
Armour: 487
Energy Shield: 234
--------
Requirements:
Level: 70
Int: 157
--------
Implicit:
Grants 1 Runic Ward per 8 Energy Shield on Equipped Helmet
--------
Explicit Modifiers:
68% increased Armour and Energy Shield
+45 to maximum Life
+72 to maximum Mana
+28% to Cold Resistance
24% increased Rarity of Items found
Regenerate 12.6 Life per second"#;

    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.rarity, Rarity::Rare);
    assert_eq!(item.name, "Viper Ward");
    assert_eq!(item.base_type, "Expert Hexer's Robe");
    assert_eq!(item.item_level, Some(78));
    assert_eq!(item.quality, Some(20));
    assert_eq!(item.armour, Some(487));
    assert_eq!(item.energy_shield, Some(234));
    assert_eq!(item.explicit_mods.len(), 6);
    assert_eq!(item.implicit_mods.len(), 1);
    assert_eq!(item.requirements.len(), 2);
}

#[test]
fn test_parse_unique_item() {
    let text = r#"Rarity: Unique
Goldrim
Leather Cap
--------
Item Level: 42
--------
Evasion Rating: 96
--------
Requirements:
Level: 12
--------
Explicit Modifiers:
+32% to all Elemental Resistances
Reflects 4 Physical Damage to Melee Attackers
+27 to Evasion Rating
10% increased Rarity of Items found"#;

    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.rarity, Rarity::Unique);
    assert_eq!(item.name, "Goldrim");
    assert_eq!(item.base_type, "Leather Cap");
    assert_eq!(item.evasion, Some(96));
    assert_eq!(item.explicit_mods.len(), 4);
}

#[test]
fn test_parse_weapon() {
    let text = r#"Rarity: Rare
Rage Hew
Advanced Barrier Quarterstaff
--------
Item Level: 72
Quality: 16
--------
Physical Damage: 33-77
Elemental Damage: 0-0
Attacks per Second: 1.71
--------
Requirements:
Level: 65
Dex: 96
Int: 46
--------
Explicit Modifiers:
Adds 14 to 33 Physical Damage
47% increased Physical Damage
+35 to Dexterity
24% increased Critical Hit Chance
+13% to Lightning Resistance"#;

    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.rarity, Rarity::Rare);
    assert!(item.dps.is_some());
    assert!(item.physical_dps.is_some());
    assert!(item.attacks_per_second.is_some());
    assert_eq!(item.explicit_mods.len(), 5);
}

#[test]
fn test_parse_damage_ranges_with_unicode_dashes_and_to() {
    for range in ["19-35", "19–35", "19—35", "19−35", "19 to 35"] {
        let text = format!(
            r#"Rarity: Rare
Test Blade
Vaal Blade
--------
Physical Damage: {range}
Elemental Damage: {range}
Attacks per Second: 1.0
Critical Hit Chance: 5%"#
        );
        let item = ItemParser::parse(&text).unwrap();
        assert_eq!(item.physical_damage_min, Some(19), "{range}");
        assert_eq!(item.physical_damage_max, Some(35), "{range}");
        assert_eq!(item.elemental_damage_min, Some(19), "{range}");
        assert_eq!(item.elemental_damage_max, Some(35), "{range}");
        assert_eq!(item.physical_dps, Some(27.0), "{range}");
        assert_eq!(item.elemental_dps, Some(27.0), "{range}");
        assert_eq!(item.dps, Some(54.0), "{range}");
    }
}

#[test]
fn test_parse_waystone() {
    let text = r#"Waystone (Tier 11)
--------
Area Level: 75
--------
Explicit Modifiers:
26% increased Quantity of Items found in this Area
52% increased Rarity of Items found in this Area
20% increased Pack Size
Monsters reflect 13% of Physical Damage
Monsters deal 71% extra Physical Damage as Cold
Monsters have 40% increased Critical Strike Chance"#;

    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.rarity, Rarity::Waystone);
    assert_eq!(item.waystone_tier, Some(11));
    assert_eq!(item.waystone_area_level, Some(75));
    assert_eq!(item.explicit_mods.len(), 6);
}

#[test]
fn test_parse_with_advanced_tiers() {
    let text = r#"Rarity: Rare
Doom Loop
Expert Ring
--------
Item Level: 82
--------
Explicit Modifiers:
Adds 6 to 14 Physical Damage to Attacks (Tier: 4)
+47 to maximum Life (Tier: 2)
+32% to Fire Resistance (Tier: 5)"#;

    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.explicit_mods.len(), 3);
    let life_mod = item
        .explicit_mods
        .iter()
        .find(|m| m.text.contains("maximum Life"))
        .unwrap();
    assert_eq!(life_mod.tier, Some(2));
}

#[test]
fn test_derive_property_stats_from_property_rows() {
    let props: Vec<(String, Vec<Vec<String>>)> = vec![
        (
            "Physical Damage".into(),
            vec![vec!["10-20".into(), "1".into()]],
        ),
        (
            "Elemental Damage".into(),
            vec![
                vec!["5-10".into(), "1".into()],
                vec!["2-4".into(), "1".into()],
            ],
        ),
        (
            "Attacks per Second".into(),
            vec![vec!["1.5".into(), "1".into()]],
        ),
        ("Armour".into(), vec![vec!["487".into(), "1".into()]]),
        ("Evasion Rating".into(), vec![vec!["96".into(), "1".into()]]),
        ("Energy Shield".into(), vec![vec!["30".into(), "1".into()]]),
        ("Runic Ward".into(), vec![vec!["12".into(), "1".into()]]),
        ("Block Chance".into(), vec![vec!["25%".into(), "1".into()]]),
        ("Spirit".into(), vec![vec!["100".into(), "1".into()]]),
        (
            "Critical Hit Chance".into(),
            vec![vec!["5.5%".into(), "1".into()]],
        ),
        ("Waystone Tier".into(), vec![vec!["11".into(), "1".into()]]),
        ("Area Level".into(), vec![vec!["75".into(), "1".into()]]),
    ];
    let derived = derive_property_stats(
        props
            .iter()
            .map(|(name, values)| (name.as_str(), values.as_slice())),
    );
    assert_eq!(derived.physical_damage_min, Some(10));
    assert_eq!(derived.physical_damage_max, Some(20));
    assert_eq!(derived.elemental_damage_min, Some(7));
    assert_eq!(derived.elemental_damage_max, Some(14));
    assert_eq!(derived.physical_dps, Some(22.5));
    assert_eq!(derived.elemental_dps, Some((7.0 + 14.0) / 2.0 * 1.5));
    assert_eq!(derived.dps, Some((10.0 + 7.0 + 20.0 + 14.0) / 2.0 * 1.5));
    assert_eq!(derived.armour, Some(487));
    assert_eq!(derived.evasion, Some(96));
    assert_eq!(derived.energy_shield, Some(30));
    assert_eq!(derived.ward, Some(12));
    assert_eq!(derived.block_chance, Some(25));
    assert_eq!(derived.spirit, Some(100));
    assert_eq!(derived.crit_chance, Some(5.5));
    assert_eq!(derived.waystone_tier, Some(11));
    assert_eq!(derived.waystone_area_level, Some(75));
}

#[test]
fn test_derive_property_stats_zero_ranges_stay_zero() {
    let props = vec![(
        "Physical Damage".to_string(),
        vec![vec!["0-0".to_string(), "1".to_string()]],
    )];
    let derived = derive_property_stats(
        props
            .iter()
            .map(|(name, values)| (name.as_str(), values.as_slice())),
    );
    assert_eq!(derived.physical_damage_min, Some(0));
    assert_eq!(derived.physical_damage_max, Some(0));
    assert_eq!(derived.physical_dps, None);
    assert_eq!(derived.dps, None);
}

#[test]
fn test_parse_currency() {
    let text = r#"Rarity: Currency
Chaos Orb
--------
Stack Size: 20/20"#;

    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.rarity, Rarity::Currency);
    assert_eq!(item.name, "Chaos Orb");
}

#[test]
fn test_parse_item_class() {
    let text = r#"Item Class: Body Armours
Rarity: Rare
Viper Ward
Expert Hexer's Robe
--------
Item Level: 78"#;

    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.item_class.as_deref(), Some("Body Armours"));
    assert_eq!(item.name, "Viper Ward");
    assert_eq!(item.base_type, "Expert Hexer's Robe");
}

#[test]
fn test_parse_empty_text() {
    assert!(ItemParser::parse("").is_none());
    assert!(ItemParser::parse("not an item").is_none());
    assert!(ItemParser::parse("Meeting notes\nCall the team").is_none());
    assert!(ItemParser::parse("Waystone strategy\nBuy more maps").is_none());
}

#[test]
fn test_parse_class_without_rarity() {
    let item = ItemParser::parse("Item Class: Rings\nDream Fragments\nSapphire Ring").unwrap();
    assert_eq!(item.rarity, Rarity::Unique);
    assert_eq!(item.base_type, "Sapphire Ring");

    let item = ItemParser::parse("Dream Fragments\nSapphire Ring\n--------\nItem Level: 80").unwrap();
    assert_eq!(item.rarity, Rarity::Unique);
    assert_eq!(item.item_level, Some(80));
}

#[test]
fn test_parse_waystone_v1_real_format() {
    let text = r#"Item Class: Waystones
Rarity: Rare
Abandoned Bearings
Waystone (Tier 15)
--------
Monster Level: 79
Revives Available: 0 (augmented)
Item Rarity: +37% (augmented)
Pack Size: +9% (augmented)
Monster Rarity: +23% (augmented)
Monster Effectiveness: +44% (augmented)
Waystone Drop Chance: +125% (augmented)
--------
Item Level: 80
--------
{ Prefix Modifier "Tough" (Tier: 1) }
25(20-25)% more Monster Life
{ Prefix Modifier "Impacting" (Tier: 1) }
Monsters have 98(90-100)% increased Stun Buildup
{ Prefix Modifier "Fleeting" (Tier: 1) }
Monsters have 10(10-15)% increased Attack, Cast and Movement Speed
{ Prefix Modifier "Infernal" (Tier: 1) }
Monsters deal 17(15-19)% of Damage as Extra Fire
{ Suffix Modifier "of Overpowering" (Tier: 1) }
Monster have 111(100-119)% increased Elemental Ailment Application
{ Suffix Modifier "of the Prism" (Tier: 1) }
+32(30-34)% Monster Elemental Resistances
{ Suffix Modifier "of Flames" (Tier: 1) }
Area has patches of Ignited Ground
{ Suffix Modifier "of Fatigue" (Tier: 1) }
Players have 25(30-25)% less Cooldown Recovery Rate
--------
Can be used in a Map Device, allowing you to enter a Map. Waystones can only be used once.
--------
Corrupted"#;

    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.rarity, Rarity::Waystone);
    assert_eq!(item.name, "Abandoned Bearings");
    assert_eq!(item.base_type, "Waystone (Tier 15)");
    assert_eq!(item.waystone_tier, Some(15));
    assert_eq!(item.waystone_monster_level, Some(79));
    assert_eq!(item.waystone_revives, Some(0));
    assert_eq!(item.waystone_rarity, Some(37));
    assert_eq!(item.waystone_pack_size, Some(9));
    assert_eq!(item.waystone_monster_rarity, Some(23));
    assert_eq!(item.waystone_monster_effectiveness, Some(44));
    assert_eq!(item.waystone_drop_chance, Some(125));
    assert_eq!(item.item_level, Some(80));
    assert!(item.corrupted);
    assert_eq!(item.explicit_mods.len(), 8);
    assert!(!item.explicit_mods.iter().any(|m| m.text
        .contains("Can be used in a Map Device")
        || m.text.contains("Waystones can only be used once")));

    let analysis = WaystoneAnalyzer::analyze(text).unwrap();
    assert_eq!(analysis.tier, Some(15));
    assert_eq!(analysis.area_level, Some(79));
    assert_eq!(analysis.rarity, Some(37));
    assert_eq!(analysis.pack_size, Some(9));
    assert_eq!(analysis.mods.len(), 8);
    assert!(analysis.mods.iter().any(|m| m.text.contains("Ignited Ground")));
    assert!(analysis.warnings.iter().any(|w| w.contains("Ignited Ground")));
    assert!(analysis
        .warnings
        .iter()
        .any(|w| w.contains("Elemental Ailment Application")));
}

#[test]
fn test_parse_magic_waystone_single_line() {
    let text = r#"Item Class: Waystones
Rarity: Magic
Shattering Waystone (Tier 2) of Flames
--------
Revives Available: 4 (augmented)
Monster Rarity: +19% (augmented)
--------
Explicit Modifiers:
20% increased Quantity of Items found in this Area"#;

    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.rarity, Rarity::Waystone);
    assert_eq!(item.waystone_tier, Some(2));
    assert_eq!(item.waystone_revives, Some(4));
    assert_eq!(item.waystone_monster_rarity, Some(19));
    assert_eq!(item.explicit_mods.len(), 1);
}

#[test]
fn test_unknown_section_header_is_not_a_mod() {
    let text = r#"Rarity: Rare
Viper Ward
Expert Hexer's Robe
--------
Item Level: 78
--------
Explicit Modifiers:
Monster Mods:
+40 to maximum Life"#;

    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.explicit_mods.len(), 1);
    assert_eq!(item.explicit_mods[0].text, "+40 to maximum Life");
    assert!(!item.all_mods().iter().any(|m| m.text.contains("Monster Mods")));
}

#[test]
fn test_parse_hybrid_two_line_modifier_stays_separate() {
    let text = r#"Item Class: Helmets
Rarity: Rare
Doom Crown
Expert Hexer's Crown
--------
Item Level: 80
--------
{ Prefix Modifier "Bishop's" (Tier: 3) — Life, Defences }
27(27-32)% increased Energy Shield
+31(26-32) to maximum Life
{ Suffix Modifier "of the Prism" (Tier: 4) }
+12(10-15)% to all Elemental Resistances"#;

    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.explicit_mods.len(), 3);
    assert_eq!(item.explicit_mods[0].text, "27% increased Energy Shield");
    assert_eq!(item.explicit_mods[0].tier, Some(3));
    assert_eq!(item.explicit_mods[1].text, "+31 to maximum Life");
    assert_eq!(item.explicit_mods[1].tier, Some(3));
    assert_eq!(
        item.explicit_mods[2].text,
        "+12% to all Elemental Resistances"
    );
    assert_eq!(item.explicit_mods[2].tier, Some(4));
}

#[test]
fn test_parse_bloodletting_dagger_wrapped_implicit_advanced() {
    let text = r#"Item Class: Daggers
Rarity: Rare
Bloodletting
Bloodletting Dagger
--------
Physical Damage: 13-34
Critical Hit Chance: 15.00%
Attacks per Second: 1.70
--------
Item Level: 80
--------
{ Implicit Modifier }
Ambushing Hits with this Weapon inflict Corrupted Blood on
Hit equal to 33(21-37)% of Damage dealt
--------
{ Prefix Modifier "Hale" (Tier: 3) — Life }
+45(40-49) to maximum Life"#;

    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.implicit_mods.len(), 1);
    assert_eq!(
        item.implicit_mods[0].text,
        "Ambushing Hits with this Weapon inflict Corrupted Blood on Hit equal to 33% of Damage dealt"
    );
    assert_eq!(item.implicit_mods[0].values, vec![33.0]);
    assert_eq!(item.explicit_mods.len(), 1);
}

#[test]
fn test_parse_bloodletting_dagger_wrapped_implicit_simple() {
    let text = r#"Rarity: Rare
Bloodletting
Bloodletting Dagger
--------
Item Level: 80
--------
Implicit:
Ambushing Hits with this Weapon inflict Corrupted Blood on
Hit equal to 33% of Damage dealt
--------
Explicit Modifiers:
+45 to maximum Life
+30% to Cold Resistance"#;

    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.implicit_mods.len(), 1);
    assert_eq!(
        item.implicit_mods[0].text,
        "Ambushing Hits with this Weapon inflict Corrupted Blood on Hit equal to 33% of Damage dealt"
    );
    assert_eq!(item.explicit_mods.len(), 2);
}

#[test]
fn test_stat_templates_segment_wrapped_vs_hybrid() {
    let templates = StatTemplates::shared();
    templates.update(&[
        "#% increased Energy Shield".to_string(),
        "# to maximum Life".to_string(),
        "Ambushing Hits with this Weapon inflict Corrupted Blood on Hit equal to #% of Damage dealt"
            .to_string(),
    ]);

    let hybrid = templates.segment(&[
        "27% increased Energy Shield".to_string(),
        "+31 to maximum Life".to_string(),
    ]);
    assert_eq!(hybrid.len(), 2);

    let wrapped = templates.segment(&[
        "Ambushing Hits with this Weapon inflict Corrupted Blood on".to_string(),
        "Hit equal to 33% of Damage dealt".to_string(),
    ]);
    assert_eq!(wrapped.len(), 1);
    assert_eq!(
        wrapped[0].join(" "),
        "Ambushing Hits with this Weapon inflict Corrupted Blood on Hit equal to 33% of Damage dealt"
    );
}

#[test]
fn parses_craft_of_exile_normal_item_base() {
    let text = r#"Item Class: Dagger
Rarity: Normal
Crafted Item
Ornate Knife
--------
Critical Hit Chance: 15.00%
Attacks per Second: 1.60
--------
Requirements:
Level: 77
Dex: 98
Int: 78
--------
Item Level: 100
--------
{ Implicit Modifier }
Damage of Ambushing Hits with this weapon is Lucky
--------"#;
    let item = ItemParser::parse(text).unwrap();
    assert_eq!(item.rarity, Rarity::Normal);
    assert_eq!(item.name, "Ornate Knife");
    assert_eq!(item.base_type, "Ornate Knife");
    assert_eq!(item.item_level, Some(100));
}
