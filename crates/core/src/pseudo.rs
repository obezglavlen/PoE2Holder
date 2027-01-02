use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::item::{parsed_item_derived, Mod, ParsedItem};
use crate::mod_matcher::{ModMatch, ModType};

// Trade query types used by pseudo filters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatCondition {
    pub id: String,
    #[serde(default)]
    pub value: Option<ValueRange>,
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueRange {
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PseudoConversion {
    pub pseudo_filters: Vec<StatCondition>,
    pub consumed_indices: HashSet<usize>, // indices into the `matched` array passed in
    pub pseudo_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum BaseStat {
    Life,
    Mana,
    EnergyShield,
    IncreasedEnergyShield,
    MovementSpeed,
    Strength,
    Dexterity,
    Intelligence,
    Fire,
    Cold,
    Lightning,
    Chaos,
}

/// Per-element resistance totals summed from resistance mod lines.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ResistanceTotals {
    pub fire: Option<f64>,
    pub cold: Option<f64>,
    pub lightning: Option<f64>,
    pub chaos: Option<f64>,
}

/// Sums resistance mod texts into per-element totals; an element is `None` when no mod
/// contributes to it.
pub fn resistance_totals<'a, I>(mod_texts: I) -> ResistanceTotals
where
    I: IntoIterator<Item = &'a str>,
{
    let mut totals = ResistanceTotals::default();
    let mut add = |stat: BaseStat, value: f64| {
        let slot = match stat {
            BaseStat::Fire => &mut totals.fire,
            BaseStat::Cold => &mut totals.cold,
            BaseStat::Lightning => &mut totals.lightning,
            BaseStat::Chaos => &mut totals.chaos,
            _ => return,
        };
        *slot = Some(slot.unwrap_or(0.0) + value);
    };
    for text in mod_texts {
        let Some((stats, value)) = parse_stat_text(text.trim(), None) else {
            continue;
        };
        for stat in stats {
            add(stat, value);
        }
    }
    totals
}

/// Collapses plain life/mana/ES/attribute/resistance mods into trade pseudo stat totals.
pub struct PseudoConverter;

const RESISTANCE_PATTERN: &str =
    r"(?i)^[+-]?(\d+(?:\.\d+)?)% to (Fire|Cold|Lightning|Chaos) Resistance$";
const DUAL_RESISTANCE_PATTERN: &str =
    r"(?i)^[+-]?(\d+(?:\.\d+)?)% to (Fire|Cold|Lightning|Chaos) and (Fire|Cold|Lightning|Chaos) Resistances$";

fn number_pattern() -> &'static str {
    r"(\d+(?:\.\d+)?)"
}

fn simple_rule_specs() -> Vec<(String, Vec<BaseStat>)> {
    let n = number_pattern();
    vec![
        (format!(r"(?i)^[+-]?{} to maximum Life$", n), vec![BaseStat::Life]),
        (format!(r"(?i)^[+-]?{} to maximum Mana$", n), vec![BaseStat::Mana]),
        (
            format!(r"(?i)^[+-]?{} to maximum Energy Shield$", n),
            vec![BaseStat::EnergyShield],
        ),
        (
            format!(r"(?i)^[+-]?{}% increased maximum Energy Shield$", n),
            vec![BaseStat::IncreasedEnergyShield],
        ),
        (
            format!(r"(?i)^[+-]?{}% increased Movement Speed$", n),
            vec![BaseStat::MovementSpeed],
        ),
        (format!(r"(?i)^[+-]?{} to Strength$", n), vec![BaseStat::Strength]),
        (format!(r"(?i)^[+-]?{} to Dexterity$", n), vec![BaseStat::Dexterity]),
        (
            format!(r"(?i)^[+-]?{} to Intelligence$", n),
            vec![BaseStat::Intelligence],
        ),
        (
            format!(r"(?i)^[+-]?{} to all Attributes$", n),
            vec![BaseStat::Strength, BaseStat::Dexterity, BaseStat::Intelligence],
        ),
        (
            format!(r"(?i)^[+-]?{} to Strength and Dexterity$", n),
            vec![BaseStat::Strength, BaseStat::Dexterity],
        ),
        (
            format!(r"(?i)^[+-]?{} to Strength and Intelligence$", n),
            vec![BaseStat::Strength, BaseStat::Intelligence],
        ),
        (
            format!(r"(?i)^[+-]?{} to Dexterity and Intelligence$", n),
            vec![BaseStat::Dexterity, BaseStat::Intelligence],
        ),
        (
            format!(r"(?i)^[+-]?{}% to all Elemental Resistances$", n),
            vec![BaseStat::Fire, BaseStat::Cold, BaseStat::Lightning],
        ),
        (
            format!(r"(?i)^[+-]?{}% to all Resistances$", n),
            vec![
                BaseStat::Fire,
                BaseStat::Cold,
                BaseStat::Lightning,
                BaseStat::Chaos,
            ],
        ),
    ]
}

