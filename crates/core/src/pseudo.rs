use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::item::Mod;
use crate::mod_matcher::{ModMatch, ModType};

// Trade query types used by pseudo filters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatCondition {
    pub id: String,
    #[serde(default)]
    pub value: Option<ValueRange>,
    pub disabled: bool,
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
            ModType::Explicit | ModType::Fractured | ModType::Crafted
        )
    }

    pub fn convert(
        matched: &[ModMatch],
        available_stat_ids: Option<&HashSet<String>>,
    ) -> PseudoConversion {
        let mut totals: HashMap<BaseStat, f64> = HashMap::new();
        let mut contributors: HashMap<BaseStat, HashSet<usize>> = HashMap::new();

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
            for stat in stats {
                *totals.entry(stat).or_insert(0.0) += value;
                contributors.entry(stat).or_default().insert(index);
            }
        }

        let mut conversion = PseudoConversion {
            pseudo_filters: Vec::new(),
            consumed_indices: HashSet::new(),
            pseudo_ids: Vec::new(),
        };

        let mut emit = |id: &str, total: f64, indices: &HashSet<usize>| {
            if !(total > 0.0) {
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

fn parse_stat_text(text: &str, fallback: Option<f64>) -> Option<(Vec<BaseStat>, f64)> {
    let signed_value = |magnitude: f64| {
        if text.starts_with('-') {
            -magnitude
        } else {
            magnitude
        }
    };

    if let Some(re) = resistance_regex() {
        if let Some(caps) = re.captures(text) {
            let stat = match caps.get(2)?.as_str().to_lowercase().as_str() {
                "fire" => BaseStat::Fire,
                "cold" => BaseStat::Cold,
                "lightning" => BaseStat::Lightning,
                "chaos" => BaseStat::Chaos,
                _ => return None,
            };
            let captured = caps
                .get(1)
                .and_then(|m| m.as_str().parse::<f64>().ok())
                .or(fallback)
                .unwrap_or(0.0);
            return Some((vec![stat], signed_value(captured)));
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
