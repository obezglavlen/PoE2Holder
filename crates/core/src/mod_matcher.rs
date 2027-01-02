use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{OnceLock, RwLock};

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::item::{Mod, ParsedItem};
use crate::stat_templates::StatTemplates;

/// Maps parsed item mod text to trade API stat IDs.
/// Index exact templates by text and prefer the modifier's own trade group.
pub struct ModMatcher {
    inner: RwLock<MatcherInner>,
}

struct MatcherInner {
    stat_index: HashMap<String, Vec<StatEntry>>,
    stat_id_set: HashSet<String>,
    is_loaded: bool,
}

impl Default for ModMatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl ModMatcher {
    pub fn new() -> Self {
        ModMatcher {
            inner: RwLock::new(MatcherInner {
                stat_index: HashMap::new(),
                stat_id_set: HashSet::new(),
                is_loaded: false,
            }),
        }
    }

    /// Load stat entries from the trade API. Must be called before matching.
    pub fn load_stats(&self, entries: &[StatEntry]) {
        StatTemplates::shared().update(&entries.iter().map(|e| e.text.clone()).collect::<Vec<_>>());

        let mut stat_index: HashMap<String, Vec<StatEntry>> = HashMap::new();
        for entry in entries {
            stat_index
                .entry(StatTemplates::normalize(&entry.text))
                .or_default()
                .push(entry.clone());
        }

        let mut inner = self
            .inner
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner.stat_index = stat_index;
        inner.stat_id_set = entries.iter().map(|e| e.id.clone()).collect();
        inner.is_loaded = true;
    }

    // MARK: - Public API

    pub fn is_loaded(&self) -> bool {
        self.inner
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_loaded
    }

    pub fn has_stat(&self, id: &str) -> bool {
        self.inner
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .stat_id_set
            .contains(id)
    }

    pub fn stat_ids(&self) -> HashSet<String> {
        self.inner
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .stat_id_set
            .clone()
    }

    pub fn match_mod(&self, mod_: &Mod, type_: ModType) -> Option<MatchResult> {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .lookup(mod_, type_, false, false)
    }

    /// Indices refer to the clipboard order, even when a wrapped stat spans several rows.
    pub fn match_all(
        &self,
        item: &ParsedItem,
        selected_indices: Option<&HashSet<usize>>,
    ) -> (Vec<ModMatch>, Vec<Mod>) {
        let inner = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let mods = item.typed_mods();
        let stats = crate::item::parsed_item_derived(item);
        let class = item
            .item_class
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase();
        let staff = matches!(class.as_str(), "staves" | "staffs" | "staff");
        let selected = |index| selected_indices.is_none_or(|set| set.contains(&index));
        let mut matched = Vec::new();
        let mut unmatched = Vec::new();
        let mut index = 0;
        while index < mods.len() {
            let source_index = index;
            let (mut modifier, kind) = mods[index].clone();
            index += 1;
            if !selected(source_index) {
                continue;
            }
            let kind = if item.name == "Megalomaniac" && modifier.text.starts_with("Allocates ") {
                ModType::Enchant
            } else {
                kind
            };
            let lookup = |m: &Mod| {
                let key = StatTemplates::normalize(&m.text);
                let local = is_local_property_mod(&stats, &key)
                    || (class.starts_with("stave") && key == "#% more spell damage");
                inner.lookup(m, kind, local, staff)
            };
            let mut result = lookup(&modifier);
            // The UI may have parsed the clipboard before the trade catalogue loaded.
            if result.is_none() {
                let mut joined = modifier.clone();
                for next in index..(index + 3).min(mods.len()) {
                    let (line, next_kind) = &mods[next];
                    if *next_kind != kind || line.tier != modifier.tier || lookup(line).is_some() {
                        break;
                    }
                    joined.text.push(' ');
                    joined.text.push_str(&line.text);
                    joined.values.extend_from_slice(&line.values);
                    joined.roll_range = joined.roll_range.or(line.roll_range);
                    if let Some(found) = lookup(&joined) {
                        result = Some(found);
                        modifier = joined;
                        index = next + 1;
                        break;
                    }
                }
            }
            if let Some(result) = result {
                matched.push(ModMatch {
                    index: source_index,
                    r#mod: modifier,
                    result,
                    r#type: kind,
                });
            } else {
                unmatched.push(modifier);
            }
        }
        (matched, unmatched)
    }
}