fn resistance_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(RESISTANCE_PATTERN).ok()).as_ref()
}

fn dual_resistance_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(DUAL_RESISTANCE_PATTERN).ok())
        .as_ref()
}

fn resistance_stat(name: &str) -> Option<BaseStat> {
    match name.to_ascii_lowercase().as_str() {
        "fire" => Some(BaseStat::Fire),
        "cold" => Some(BaseStat::Cold),
        "lightning" => Some(BaseStat::Lightning),
        "chaos" => Some(BaseStat::Chaos),
        _ => None,
    }
}

fn may_affect_pseudo(text: &str) -> bool {
    let text = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    // Trade indexes this global hybrid separately from increased maximum ES.
    static GLOBAL_DEFENCES: OnceLock<Option<Regex>> = OnceLock::new();
    if GLOBAL_DEFENCES
        .get_or_init(|| {
            Regex::new(
                r"^[+-]?\d+(?:\.\d+)?% increased global armour, evasion and energy shield$",
            )
            .ok()
        })
        .as_ref()
        .is_some_and(|re| re.is_match(&text))
    {
        return false;
    }
    let energy_shield_modifier = [
        "increased energy shield",
        "reduced energy shield",
        "less energy shield",
        "more energy shield",
        "armour and energy shield",
        "evasion and energy shield",
        "armour, evasion and energy shield",
    ]
    .iter()
    .any(|needle| text.contains(needle))
        && !text.contains("energy shield recharge");
    [
        "resistance", "maximum life", "maximum mana", "maximum energy shield", "strength",
        "dexterity", "intelligence", "attribute", "movement speed",
    ]
    .iter()
    .any(|needle| text.contains(needle))
        || energy_shield_modifier
}

fn simple_rules() -> &'static [(Regex, Vec<BaseStat>)] {
    static RULES: OnceLock<Vec<(Regex, Vec<BaseStat>)>> = OnceLock::new();
    RULES.get_or_init(|| {
        simple_rule_specs()
            .into_iter()
            .filter_map(|(pattern, stats)| Regex::new(&pattern).ok().map(|re| (re, stats)))
            .collect()
    })
}

impl PseudoConverter {
    fn is_convertible(type_: ModType) -> bool {
        matches!(
            type_,
            ModType::Explicit | ModType::Fractured | ModType::Crafted | ModType::Desecrated
        )
    }

    pub fn convert(
        matched: &[ModMatch],
        available_stat_ids: Option<&HashSet<String>>,
    ) -> PseudoConversion {
        Self::convert_with_item(matched, available_stat_ids, None)
    }

    /// Trade pseudo totals include the whole item, even unselected and unmatched mods.
    pub fn convert_for_item(
        matched: &[ModMatch],
        available_stat_ids: Option<&HashSet<String>>,
        item: &ParsedItem,
    ) -> PseudoConversion {
        Self::convert_with_item(matched, available_stat_ids, Some(item))
    }

