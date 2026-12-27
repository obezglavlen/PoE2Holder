use std::collections::HashSet;

use poe2holder_core::craft::{default_recipes, matching_recipes, CraftPlan, CraftStep};
use poe2holder_core::item::{ParsedItem, Rarity};

#[test]
fn default_recipes_have_expected_count_and_ids() {
    let recipes = default_recipes();
    assert_eq!(recipes.len(), 6);
    assert_eq!(recipes[0].id, "magic_to_rare");
    let magic_steps: Vec<_> = recipes[0]
        .steps
        .iter()
        .map(|step| (step.action.as_str(), step.quantity))
        .collect();
    assert_eq!(
        magic_steps,
        vec![("Orb of Augmentation", 1), ("Regal Orb", 1), ("Exalted Orb", 3)]
    );
    assert!(recipes.iter().all(|recipe| recipe.id != "craft_suffix_prefix"));
    assert_eq!(recipes[5].id, "corrupt_item");
}

#[test]
fn matching_recipes_filters_by_rarity_and_base_type() {
    let recipes = default_recipes();
    let rare = ParsedItem::new(Rarity::Rare, "Doom Loop", "Gold Ring");
    let magic = ParsedItem::new(Rarity::Magic, "Shattering", "Gold Ring");
    let normal = ParsedItem::new(Rarity::Normal, "Plain", "Gold Ring");

    assert_eq!(matching_recipes(&recipes, &rare).len(), 4);
    assert_eq!(
        matching_recipes(&recipes, &magic)
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        vec!["magic_to_rare"]
    );
    assert_eq!(
        matching_recipes(&recipes, &normal)
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        vec!["upgrade_normal_to_rare"]
    );

    let mut restricted = default_recipes();
    restricted[0].target_item_types = vec!["ring".to_string()];
    let wand_magic = ParsedItem::new(Rarity::Magic, "Shattering", "Wand");
    assert!(matching_recipes(&restricted, &wand_magic).is_empty());
    assert_eq!(matching_recipes(&restricted, &magic).len(), 1);
}

#[test]
fn craft_step_display_action_and_plan_completion() {
    let step = CraftStep {
        order: 1,
        action: "Exalted Orb".to_string(),
        target: Some("+45 to maximum Life".to_string()),
        quantity: 1,
        note: None,
    };
    assert_eq!(step.id(), "1_Exalted Orb");
    assert_eq!(step.display_action(), "Exalted Orb → +45 to maximum Life");

    let plain = CraftStep {
        order: 2,
        action: "Vaal Orb".to_string(),
        target: None,
        quantity: 1,
        note: None,
    };
    assert_eq!(plain.display_action(), "Vaal Orb");

    let recipe = default_recipes().remove(0);
    let mut plan = CraftPlan {
        recipe: recipe.clone(),
        progress: HashSet::new(),
        total_chaos_cost: None,
        note: None,
    };
    assert!(!plan.is_complete());
    plan.progress = recipe.steps.iter().map(|s| s.order).collect();
    assert!(plan.is_complete());
}
