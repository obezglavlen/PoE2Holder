//! Price-check defaults adapted from ExileWorth's trade-client query and waystone rules.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{parsed_item_derived, Mod, ModMatcher, ModType, ParsedItem, Rarity, StatTemplates};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ModifierFilters {
    /// Absent keys use the copied roll. A null minimum means presence only.
    pub minimums: BTreeMap<usize, Option<f64>>,
    pub total_attributes: Option<f64>,
    pub total_elemental_resistance: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModifierRank {
    pub position: usize,
    pub weight: u32,
}

impl ModifierRank {
    pub fn priority(self) -> &'static str {
        match self.weight {
            70.. => "High priority",
            35.. => "Medium priority",
            1.. => "Low priority",
            0 => "No priority",
        }
    }
}

fn ranked_indices(weights: &[u32]) -> Vec<usize> {
    let mut indices: Vec<_> = (0..weights.len()).collect();
    // Stable order gives equal weights their clipboard order.
    indices.sort_by_key(|&i| std::cmp::Reverse(weights[i]));
    indices
}

fn ranks(weights: &[u32]) -> Vec<ModifierRank> {
    let mut ranks = vec![
        ModifierRank {
            position: 0,
            weight: 0
        };
        weights.len()
    ];
    for (position, index) in ranked_indices(weights).into_iter().enumerate() {
        ranks[index] = ModifierRank {
            position: position + 1,
            weight: weights[index],
        };
    }
    ranks
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceModifiers {
    #[serde(default)]
    pub ranks: Vec<ModifierRank>,
    pub enabled_indices: HashSet<usize>,
    pub filters: ModifierFilters,
    pub rolls: Vec<Option<f64>>,
    pub supported_indices: HashSet<usize>,
    pub has_attribute_total: bool,
    pub has_elemental_total: bool,
}

impl PriceModifiers {
    pub fn from_item(item: &ParsedItem) -> Self {
        let weights = item.modifier_weights();
        let (enabled_indices, filters) = item.select_modifiers(&weights, true);
        let mods = item.all_mods();
        let rolls = mods
            .iter()
            .map(|m| match m.values.as_slice() {
                [low, high] if m.text.starts_with("Adds ") && m.text.contains("Damage") => {
                    Some((low + high) / 2.0)
                }
                values => values.first().copied(),
            })
            .collect();
        Self {
            ranks: ranks(&weights),
            enabled_indices,
            filters,
            supported_indices: (0..mods.len()).collect(),
            rolls,
            has_attribute_total: true,
            has_elemental_total: true,
        }
    }
}

impl ModMatcher {
    pub fn price_modifiers(&self, item: &ParsedItem) -> PriceModifiers {
        let (matched, _) = self.match_all(item, None);
        let mut weights = item.modifier_weights();
        let mut rolls = vec![None; weights.len()];
        let mut supported = HashSet::new();
        for m in matched {
            supported.insert(m.index);
            let option = m.result.stat_id.contains('|');
            let roll = m.trade_value();
            if !option || item.is_jewel() {
                rolls[m.index] = roll;
            }
            if item.rarity == Rarity::Unique && item.is_jewel() && option {
                weights[m.index] = 1000;
            } else if item.rarity == Rarity::Unique && (roll.is_none() || option) {
                weights[m.index] = 0;
            }
        }
        for (index, weight) in weights.iter_mut().enumerate() {
            if !supported.contains(&index) {
                *weight = 0;
            }
        }
        let has_elemental_total = self.has_stat("pseudo.pseudo_total_elemental_resistance");
        let (enabled_indices, filters) = item.select_modifiers(&weights, has_elemental_total);
        PriceModifiers {
            ranks: ranks(&weights),
            enabled_indices,
            filters,
            rolls,
            supported_indices: supported,
            has_elemental_total,
            has_attribute_total: self.has_stat("pseudo.pseudo_total_attributes"),
        }
    }
}

pub fn is_defence_roll(template: &str) -> bool {
    let Some(names) = template
        .strip_prefix("# to ")
        .or_else(|| template.strip_prefix("#% increased "))
    else {
        return false;
    };
    names
        .split(", ")
        .flat_map(|part| part.split(" and "))
        .all(|name| {
            matches!(
                name,
                "armour"
                    | "evasion"
                    | "evasion rating"
                    | "energy shield"
                    | "maximum energy shield"
                    | "runic ward"
                    | "ward"
            )
        })
}

fn contains_any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| text.contains(word))
}