    fn convert_with_item(
        matched: &[ModMatch],
        available_stat_ids: Option<&HashSet<String>>,
        item: Option<&ParsedItem>,
    ) -> PseudoConversion {
        let mut totals: HashMap<BaseStat, f64> = HashMap::new();
        let mut contributors: HashMap<BaseStat, HashSet<usize>> = HashMap::new();
        let mut counted: HashMap<(ModType, String), usize> = HashMap::new();

        for (index, m) in matched.iter().enumerate() {
            if m.result.confidence < 0.5 {
                continue;
            }
            if m.result.text.to_ascii_lowercase().ends_with(" (local)") {
                continue;
            }
            if !Self::is_convertible(m.r#type) {
                continue;
            }
            let Some((stats, value)) = Self::parse(&m.r#mod) else {
                continue;
            };
            *counted
                .entry((m.r#type, m.r#mod.text.clone()))
                .or_default() += 1;
            for stat in stats {
                *totals.entry(stat).or_insert(0.0) += value;
                contributors.entry(stat).or_default().insert(index);
            }
        }

        if let Some(item) = item {
            let has_local_es = parsed_item_derived(item).energy_shield.is_some();
            let mods = item.typed_mods();
            for (mod_, mod_type) in mods {
                if let Some(count) = counted.get_mut(&(mod_type, mod_.text.clone())) {
                    if *count > 0 {
                        *count -= 1;
                        continue;
                    }
                }
                let Some((stats, value)) = Self::parse(&mod_) else {
                    if may_affect_pseudo(&mod_.text) {
                        // Unknown contributions make pseudo bounds unreliable.
                        // Keep selected original stat filters instead.
                        return PseudoConversion {
                            pseudo_filters: Vec::new(),
                            consumed_indices: HashSet::new(),
                            pseudo_ids: Vec::new(),
                        };
                    }
                    continue;
                };
                for stat in stats {
                    // Flat ES on an item with an ES property is local to the item.
                    if stat != BaseStat::EnergyShield || !has_local_es {
                        *totals.entry(stat).or_insert(0.0) += value;
                    }
                }
            }
        }

        let mut conversion = PseudoConversion {
            pseudo_filters: Vec::new(),
            consumed_indices: HashSet::new(),
            pseudo_ids: Vec::new(),
        };

        let mut emit = |id: &str, total: f64, indices: &HashSet<usize>| {
            if !(total > 0.0) || indices.is_empty() {
                return;
            }
            if let Some(available) = available_stat_ids {
                if !available.contains(id) {
                    return;
                }
            }
            conversion.pseudo_filters.push(StatCondition {
                id: id.to_string(),
                value: Some(ValueRange {
                    min: Some((total * 0.9).floor()),
                    max: Some((total * 1.2).ceil()),
                }),
                disabled: false,
                option: None,
            });
            conversion.pseudo_ids.push(id.to_string());
            conversion.consumed_indices.extend(indices.iter().copied());
        };

        let total = |stat: BaseStat| totals.get(&stat).copied().unwrap_or(0.0);
        let indices = |stat: BaseStat| {
            contributors
                .get(&stat)
                .cloned()
                .unwrap_or_else(HashSet::new)
        };

        emit(
            "pseudo.pseudo_total_life",
            total(BaseStat::Life),
            &indices(BaseStat::Life),
        );
        emit(
            "pseudo.pseudo_total_mana",
            total(BaseStat::Mana),
            &indices(BaseStat::Mana),
        );
        emit(
            "pseudo.pseudo_total_energy_shield",
            total(BaseStat::EnergyShield),
            &indices(BaseStat::EnergyShield),
        );
        emit(
            "pseudo.pseudo_increased_energy_shield",
            total(BaseStat::IncreasedEnergyShield),
            &indices(BaseStat::IncreasedEnergyShield),
        );
        emit(
            "pseudo.pseudo_increased_movement_speed",
            total(BaseStat::MovementSpeed),
            &indices(BaseStat::MovementSpeed),
        );
        emit(
            "pseudo.pseudo_total_strength",
            total(BaseStat::Strength),
            &indices(BaseStat::Strength),
        );
        emit(
            "pseudo.pseudo_total_dexterity",
            total(BaseStat::Dexterity),
            &indices(BaseStat::Dexterity),
        );
        emit(
            "pseudo.pseudo_total_intelligence",
            total(BaseStat::Intelligence),
            &indices(BaseStat::Intelligence),
        );

        let fire = total(BaseStat::Fire);
        let cold = total(BaseStat::Cold);
        let lightning = total(BaseStat::Lightning);
        let chaos = total(BaseStat::Chaos);

        emit(
            "pseudo.pseudo_total_fire_resistance",
            fire,
            &indices(BaseStat::Fire),
        );
        emit(
            "pseudo.pseudo_total_cold_resistance",
            cold,
            &indices(BaseStat::Cold),
        );
        emit(
            "pseudo.pseudo_total_lightning_resistance",
            lightning,
            &indices(BaseStat::Lightning),
        );
        emit(
            "pseudo.pseudo_total_chaos_resistance",
            chaos,
            &indices(BaseStat::Chaos),
        );

        let elemental_indices: HashSet<usize> = indices(BaseStat::Fire)
            .union(&indices(BaseStat::Cold))
            .copied()
            .collect::<HashSet<usize>>()
            .union(&indices(BaseStat::Lightning))
            .copied()
            .collect();
        emit(
            "pseudo.pseudo_total_elemental_resistance",
            fire + cold + lightning,
            &elemental_indices,
        );

        let all_resistance_indices: HashSet<usize> = elemental_indices
            .union(&indices(BaseStat::Chaos))
            .copied()
            .collect();
        emit(
            "pseudo.pseudo_total_resistance",
            fire + cold + lightning + chaos,
            &all_resistance_indices,
        );

        conversion
    }

    // MARK: - Private

    fn parse(mod_: &Mod) -> Option<(Vec<BaseStat>, f64)> {
        parse_stat_text(mod_.text.trim(), mod_.values.first().copied())
    }
}

/// A total can replace its component filters only if all contributions are known.
#[derive(Debug, Default, PartialEq)]
pub struct CombinedStat {
    pub total: f64,
    pub indices: HashSet<usize>,
}

impl ParsedItem {
    pub fn combined_stats(&self) -> (Option<CombinedStat>, Option<CombinedStat>) {
        let mut attributes = Some(CombinedStat::default());
        let mut elemental = Some(CombinedStat::default());
        for (index, (modifier, _)) in self.typed_mods().iter().enumerate() {
            let text = modifier.text.to_ascii_lowercase();
            let parsed = PseudoConverter::parse(modifier);
            if ["strength", "dexterity", "intelligence", "attributes"]
                .iter()
                .any(|key| text.contains(key))
            {
                if let Some((stats, value)) = &parsed {
                    if let Some(total) = &mut attributes {
                        total.total += *value * stats.len() as f64;
                        total.indices.insert(index);
                    }
                } else if !text.contains("attribute requirements") {
                    attributes = None;
                }
            }
            if text.contains("resistance")
                && (!text.contains("chaos resistance")
                    || text.contains("fire")
                    || text.contains("cold")
                    || text.contains("lightning"))
            {
                if let Some((stats, value)) = &parsed {
                    if let Some(total) = &mut elemental {
                        let count = stats
                            .iter()
                            .filter(|s| {
                                matches!(s, BaseStat::Fire | BaseStat::Cold | BaseStat::Lightning)
                            })
                            .count();
                        total.total += *value * count as f64;
                        if count > 0 && !stats.contains(&BaseStat::Chaos) {
                            total.indices.insert(index);
                        }
                    }
                } else {
                    elemental = None;
                }
            }
        }
        (
            attributes.filter(|s| s.total > 0.0),
            elemental.filter(|s| s.total > 0.0),
        )
    }
}

fn parse_stat_text(text: &str, fallback: Option<f64>) -> Option<(Vec<BaseStat>, f64)> {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = normalized.as_str();
    let signed_value = |magnitude: f64| {
        if text.starts_with('-') {
            -magnitude
        } else {
            magnitude
        }
    };

    if let Some(re) = resistance_regex() {
        if let Some(caps) = re.captures(text) {
            let stat = resistance_stat(caps.get(2)?.as_str())?;
            let captured = caps
                .get(1)
                .and_then(|m| m.as_str().parse::<f64>().ok())
                .or(fallback)
                .unwrap_or(0.0);
            return Some((vec![stat], signed_value(captured)));
        }
    }

    if let Some(re) = dual_resistance_regex() {
        if let Some(caps) = re.captures(text) {
            let first = resistance_stat(caps.get(2)?.as_str())?;
            let second = resistance_stat(caps.get(3)?.as_str())?;
            if first == second {
                return None;
            }
            let value = caps.get(1)?.as_str().parse::<f64>().ok()?;
            return Some((vec![first, second], signed_value(value)));
        }
    }

    for (re, stats) in simple_rules() {
        if let Some(caps) = re.captures(text) {
            let captured = caps
                .get(1)
                .and_then(|m| m.as_str().parse::<f64>().ok())
                .or(fallback)
                .unwrap_or(0.0);
            return Some((stats.clone(), signed_value(captured)));
        }
    }

    None
}
