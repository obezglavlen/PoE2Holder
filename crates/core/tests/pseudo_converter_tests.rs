use std::collections::{HashMap, HashSet};

use regex::Regex;

use poe2holder_core::item::{Mod, ParsedItem, Rarity};
use poe2holder_core::mod_matcher::{MatchResult, ModMatch, ModType};
use poe2holder_core::pseudo::{resistance_totals, PseudoConverter, ResistanceTotals};

fn numbers_in(text: &str) -> Vec<f64> {
    let re = Regex::new(r"-?\d+(?:\.\d+)?").unwrap();
    re.find_iter(text)
        .filter_map(|m| m.as_str().parse::<f64>().ok())
        .collect()
}

fn make_match(text: &str, r#type: ModType, confidence: f64) -> ModMatch {
    ModMatch {
        index: 0,
        r#mod: Mod {
            text: text.to_string(),
            tier: None,
            roll_range: None,
            values: numbers_in(text),
        },
        result: MatchResult {
            stat_id: "explicit.test".to_string(),
            confidence,
            text: text.to_string(),
        },
        r#type,
    }
}

fn explicit(text: &str) -> ModMatch {
    make_match(text, ModType::Explicit, 1.0)
}

#[test]
fn item_implicit_is_counted_in_pseudos_without_becoming_a_selected_filter() {
    let mut item = ParsedItem::new(Rarity::Rare, "Test", "Topaz Ring");
    let implicit = make_match("+24% to Lightning Resistance", ModType::Implicit, 1.0);
    item.implicit_mods.push(implicit.r#mod.clone());
    let selected = explicit("+14% to all Elemental Resistances");
    item.explicit_mods.push(selected.r#mod.clone());
    let matched = vec![implicit, selected];
    let conversion = PseudoConverter::convert_for_item(&matched, None, &item);
    let range = |id: &str| {
        conversion
            .pseudo_filters
            .iter()
            .find(|f| f.id == id)
            .unwrap()
            .value
            .as_ref()
            .unwrap()
    };
    assert_eq!(
        range("pseudo.pseudo_total_lightning_resistance").min,
        Some(34.0)
    );
    assert_eq!(
        range("pseudo.pseudo_total_lightning_resistance").max,
        Some(46.0)
    );
    assert_eq!(
        range("pseudo.pseudo_total_elemental_resistance").min,
        Some(59.0)
    );
    assert_eq!(
        range("pseudo.pseudo_total_elemental_resistance").max,
        Some(80.0)
    );
    assert_eq!(conversion.consumed_indices, [1].into_iter().collect());

    // The implicit still contributes when its own filter is unchecked or unmatched.
    let without_implicit = PseudoConverter::convert_for_item(&matched[1..], None, &item);
    assert_eq!(without_implicit.pseudo_filters, conversion.pseudo_filters);
    assert!(
        PseudoConverter::convert_for_item(&matched[..1], None, &item)
            .pseudo_filters
            .is_empty()
    );
}

#[test]
fn implicit_penalties_are_subtracted_and_local_es_is_not_added() {
    let mut item = ParsedItem::new(Rarity::Rare, "Test", "Test");
    item.implicit_mods
        .push(make_match("-10% to Cold Resistance", ModType::Implicit, 1.0).r#mod);
    let cold = explicit("+40% to Cold Resistance");
    let conversion = PseudoConverter::convert_for_item(&[cold], None, &item);
    let cold_range = conversion
        .pseudo_filters
        .iter()
        .find(|f| f.id == "pseudo.pseudo_total_cold_resistance")
        .unwrap()
        .value
        .as_ref()
        .unwrap();
    assert_eq!(cold_range.min, Some(27.0));
    assert_eq!(cold_range.max, Some(36.0));

    item.energy_shield = Some(100);
    item.implicit_mods =
        vec![make_match("+20 to maximum Energy Shield", ModType::Implicit, 1.0).r#mod];
    let global = explicit("+50 to maximum Energy Shield");
    let conversion = PseudoConverter::convert_for_item(&[global], None, &item);
    assert_eq!(
        conversion.pseudo_filters[0].value.as_ref().unwrap().max,
        Some(60.0)
    );
}

#[test]
fn attribute_pseudo_includes_implicit_and_explicit_totals() {
    let mut item = ParsedItem::new(Rarity::Rare, "Test", "Jade Amulet");
    item.implicit_mods
        .push(make_match("+12 to Dexterity", ModType::Implicit, 1.0).r#mod);
    let matched = vec![
        explicit("+22 to all Attributes"),
        explicit("+39 to Dexterity"),
    ];
    item.explicit_mods = matched.iter().map(|m| m.r#mod.clone()).collect();
    let conversion = PseudoConverter::convert_for_item(&matched, None, &item);
    let dexterity = conversion
        .pseudo_filters
        .iter()
        .find(|f| f.id == "pseudo.pseudo_total_dexterity")
        .unwrap()
        .value
        .as_ref()
        .unwrap();
    assert_eq!((dexterity.min, dexterity.max), (Some(65.0), Some(88.0)));

    let unselected = PseudoConverter::convert_for_item(&matched[1..], None, &item);
    let dexterity = unselected
        .pseudo_filters
        .iter()
        .find(|f| f.id == "pseudo.pseudo_total_dexterity")
        .unwrap()
        .value
        .as_ref()
        .unwrap();
    assert_eq!((dexterity.min, dexterity.max), (Some(65.0), Some(88.0)));
}

#[test]
fn pseudo_totals_include_unselected_and_unmatched_item_mods_once() {
    let mut item = ParsedItem::new(Rarity::Rare, "Test", "Ring");
    item.explicit_mods = vec![
        explicit("+14% to all Elemental Resistances").r#mod,
        explicit("+30% to Cold Resistance").r#mod,
        explicit("+17% to Fire and Chaos Resistances").r#mod,
    ];
    let selected = vec![explicit("+14% to all Elemental Resistances")];
    let conversion = PseudoConverter::convert_for_item(&selected, None, &item);
    let range = |id: &str| {
        conversion
            .pseudo_filters
            .iter()
            .find(|f| f.id == id)
            .unwrap()
            .value
            .as_ref()
            .unwrap()
    };
    assert_eq!(
        (
            range("pseudo.pseudo_total_cold_resistance").min,
            range("pseudo.pseudo_total_cold_resistance").max
        ),
        (Some(39.0), Some(53.0))
    );
    assert_eq!(
        (
            range("pseudo.pseudo_total_elemental_resistance").min,
            range("pseudo.pseudo_total_elemental_resistance").max
        ),
        (Some(80.0), Some(107.0))
    );
    assert_eq!(conversion.consumed_indices, [0].into_iter().collect());
    assert!(!conversion
        .pseudo_ids
        .contains(&"pseudo.pseudo_total_chaos_resistance".to_string()));
}

#[test]
fn ambiguous_pseudo_contribution_falls_back_to_original_selected_mods() {
    let mut item = ParsedItem::new(Rarity::Rare, "Test", "Ring");
    let selected = explicit("+40% to Cold Resistance");
    item.explicit_mods = vec![
        selected.r#mod.clone(),
        explicit("+10% to Cold Resistance per Socket").r#mod,
    ];
    let result = PseudoConverter::convert_for_item(&[selected], None, &item);
    assert!(result.pseudo_filters.is_empty());
    assert!(result.consumed_indices.is_empty());
}

#[test]
fn duplicate_selected_mods_are_counted_once_each() {
    let mut item = ParsedItem::new(Rarity::Rare, "Test", "Ring");
    let selected = explicit("+10 to maximum Life");
    item.explicit_mods = vec![selected.r#mod.clone(), selected.r#mod.clone()];
    let result = PseudoConverter::convert_for_item(&[selected], None, &item);
    let range = result.pseudo_filters[0].value.as_ref().unwrap();
    assert_eq!((range.min, range.max), (Some(18.0), Some(24.0)));
}

#[test]
fn dual_resistance_mod_contributes_to_selected_chaos_pseudo() {
    let mut item = ParsedItem::new(Rarity::Rare, "Test", "Amber Amulet");
    let selected = explicit("+16% to Chaos Resistance");
    item.explicit_mods.push(selected.r#mod.clone());
    item.corrupted_mods
        .push(explicit("+17% to Fire and Chaos Resistances").r#mod);
    let result = PseudoConverter::convert_for_item(&[selected], None, &item);
    let range = result
        .pseudo_filters
        .iter()
        .find(|f| f.id == "pseudo.pseudo_total_chaos_resistance")
        .unwrap()
        .value
        .as_ref()
        .unwrap();
    assert_eq!((range.min, range.max), (Some(29.0), Some(40.0)));
}

#[test]
fn dual_attributes_are_included_even_when_unselected() {
    for (text, first, second) in [
        ("+12 to Strength and Dexterity", "strength", "dexterity"),
        (
            "+12 to Strength and Intelligence",
            "strength",
            "intelligence",
        ),
        (
            "+12 to Dexterity and Intelligence",
            "dexterity",
            "intelligence",
        ),
    ] {
        let mut item = ParsedItem::new(Rarity::Rare, "Test", "Amulet");
        let selected = explicit("+20 to all Attributes");
        item.explicit_mods = vec![selected.r#mod.clone(), explicit(text).r#mod];
        let result = PseudoConverter::convert_for_item(&[selected], None, &item);
        for stat in [first, second] {
            let id = format!("pseudo.pseudo_total_{stat}");
            let range = result
                .pseudo_filters
                .iter()
                .find(|f| f.id == id)
                .unwrap()
                .value
                .as_ref()
                .unwrap();
            assert_eq!((range.min, range.max), (Some(28.0), Some(39.0)), "{text}");
        }
    }
}

#[test]
fn all_attributes_and_dual_attributes_match_trade_totals() {
    let mut item = ParsedItem::new(Rarity::Rare, "Test", "Solar Amulet");
    let selected = explicit("+18 to all Attributes");
    item.explicit_mods = vec![
        selected.r#mod.clone(),
        explicit("+9 to Strength and Dexterity").r#mod,
    ];
    let result = PseudoConverter::convert_for_item(&[selected], None, &item);
    for (stat, bounds) in [
        ("strength", (24.0, 33.0)),
        ("dexterity", (24.0, 33.0)),
        ("intelligence", (16.0, 22.0)),
    ] {
        let id = format!("pseudo.pseudo_total_{stat}");
        let range = result
            .pseudo_filters
            .iter()
            .find(|f| f.id == id)
            .unwrap()
            .value
            .as_ref()
            .unwrap();
        assert_eq!((range.min, range.max), (Some(bounds.0), Some(bounds.1)));
    }
}

#[test]
fn wrapped_ambiguous_lines_and_energy_shield_modifiers_trigger_fallback() {
    for text in [
        "Gain 10% of maximum\nLife as Extra Energy Shield",
        "20% increased Energy Shield",
        "20% increased Armour, Evasion and Energy Shield",
    ] {
        let mut item = ParsedItem::new(Rarity::Rare, "Test", "Ring");
        let selected = explicit("+50 to maximum Life");
        item.explicit_mods = vec![selected.r#mod.clone(), explicit(text).r#mod];
        let result = PseudoConverter::convert_for_item(&[selected], None, &item);
        assert!(result.pseudo_filters.is_empty(), "{text}");
        assert!(result.consumed_indices.is_empty(), "{text}");
    }
}

#[test]
fn wrapped_plain_stats_are_parsed_without_changing_sign() {
    let mut item = ParsedItem::new(Rarity::Rare, "Test", "Ring");
    let selected = explicit("+40% to Cold Resistance");
    item.explicit_mods = vec![
        selected.r#mod.clone(),
        explicit("-10% to Cold\nResistance").r#mod,
    ];
    let result = PseudoConverter::convert_for_item(&[selected], None, &item);
    let range = result
        .pseudo_filters
        .iter()
        .find(|f| f.id == "pseudo.pseudo_total_cold_resistance")
        .unwrap()
        .value
        .as_ref()
        .unwrap();
    assert_eq!((range.min, range.max), (Some(27.0), Some(36.0)));
}

#[test]
fn energy_shield_recharge_does_not_suppress_life_pseudo() {
    let mut item = ParsedItem::new(Rarity::Rare, "Test", "Ring");
    let selected = explicit("+50 to maximum Life");
    item.explicit_mods = vec![
        selected.r#mod.clone(),
        explicit("20% increased Energy Shield Recharge Rate").r#mod,
    ];
    let result = PseudoConverter::convert_for_item(&[selected], None, &item);
    assert!(result
        .pseudo_ids
        .contains(&"pseudo.pseudo_total_life".to_string()));
}

#[test]
fn increased_maximum_energy_shield_uses_trade_pseudo_without_global_hybrid() {
    let mut item = ParsedItem::new(Rarity::Rare, "Test", "Amber Amulet");
    let selected = explicit("60% increased maximum Energy Shield");
    item.explicit_mods.push(selected.r#mod.clone());
    item.crafted_mods
        .push(explicit("32% increased Global Armour, Evasion and Energy Shield").r#mod);
    let available = HashSet::from(["pseudo.pseudo_increased_energy_shield".to_string()]);
    let result = PseudoConverter::convert_for_item(&[selected], Some(&available), &item);
    let range = result.pseudo_filters[0].value.as_ref().unwrap();
    assert_eq!(
        result.pseudo_filters[0].id,
        "pseudo.pseudo_increased_energy_shield"
    );
    assert_eq!((range.min, range.max), (Some(54.0), Some(72.0)));
}

#[test]
fn movement_speed_uses_trade_pseudo_and_conditional_modifiers_fall_back() {
    let mut item = ParsedItem::new(Rarity::Rare, "Test", "Lattice Sandals");
    let selected = explicit("10% increased Movement Speed");
    item.explicit_mods.push(selected.r#mod.clone());
    let available = HashSet::from(["pseudo.pseudo_increased_movement_speed".to_string()]);
    let result = PseudoConverter::convert_for_item(&[selected.clone()], Some(&available), &item);
    let range = result.pseudo_filters[0].value.as_ref().unwrap();
    assert_eq!(
        result.pseudo_filters[0].id,
        "pseudo.pseudo_increased_movement_speed"
    );
    assert_eq!((range.min, range.max), (Some(9.0), Some(12.0)));

    item.explicit_mods
        .push(explicit("15% increased Movement Speed when on Full Life").r#mod);
    let result = PseudoConverter::convert_for_item(&[selected], Some(&available), &item);
    assert!(result.pseudo_filters.is_empty());
    assert!(result.consumed_indices.is_empty());
}

#[test]
fn test_life_aggregation() {
    let matched = vec![
        explicit("+45 to maximum Life"),
        explicit("+30 to maximum Life"),
    ];

    let conversion = PseudoConverter::convert(&matched, None);

    assert_eq!(conversion.pseudo_ids, vec!["pseudo.pseudo_total_life"]);
    assert_eq!(conversion.consumed_indices, [0, 1].into_iter().collect());
    let filter = conversion.pseudo_filters.first().unwrap();
    assert_eq!(filter.id, "pseudo.pseudo_total_life");
    let value = filter.value.as_ref().unwrap();
    assert_eq!(value.min, Some(67.0));
    assert_eq!(value.max, Some(90.0));
    assert!(!filter.disabled);
}

#[test]
fn test_resistances() {
    let matched = vec![
        explicit("+40% to Fire Resistance"),
        explicit("+35% to Cold Resistance"),
        explicit("+20% to all Elemental Resistances"),
    ];

    let conversion = PseudoConverter::convert(&matched, None);
    let by_id: HashMap<&str, _> = conversion
        .pseudo_filters
        .iter()
        .map(|f| (f.id.as_str(), f))
        .collect();

    assert_eq!(
        by_id["pseudo.pseudo_total_fire_resistance"]
            .value
            .as_ref()
            .unwrap()
            .min,
        Some(54.0)
    );
    assert_eq!(
        by_id["pseudo.pseudo_total_fire_resistance"]
            .value
            .as_ref()
            .unwrap()
            .max,
        Some(72.0)
    );
    assert_eq!(
        by_id["pseudo.pseudo_total_cold_resistance"]
            .value
            .as_ref()
            .unwrap()
            .min,
        Some(49.0)
    );
    assert_eq!(
        by_id["pseudo.pseudo_total_cold_resistance"]
            .value
            .as_ref()
            .unwrap()
            .max,
        Some(66.0)
    );
    assert_eq!(
        by_id["pseudo.pseudo_total_lightning_resistance"]
            .value
            .as_ref()
            .unwrap()
            .min,
        Some(18.0)
    );
    assert_eq!(
        by_id["pseudo.pseudo_total_lightning_resistance"]
            .value
            .as_ref()
            .unwrap()
            .max,
        Some(24.0)
    );
    assert_eq!(
        by_id["pseudo.pseudo_total_elemental_resistance"]
            .value
            .as_ref()
            .unwrap()
            .min,
        Some(121.0)
    );
    assert_eq!(
        by_id["pseudo.pseudo_total_elemental_resistance"]
            .value
            .as_ref()
            .unwrap()
            .max,
        Some(162.0)
    );

    assert!(conversion
        .pseudo_ids
        .contains(&"pseudo.pseudo_total_fire_resistance".to_string()));
    assert!(conversion
        .pseudo_ids
        .contains(&"pseudo.pseudo_total_cold_resistance".to_string()));
    assert!(conversion
        .pseudo_ids
        .contains(&"pseudo.pseudo_total_lightning_resistance".to_string()));
    assert!(conversion
        .pseudo_ids
        .contains(&"pseudo.pseudo_total_elemental_resistance".to_string()));
    assert_eq!(
        conversion.consumed_indices,
        [0, 1, 2].into_iter().collect()
    );
}

#[test]
fn test_resistance_totals_include_all_resistances() {
    let totals = resistance_totals([
        "+20% to Fire Resistance",
        "+10% to all Elemental Resistances",
        "+5% to all Resistances",
        "-15% to Cold Resistance",
    ]);
    assert_eq!(totals.fire, Some(35.0));
    assert_eq!(totals.cold, Some(0.0));
    assert_eq!(totals.lightning, Some(15.0));
    assert_eq!(totals.chaos, Some(5.0));

    let none = resistance_totals(["+10 to maximum Life", "Adds 5 to 10 Fire Damage"]);
    assert_eq!(none, ResistanceTotals::default());

    let negative = resistance_totals(["-10% to Cold Resistance"]);
    assert_eq!(negative.cold, Some(-10.0));
    assert_eq!(negative.fire, None);
}

#[test]
fn test_unavailable_pseudo_ids() {
    let matched = vec![explicit("+45 to maximum Life")];
    let available: HashSet<String> = HashSet::new();

    let conversion = PseudoConverter::convert(&matched, Some(&available));

    assert!(conversion.pseudo_filters.is_empty());
    assert!(conversion.consumed_indices.is_empty());
    assert!(conversion.pseudo_ids.is_empty());
}

#[test]
fn test_non_pseudo_mod_not_consumed() {
    let matched = vec![explicit("Adds 6 to 14 Physical Damage to Attacks")];

    let conversion = PseudoConverter::convert(&matched, None);

    assert!(conversion.pseudo_filters.is_empty());
    assert!(conversion.consumed_indices.is_empty());
}

#[test]
fn test_conditional_text_not_converted() {
    let matched = vec![explicit("+10 to maximum Life per Charm")];

    let conversion = PseudoConverter::convert(&matched, None);

    assert!(conversion.pseudo_filters.is_empty());
    assert!(conversion.consumed_indices.is_empty());
}
