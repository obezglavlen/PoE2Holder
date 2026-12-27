use std::collections::{HashMap, HashSet};

use regex::Regex;

use poe2holder_core::item::Mod;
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
        r#mod: Mod {
            text: text.to_string(),
            tier: None,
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