pub fn direction_sensitive(modifier: &Mod) -> bool {
    let text = modifier.text.to_ascii_lowercase();
    modifier.values.first().is_some_and(|v| *v < 0.0)
        || contains_any(
            &text,
            &[
                "reduced ",
                " less ",
                "damage taken",
                "lose ",
                "loses ",
                "cost of ",
            ],
        )
        || (text.contains("increased ") && contains_any(&text, &["cost", "taken"]))
}

fn priority(key: &str) -> u32 {
    if key.contains("to level of all ") && (key.ends_with("skills") || key.ends_with("spells")) {
        return 100;
    }
    if key.starts_with("adds # to # ") && key.contains("damage") {
        return 75;
    }
    [
        ("to maximum life", 90),
        ("increased physical damage", 82),
        ("increased spell damage", 80),
        ("increased elemental damage with attack skills", 78),
        ("to maximum energy shield", 74),
        ("to spirit", 70),
        ("critical damage bonus", 66),
        ("increased attack speed", 62),
        ("increased cast speed", 62),
        ("increased movement speed", 60),
        ("increased rarity of items found", 55),
        ("to all elemental resistances", 50),
        ("to chaos resistance", 44),
        ("to fire resistance", 40),
        ("to cold resistance", 40),
        ("to lightning resistance", 40),
        ("increased critical hit chance", 34),
        ("increased elemental damage", 32),
        ("to maximum mana", 24),
    ]
    .into_iter()
    .find_map(|(pattern, weight)| key.contains(pattern).then_some(weight))
    .unwrap_or(0)
}

fn roll_quality(modifier: &Mod) -> f64 {
    match (modifier.roll_range, modifier.values.first()) {
        (Some([low, high]), Some(value)) if high > low => {
            ((value - low) / (high - low)).clamp(0.0, 1.0)
        }
        _ => 0.0,
    }
}

fn unique_weight(modifier: &Mod, kind: ModType, key: &str) -> u32 {
    if !matches!(
        kind,
        ModType::Explicit | ModType::Implicit | ModType::Desecrated
    ) || modifier.values.is_empty()
        || modifier.roll_range.is_some_and(|[lo, hi]| lo == hi)
    {
        return 0;
    }
    if direction_sensitive(modifier) {
        return if modifier.roll_range.is_some() {
            150
        } else {
            0
        };
    }
    if key.starts_with("adds # to # ") && key.contains("damage") {
        return 600;
    }
    if modifier.values.len() != 1
        || modifier.values[0] == 0.0
        || key.contains("per #")
        || key.contains("for # seconds")
    {
        return 0;
    }
    let bonus = if kind == ModType::Implicit { 0 } else { 100 };
    let weight = if contains_any(
        key,
        &[
            "attributes",
            "strength",
            "dexterity",
            "intelligence",
            "rarity of items",
            "quantity of items",
        ],
    ) {
        85
    } else {
        priority(key).max(1)
    };
    weight
        + bonus
        + if modifier.roll_range.is_some() {
            200 + (300.0 * roll_quality(modifier)).round() as u32
        } else {
            0
        }
}

