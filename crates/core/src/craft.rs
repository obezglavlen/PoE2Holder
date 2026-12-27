use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::item::ParsedItem;

// MARK: - Craft Models

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CraftRecipe {
    pub id: String,
    pub name: String,
    pub description: String,
    pub target_item_types: Vec<String>, // item base/category keywords
    #[serde(default)]
    pub target_rarity: Option<String>, // "rare", "magic", etc.
    pub steps: Vec<CraftStep>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CraftStep {
    pub order: i32,
    pub action: String, // e.g., "Orb of Transmutation", "Regal Orb", "Exalted Orb"
    #[serde(default)]
    pub target: Option<String>, // what mod you're aiming for
    pub quantity: i32,
    #[serde(default)]
    pub note: Option<String>,
}

impl CraftStep {
    pub fn id(&self) -> String {
        format!("{}_{}", self.order, self.action)
    }

    pub fn display_action(&self) -> String {
        if let Some(target) = &self.target {
            format!("{} → {}", self.action, target)
        } else {
            self.action.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CraftPlan {
    pub recipe: CraftRecipe,
    pub progress: HashSet<i32>, // completed step orders
    pub total_chaos_cost: Option<f64>,
    pub note: Option<String>,
}

impl CraftPlan {
    pub fn is_complete(&self) -> bool {
        self.progress.len() == self.recipe.steps.len()
    }
}

/// Result of pricing a recipe; `unpricedActions` lists step currencies with no known chaos rate.
#[derive(Debug, Clone, PartialEq)]
pub struct CraftCostEstimate {
    pub chaos: f64,
    pub unpriced_actions: Vec<String>,
}

// MARK: - Pure matching logic

/// Find recipes matching a parsed item.
pub fn matching_recipes(recipes: &[CraftRecipe], item: &ParsedItem) -> Vec<CraftRecipe> {
    let base_type_key = item.base_type.to_lowercase();
    let rarity_key = item.rarity.as_str().to_lowercase();

    recipes
        .iter()
        .filter(|recipe| {
            // Match item type
            let type_match = recipe.target_item_types.is_empty()
                || recipe.target_item_types.iter().any(|t| {
                    base_type_key.contains(&t.to_lowercase())
                });

            // Match rarity
            let rarity_match = match &recipe.target_rarity {
                Some(target_rarity) => target_rarity.to_lowercase() == rarity_key,
                None => true,
            };

            type_match && rarity_match
        })
        .cloned()
        .collect()
}

/// Fallback built-in recipes.
pub fn default_recipes() -> Vec<CraftRecipe> {
    vec![
        CraftRecipe {
            id: "magic_to_rare".to_string(),
            name: "Magic → Rare".to_string(),
            description: "Turn a magic item with one good mod into a rare".to_string(),
            target_item_types: vec![],
            target_rarity: Some("magic".to_string()),
            steps: vec![
                CraftStep {
                    order: 1,
                    action: "Orb of Transmutation".to_string(),
                    target: None,
                    quantity: 1,
                    note: Some("Make the item magic".to_string()),
                },
                CraftStep {
                    order: 2,
                    action: "Orb of Augmentation".to_string(),
                    target: None,
                    quantity: 1,
                    note: Some("Add a second mod if needed".to_string()),
                },
                CraftStep {
                    order: 3,
                    action: "Regal Orb".to_string(),
                    target: None,
                    quantity: 1,
                    note: Some("Upgrade to rare, adding one mod".to_string()),
                },
                CraftStep {
                    order: 4,
                    action: "Exalted Orb".to_string(),
                    target: None,
                    quantity: 3,
                    note: Some("Fill remaining mod slots".to_string()),
                },
            ],
            notes: Some(
                "Use when you have a magic item with a good mod you want to build on.".to_string(),
            ),
        },
        CraftRecipe {
            id: "reroll_rare".to_string(),
            name: "Reroll Rare Mods".to_string(),
            description: "Reroll the explicit mods on a rare item".to_string(),
            target_item_types: vec![],
            target_rarity: Some("rare".to_string()),
            steps: vec![CraftStep {
                order: 1,
                action: "Chaos Orb".to_string(),
                target: None,
                quantity: 1,
                note: Some("Rerolls all explicit modifiers".to_string()),
            }],
            notes: Some(
                "Repeat until you hit desirable mods. Use sparingly — chaos can be better spent on trade."
                    .to_string(),
            ),
        },
        CraftRecipe {
            id: "craft_suffix_prefix".to_string(),
            name: "Add Crafted Mod".to_string(),
            description: "Add or replace a crafted (bench) modifier".to_string(),
            target_item_types: vec![],
            target_rarity: Some("rare".to_string()),
            steps: vec![
                CraftStep {
                    order: 1,
                    action: "Orb of Annulment".to_string(),
                    target: None,
                    quantity: 1,
                    note: Some(
                        "Remove a crafted mod first if one exists — not always needed".to_string(),
                    ),
                },
                CraftStep {
                    order: 2,
                    action: "Exalted Orb".to_string(),
                    target: None,
                    quantity: 1,
                    note: Some("Add from crafting bench".to_string()),
                },
            ],
            notes: Some("You can replace the bench mod at any time with a different one.".to_string()),
        },
        CraftRecipe {
            id: "upgrade_normal_to_rare".to_string(),
            name: "Normal → Rare".to_string(),
            description: "Full craft: normal white item to a 6-mod rare".to_string(),
            target_item_types: vec![],
            target_rarity: Some("normal".to_string()),
            steps: vec![
                CraftStep {
                    order: 1,
                    action: "Orb of Transmutation".to_string(),
                    target: None,
                    quantity: 1,
                    note: Some("Normal → Magic (1 mod)".to_string()),
                },
                CraftStep {
                    order: 2,
                    action: "Orb of Augmentation".to_string(),
                    target: None,
                    quantity: 1,
                    note: Some("Add second mod".to_string()),
                },
                CraftStep {
                    order: 3,
                    action: "Regal Orb".to_string(),
                    target: None,
                    quantity: 1,
                    note: Some("Magic → Rare (3 mods)".to_string()),
                },
                CraftStep {
                    order: 4,
                    action: "Exalted Orb".to_string(),
                    target: None,
                    quantity: 3,
                    note: Some("Fill remaining 3 mod slots".to_string()),
                },
                CraftStep {
                    order: 5,
                    action: "Vaal Orb".to_string(),
                    target: None,
                    quantity: 0,
                    note: Some("Optional: corrupt for special outcome".to_string()),
                },
            ],
            notes: Some(
                "Best on a high item level base. Check the mod pool first.".to_string(),
            ),
        },
        CraftRecipe {
            id: "add_mod_empty_prefix_suffix".to_string(),
            name: "Add Mod to Rare".to_string(),
            description: "Add a mod to a rare with an open prefix or suffix".to_string(),
            target_item_types: vec![],
            target_rarity: Some("rare".to_string()),
            steps: vec![CraftStep {
                order: 1,
                action: "Exalted Orb".to_string(),
                target: None,
                quantity: 1,
                note: Some("Adds one random mod to an open affix slot".to_string()),
            }],
            notes: Some(
                "Check how many prefixes/suffixes the item already has before exalting.".to_string(),
            ),
        },
        CraftRecipe {
            id: "remove_mod".to_string(),
            name: "Remove a Mod".to_string(),
            description: "Remove one random explicit modifier".to_string(),
            target_item_types: vec![],
            target_rarity: Some("rare".to_string()),
            steps: vec![CraftStep {
                order: 1,
                action: "Orb of Annulment".to_string(),
                target: None,
                quantity: 1,
                note: Some("Removes one random explicit mod".to_string()),
            }],
            notes: Some(
                "Risk: may remove your best mod. Use on items with 4+ mods where losing one is acceptable."
                    .to_string(),
            ),
        },
        CraftRecipe {
            id: "corrupt_item".to_string(),
            name: "Corrupt Item".to_string(),
            description: "Vaal the item for a chance at special implicit or mods".to_string(),
            target_item_types: vec![],
            target_rarity: Some("rare".to_string()),
            steps: vec![CraftStep {
                order: 1,
                action: "Vaal Orb".to_string(),
                target: None,
                quantity: 1,
                note: Some("Corrupts the item — irreversible".to_string()),
            }],
            notes: Some(
                "Possible outcomes: nothing, add corrupted implicit, reroll to rare with corrupted mods, destroy. Cannot modify after."
                    .to_string(),
            ),
        },
    ]
}