impl MatcherInner {
    fn lookup(
        &self,
        modifier: &Mod,
        kind: ModType,
        local: bool,
        staff: bool,
    ) -> Option<MatchResult> {
        let key = StatTemplates::normalize(&modifier.text);
        let mut keys = vec![key.clone()];
        if let Some(prefix) = key.strip_suffix(" to level of all fire spells") {
            keys.push(format!("{prefix} to level of all fire spell skills"));
        }
        if matches!(
            key.as_str(),
            "#% increased gold found in map" | "#% increased gold found in this area"
        ) {
            keys.push(format!("{key} (gold piles)"));
        }
        if matches!(
            key.as_str(),
            "map contains # additional rare chests"
                | "area contains # additional rare chests"
                | "map contains # additional rare chest"
                | "area contains # additional rare chest"
        ) {
            keys.push(
                key.replace("# additional rare chests", "an additional rare chest")
                    .replace("# additional rare chest", "an additional rare chest"),
            );
        }
        if key.contains("favours at ritual altars") && key.ends_with("costs #% reduced tribute") {
            keys.push(key.replace("reduced tribute", "increased tribute"));
        }

        let mut best = None;
        for (order, key) in keys.iter().enumerate() {
            for suffix in ["", " (local)"] {
                if !local && !suffix.is_empty() {
                    continue;
                }
                let template = format!("{key}{suffix}");
                for stat in self.stat_index.get(&template).into_iter().flatten() {
                    let group = match stat
                        .r#type
                        .as_deref()
                        .or_else(|| stat.id.split_once('.').map(|(group, _)| group))
                    {
                        Some(t)
                            if t == kind.raw_value()
                                || (kind == ModType::Rune && t == "augment") =>
                        {
                            0
                        }
                        Some("explicit") | None => 1,
                        Some("pseudo") => 2,
                        _ => continue,
                    };
                    if !fixed_numbers_match(&stat.text, &modifier.values) {
                        continue;
                    }
                    let staff_roll = staff
                        && key == "#% more spell damage"
                        && stat.id.ends_with(".stat_2886964002");
                    let rank = (
                        group,
                        local && suffix.is_empty(),
                        order,
                        !staff_roll,
                        stat.text != modifier.text,
                        !stat.text.contains('#'),
                    );
                    if best.is_none_or(|(previous, _)| rank < previous) {
                        best = Some((rank, stat));
                    }
                }
            }
        }
        let (_, entry) = best?;
        Some(MatchResult {
            stat_id: entry.id.clone(),
            confidence: 1.0,
            text: entry.text.clone(),
        })
    }
}

fn slots(text: &str) -> impl Iterator<Item = &str> {
    static SLOTS: OnceLock<Regex> = OnceLock::new();
    SLOTS
        .get_or_init(|| Regex::new(r"#|[+-]?\d+(?:\.\d+)?").unwrap())
        .find_iter(text)
        .map(|m| m.as_str())
}

fn fixed_numbers_match(template: &str, values: &[f64]) -> bool {
    slots(template)
        .enumerate()
        .all(|(i, slot)| slot == "#" || slot.parse::<f64>().ok().as_ref() == values.get(i))
}

fn is_local_property_mod(stats: &crate::item::DerivedStats, template: &str) -> bool {
    match template {
        "#% increased armour" | "# to armour" => stats.armour.is_some(),
        "#% increased evasion rating" | "# to evasion rating" => stats.evasion.is_some(),
        "#% increased energy shield" | "# to maximum energy shield" => {
            stats.energy_shield.is_some()
        }
        "#% increased block chance" => stats.block_chance.is_some(),
        "#% increased attack speed" | "# to accuracy rating" => stats.attacks_per_second.is_some(),
        "#% increased critical hit chance" | "#% increased critical strike chance" => {
            stats.attacks_per_second.is_some() && stats.crit_chance.is_some()
        }
        "#% increased physical damage" => stats.physical_damage_min.is_some(),
        _ if template.starts_with("adds # to # ") && template.ends_with(" damage") => {
            stats.attacks_per_second.is_some()
        }
        _ => {
            crate::modifier_selection::is_defence_roll(template)
                && (stats.armour.is_some()
                    || stats.evasion.is_some()
                    || stats.energy_shield.is_some()
                    || stats.ward.is_some())
        }
    }
}