fn rare_weight(modifier: &Mod, kind: ModType, key: &str, class: &str, defences: bool) -> u32 {
    if kind == ModType::Rune || direction_sensitive(modifier) {
        return 0;
    }
    let mut weight = priority(key);
    let tier = modifier.tier;
    let rolled = matches!(
        kind,
        ModType::Explicit | ModType::Fractured | ModType::Desecrated | ModType::Crafted
    );
    if class == "jewels" && rolled && modifier.values.len() == 1 && modifier.values[0] > 0.0 {
        let important = contains_any(
            key,
            &[
                "critical",
                "maximum life",
                "energy shield",
                "mana",
                "attack speed",
                "cast speed",
                "magnitude",
                "penetrat",
                "ailment",
                "damage",
                "rarity of items",
                "passive skills",
            ],
        );
        let tier_bonus = match tier {
            Some(1) => 65,
            Some(2) => 30,
            _ => 0,
        };
        return weight.max(if important { 65 } else { 10 })
            + tier_bonus
            + (25.0 * roll_quality(modifier)).round() as u32;
    }
    if defences && is_defence_roll(key) {
        return 0;
    }
    if contains_any(
        key,
        &[
            "light radius",
            "threshold",
            "thorns",
            "regeneration",
            "flask",
            "charm",
            "reflect",
        ],
    ) || key
        .split_whitespace()
        .any(|word| matches!(word, "kill" | "killed"))
    {
        return 0;
    }
    let jewellery = is_jewellery(class);
    if jewellery && kind == ModType::Implicit {
        return weight.min(10);
    }
    let resistance = key.starts_with("#% to ")
        && (key.ends_with(" resistance") || key.ends_with(" resistances"));
    let attribute = contains_any(
        key,
        &[
            "to all attributes",
            "to strength",
            "to dexterity",
            "to intelligence",
        ],
    );
    if tier.is_some_and(|tier| tier > 3) && matches!(key, "# to maximum life" | "# to maximum mana")
    {
        return 0;
    }
    if class == "amulets" {
        weight = match key {
            "#% to quality of all skills" => 99,
            "# to spirit" => 98,
            "#% increased rarity of items found" => 97,
            "# to maximum life" => 76,
            _ if weight == 100 => 96,
            _ if attribute => 77,
            _ => weight,
        };
    }
    if jewellery && resistance {
        weight = 78;
    } else if jewellery && key.starts_with("#% increased ") && key.contains("damage") {
        weight = weight.max(80);
    } else if defences && attribute {
        weight = 30;
    } else if key == "# to maximum mana" && tier.is_some() {
        weight = 52;
    }
    if !rolled {
        return weight;
    }
    if weight == 0
        && (tier.is_some_and(|tier| tier <= 3) || (tier.is_none() && key.contains("magnitude")))
        && modifier.values.len() == 1
    {
        weight = if contains_any(key, &["accuracy", "duration"]) {
            35
        } else {
            45
        };
    }
    if tier.is_some_and(|tier| tier > 3)
        && !(jewellery && resistance)
        && !matches!(
            key,
            "#% increased rarity of items found" | "#% increased attack speed"
        )
    {
        return u32::from(weight > 0);
    }
    weight
}

fn is_jewellery(class: &str) -> bool {
    matches!(class, "rings" | "amulets" | "belts")
}

fn waystone_weight(item: &ParsedItem, modifier: &Mod, key: &str) -> u32 {
    let factor = if key.ends_with("increased pack size in map") && item.waystone_pack_size.is_none()
    {
        4
    } else if key.ends_with("increased quantity of waystones found in map")
        && item.waystone_drop_chance.is_none()
    {
        1
    } else if key.ends_with("increased rarity of items found in map")
        && item.waystone_rarity.is_none()
        || key.ends_with("increased number of rare monsters")
            && item.waystone_monster_rarity.is_none()
        || key.ends_with("increased effectiveness") && item.waystone_monster_effectiveness.is_none()
    {
        2
    } else if key.ends_with("increased magic monsters") {
        1
    } else {
        0
    };
    modifier.values.first().copied().unwrap_or_default() as u32 * factor
}

impl ParsedItem {
    fn modifier_class(&self) -> String {
        if let Some(class) = &self.item_class {
            return class.to_ascii_lowercase();
        }
        let base = self.base_type.to_ascii_lowercase();
        for class in ["ring", "belt", "amulet", "jewel"] {
            if base.ends_with(class) {
                return format!("{class}s");
            }
        }
        String::new()
    }

    pub fn is_jewel(&self) -> bool {
        self.modifier_class() == "jewels"
    }

    pub fn is_tablet(&self) -> bool {
        self.item_class.as_deref().is_some_and(|class| {
            matches!(
                class.to_ascii_lowercase().as_str(),
                "tablets" | "precursor tablets" | "tablet"
            )
        }) || self.base_type.to_ascii_lowercase().ends_with(" tablet")
    }

    pub fn modifier_weights(&self) -> Vec<u32> {
        let class = self.modifier_class();
        let stats = parsed_item_derived(self);
        let defences = stats.armour.is_some()
            || stats.evasion.is_some()
            || stats.energy_shield.is_some()
            || stats.ward.is_some();
        let mods = self.typed_mods();
        let advanced = mods.iter().any(|(m, _)| m.roll_range.is_some());
        let tablet = self.is_tablet();
        let mut weights: Vec<_> = mods
            .iter()
            .map(|(modifier, kind)| {
                let key = StatTemplates::normalize(&modifier.text);
                if !self.identified || key.ends_with(" attribute requirements") {
                    return 0;
                }
                match self.rarity {
                    Rarity::Waystone => waystone_weight(self, modifier, &key),
                    Rarity::Unique
                        if class == "jewels"
                            && (key.starts_with("allocates ")
                                || key.contains("passive skills in radius")
                                || key.starts_with("passives in radius")
                                || key.starts_with("only affects passives")
                                || key.starts_with("remembrancing ")
                                || key.starts_with("glorifying ")
                                || key.contains("to level of all ")) =>
                    {
                        1000
                    }
                    Rarity::Unique if !advanced && class != "jewels" => {
                        u32::from(!modifier.values.is_empty() && *kind != ModType::Rune)
                    }
                    Rarity::Unique => unique_weight(modifier, *kind, &key),
                    Rarity::Rare | Rarity::Magic if tablet => u32::from(
                        !key.contains("uses remaining")
                            && !key.contains("uses left")
                            && *kind != ModType::Implicit,
                    ),
                    Rarity::Rare | Rarity::Magic => {
                        rare_weight(modifier, *kind, &key, &class, defences)
                    }
                    _ => 0,
                }
            })
            .collect();
        if class == "jewels" && self.rarity != Rarity::Unique {
            let themes: &[&[&str]] = &[
                &["critical"],
                &["spell", "cast speed"],
                &["attack", "melee"],
                &["projectile", "bow"],
                &["minion"],
                &["fire", "ignit"],
                &["cold", "freez", "chill"],
                &["lightning", "shock"],
                &["chaos", "poison"],
                &["physical", "bleed"],
                &["energy shield"],
                &["passive skills in radius"],
            ];
            let labels: Vec<_> = mods
                .iter()
                .map(|(m, _)| m.text.to_ascii_lowercase())
                .collect();
            for i in 0..weights.len() {
                if weights[i] == 0 {
                    continue;
                }
                let partners = labels
                    .iter()
                    .enumerate()
                    .filter(|(j, other)| {
                        i != *j
                            && weights[*j] > 0
                            && themes.iter().any(|theme| {
                                contains_any(&labels[i], theme) && contains_any(other, theme)
                            })
                    })
                    .count();
                weights[i] += partners.min(2) as u32 * 12;
            }
        }
        weights
    }

    pub fn default_modifier_filters(&self) -> (HashSet<usize>, ModifierFilters) {
        self.select_modifiers(&self.modifier_weights(), true)
    }

    fn select_modifiers(
        &self,
        weights: &[u32],
        allow_total: bool,
    ) -> (HashSet<usize>, ModifierFilters) {
        let minimum = if matches!(self.rarity, Rarity::Magic | Rarity::Rare)
            && weights.iter().any(|&w| w > 1)
        {
            2
        } else {
            1
        };
        let mut indices = ranked_indices(weights);
        indices.retain(|&i| weights[i] >= minimum);
        let class = self.modifier_class();
        let limit = match self.rarity {
            Rarity::Waystone => {
                5 - [
                    self.waystone_pack_size,
                    self.waystone_rarity,
                    self.waystone_drop_chance,
                    self.waystone_monster_effectiveness,
                    self.waystone_monster_rarity,
                ]
                .into_iter()
                .flatten()
                .filter(|n| *n > 0)
                .count()
            }
            Rarity::Unique if !self.is_jewel() && weights.iter().all(|w| *w <= 1) => indices.len(),
            Rarity::Unique => 3.max(weights.iter().filter(|w| **w == 1000).count()),
            _ if self.is_tablet() => indices.len(),
            _ if is_jewellery(&class) => 4,
            _ => 3,
        };
        let mut filters = ModifierFilters::default();
        let mut limit = limit;
        if allow_total
            && is_jewellery(&class)
            && matches!(self.rarity, Rarity::Rare | Rarity::Magic)
        {
            if let Some(total) = self.combined_stats().1 {
                if total.indices.iter().filter(|&&i| weights[i] >= 78).count() >= 2 {
                    filters.total_elemental_resistance = Some(total.total);
                    indices.retain(|i| !total.indices.contains(i));
                    limit -= 1;
                }
            }
        }
        (indices.into_iter().take(limit).collect(), filters)
    }
}