// MARK: - Types

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchResult {
    pub stat_id: String,
    pub confidence: f64, // 0-1
    pub text: String,    // The matched stat entry text from the trade API
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModMatch {
    pub index: usize,
    pub r#mod: Mod,
    pub result: MatchResult,
    pub r#type: ModType,
}

impl ModMatch {
    /// Only placeholders are rolled values. Literal numbers identify the stat.
    pub fn rolls(&self) -> Vec<f64> {
        self.rolled_values(&self.r#mod.values)
    }

    fn rolled_values(&self, values: &[f64]) -> Vec<f64> {
        slots(&self.result.text)
            .zip(values)
            .filter_map(|(slot, value)| (slot == "#").then_some(*value))
            .collect()
    }

    pub fn trade_value(&self) -> Option<f64> {
        self.value_for_rolls(&self.rolls())
    }

    /// Read a listing's roll using the matched template, excluding fixed numbers.
    pub fn listing_value(&self, text: &str) -> Option<f64> {
        let values = crate::item::extract_values(text);
        if !fixed_numbers_match(&self.result.text, &values) {
            return None;
        }
        self.value_for_rolls(&self.rolled_values(&values))
    }

    fn value_for_rolls(&self, rolls: &[f64]) -> Option<f64> {
        match rolls {
            [low, high]
                if self.r#mod.text.starts_with("Adds ") && self.r#mod.text.contains("Damage") =>
            {
                Some((low + high) / 2.0)
            }
            _ => rolls.first().copied(),
        }
    }

    pub fn id(&self) -> String {
        format!("{}{}", self.result.stat_id, self.r#mod.text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModType {
    Explicit,
    Implicit,
    Crafted,
    Fractured,
    Enchant,
    Rune,
    Desecrated,
}

impl ModType {
    pub fn raw_value(&self) -> &'static str {
        match self {
            ModType::Explicit => "explicit",
            ModType::Implicit => "implicit",
            ModType::Crafted => "crafted",
            ModType::Fractured => "fractured",
            ModType::Enchant => "enchant",
            ModType::Rune => "rune",
            ModType::Desecrated => "desecrated",
        }
    }

    pub fn all_cases() -> [ModType; 7] {
        [
            ModType::Explicit,
            ModType::Implicit,
            ModType::Crafted,
            ModType::Fractured,
            ModType::Enchant,
            ModType::Rune,
            ModType::Desecrated,
        ]
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            ModType::Explicit => "Explicit",
            ModType::Implicit => "Implicit",
            ModType::Crafted => "Crafted",
            ModType::Fractured => "Fractured",
            ModType::Enchant => "Enchant",
            ModType::Rune => "Rune",
            ModType::Desecrated => "Desecrated",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatEntry {
    pub id: String,
    pub text: String,
    #[serde(default, rename = "type")]
    pub r#type: Option<String>,
}

impl StatEntry {
    pub fn new(id: impl Into<String>, text: impl Into<String>, r#type: Option<&str>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            r#type: r#type.map(|s| s.to_string()),
        }
    }
}

// Equality and hashing are by `id` only (matching the Swift implementation).
impl PartialEq for StatEntry {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for StatEntry {}

impl Hash for StatEntry {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl ParsedItem {
    /// Append new groups after the original six to preserve saved search indices.
    pub fn all_mods(&self) -> Vec<Mod> {
        self.typed_mods()
            .into_iter()
            .map(|(modifier, _)| modifier)
            .collect()
    }

    /// Same order as `all_mods`, paired with each mod's category.
    pub fn typed_mods(&self) -> Vec<(Mod, ModType)> {
        let mut mods = Vec::new();
        mods.extend(
            self.implicit_mods
                .iter()
                .cloned()
                .map(|m| (m, ModType::Implicit)),
        );
        mods.extend(
            self.explicit_mods
                .iter()
                .cloned()
                .map(|m| (m, ModType::Explicit)),
        );
        mods.extend(
            self.crafted_mods
                .iter()
                .cloned()
                .map(|m| (m, ModType::Crafted)),
        );
        mods.extend(
            self.fractured_mods
                .iter()
                .cloned()
                .map(|m| (m, ModType::Fractured)),
        );
        mods.extend(
            self.enchant_mods
                .iter()
                .cloned()
                .map(|m| (m, ModType::Enchant)),
        );
        mods.extend(self.rune_mods.iter().cloned().map(|m| (m, ModType::Rune)));
        mods.extend(
            self.desecrated_mods
                .iter()
                .cloned()
                .map(|m| (m, ModType::Desecrated)),
        );
        mods.extend(
            self.corrupted_mods
                .iter()
                .cloned()
                .map(|m| (m, ModType::Implicit)),
        );
        mods
    }
}
