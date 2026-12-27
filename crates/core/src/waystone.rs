use serde::{Deserialize, Serialize};

use crate::item::{ItemParser, ParsedItem, Rarity};

// MARK: - Models

#[derive(Debug, Clone, PartialEq)]
pub struct WaystoneAnalysis {
    pub tier: Option<i32>,
    pub area_level: Option<i32>,
    pub quantity: Option<i32>,
    pub rarity: Option<i32>,
    pub pack_size: Option<i32>,
    pub monster_effectiveness: Option<i32>,
    pub monster_rarity: Option<i32>,
    pub revives: Option<i32>,
    pub drop_chance: Option<i32>,
    pub mods: Vec<WaystoneModFlag>,
    pub corrupted: bool,
    pub risk_level: RiskLevel,
    pub juice_level: JuiceLevel,
    pub warnings: Vec<String>,
    pub regex_search: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RiskLevel {
    #[serde(rename = "Safe")]
    Safe,
    #[serde(rename = "Caution")]
    Caution,
    #[serde(rename = "Dangerous")]
    Dangerous,
    #[serde(rename = "Lethal")]
    Lethal,
}

impl RiskLevel {
    pub fn raw_value(&self) -> &'static str {
        match self {
            RiskLevel::Safe => "Safe",
            RiskLevel::Caution => "Caution",
            RiskLevel::Dangerous => "Dangerous",
            RiskLevel::Lethal => "Lethal",
        }
    }

    pub fn color(&self) -> &'static str {
        match self {
            RiskLevel::Safe => "7FFF7F",
            RiskLevel::Caution => "FFFF44",
            RiskLevel::Dangerous => "FF8844",
            RiskLevel::Lethal => "FF4444",
        }
    }

    pub fn all_cases() -> [RiskLevel; 4] {
        [
            RiskLevel::Safe,
            RiskLevel::Caution,
            RiskLevel::Dangerous,
            RiskLevel::Lethal,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum JuiceLevel {
    #[serde(rename = "None")]
    None,
    #[serde(rename = "Low")]
    Low,
    #[serde(rename = "Medium")]
    Medium,
    #[serde(rename = "High")]
    High,
    #[serde(rename = "Godly")]
    Godly,
}

impl JuiceLevel {
    pub fn raw_value(&self) -> &'static str {
        match self {
            JuiceLevel::None => "None",
            JuiceLevel::Low => "Low",
            JuiceLevel::Medium => "Medium",
            JuiceLevel::High => "High",
            JuiceLevel::Godly => "Godly",
        }
    }

    pub fn color(&self) -> &'static str {
        match self {
            JuiceLevel::None => "5A554C",
            JuiceLevel::Low => "C8A96E",
            JuiceLevel::Medium => "D4AF37",
            JuiceLevel::High => "FF8844",
            JuiceLevel::Godly => "FF4444",
        }
    }

    pub fn all_cases() -> [JuiceLevel; 5] {
        [
            JuiceLevel::None,
            JuiceLevel::Low,
            JuiceLevel::Medium,
            JuiceLevel::High,
            JuiceLevel::Godly,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WaystoneModFlag {
    pub text: String,
    pub severity: Severity,
    pub explanation: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Dangerous,
    Lethal,
}

impl Severity {
    pub fn raw_value(&self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Dangerous => "dangerous",
            Severity::Lethal => "lethal",
        }
    }

    pub fn all_cases() -> [Severity; 4] {
        [
            Severity::Info,
            Severity::Warning,
            Severity::Dangerous,
            Severity::Lethal,
        ]
    }
}

// MARK: - Analyzer

struct ModRule {
    pattern: &'static str, // case-insensitive substring match
    severity: Severity,
    explanation: &'static str,
}

const RULES: &[ModRule] = &[
    // Reflect
    ModRule { pattern: "reflects", severity: Severity::Lethal, explanation: "Reflects physical or elemental damage back at you" },
    ModRule { pattern: "reflect", severity: Severity::Lethal, explanation: "Reflects damage back at you" },
    // No regen
    ModRule { pattern: "cannot regenerate", severity: Severity::Dangerous, explanation: "No life or mana regeneration" },
    ModRule { pattern: "no regeneration", severity: Severity::Dangerous, explanation: "No life or mana regeneration" },
    // Reduced regen
    ModRule { pattern: "reduced life recovery", severity: Severity::Warning, explanation: "Life recovery rate reduced" },
    ModRule { pattern: "reduced mana recovery", severity: Severity::Warning, explanation: "Mana recovery rate reduced" },
    ModRule { pattern: "reduced recovery", severity: Severity::Warning, explanation: "Recovery rate reduced" },
    // Curses
    ModRule { pattern: "temporal chains", severity: Severity::Warning, explanation: "You are slowed by Temporal Chains" },
    ModRule { pattern: "enfeeble", severity: Severity::Warning, explanation: "You deal less damage and are less accurate" },
    ModRule { pattern: "elemental weakness", severity: Severity::Warning, explanation: "Your elemental resistances are lowered" },
    ModRule { pattern: "vulnerability", severity: Severity::Warning, explanation: "You take increased physical damage" },
    // Ailment avoidance
    ModRule { pattern: "avoid elemental ailments", severity: Severity::Dangerous, explanation: "Monsters avoid elemental ailments (chill, freeze, shock, ignite)" },
    ModRule { pattern: "avoid poison", severity: Severity::Warning, explanation: "Monsters avoid poison" },
    ModRule { pattern: "avoid bleeding", severity: Severity::Warning, explanation: "Monsters avoid bleeding" },
    // Resistances
    ModRule { pattern: "elemental resistances", severity: Severity::Warning, explanation: "Monsters have increased elemental resistance" },
    ModRule { pattern: "elemental resistance", severity: Severity::Warning, explanation: "Monsters have increased elemental resistance" },
    ModRule { pattern: "chaos resistance", severity: Severity::Warning, explanation: "Monsters have increased chaos resistance" },
    ModRule { pattern: "physical resistance", severity: Severity::Dangerous, explanation: "Monsters have increased physical resistance" },
    // Extra damage (current 1.0 wording: "Monsters deal X% of Damage as Extra Fire")
    ModRule { pattern: "as extra fire", severity: Severity::Warning, explanation: "Monsters deal extra fire damage" },
    ModRule { pattern: "as extra cold", severity: Severity::Warning, explanation: "Monsters deal extra cold damage" },
    ModRule { pattern: "as extra lightning", severity: Severity::Warning, explanation: "Monsters deal extra lightning damage" },
    ModRule { pattern: "as extra chaos", severity: Severity::Dangerous, explanation: "Monsters deal extra chaos damage" },
    ModRule { pattern: "extra fire damage", severity: Severity::Warning, explanation: "Monsters deal extra fire damage" },
    ModRule { pattern: "extra cold damage", severity: Severity::Warning, explanation: "Monsters deal extra cold damage" },
    ModRule { pattern: "extra lightning damage", severity: Severity::Warning, explanation: "Monsters deal extra lightning damage" },
    ModRule { pattern: "extra chaos damage", severity: Severity::Dangerous, explanation: "Monsters deal extra chaos damage" },
    ModRule { pattern: "extra physical damage", severity: Severity::Warning, explanation: "Monsters deal extra physical damage" },
    ModRule { pattern: "monsters deal", severity: Severity::Warning, explanation: "Monsters deal extra damage" },
    // Elemental ailments
    ModRule { pattern: "elemental ailment application", severity: Severity::Dangerous, explanation: "Monsters apply elemental ailments much more often" },
    // Ground effects
    ModRule { pattern: "ignited ground", severity: Severity::Dangerous, explanation: "Area has patches of Ignited Ground" },
    ModRule { pattern: "shocked ground", severity: Severity::Dangerous, explanation: "Area has patches of Shocked Ground" },
    ModRule { pattern: "chilled ground", severity: Severity::Warning, explanation: "Area has patches of Chilled Ground" },
    ModRule { pattern: "burning ground", severity: Severity::Warning, explanation: "Area has patches of Burning Ground" },
    // Cooldown recovery
    ModRule { pattern: "cooldown recovery rate", severity: Severity::Warning, explanation: "Players have less Cooldown Recovery Rate" },
    // Crit
    ModRule { pattern: "critical strike", severity: Severity::Dangerous, explanation: "Monsters have increased critical strike chance/multiplier" },
    ModRule { pattern: "powerful crit", severity: Severity::Dangerous, explanation: "Monsters have increased critical strike chance" },
    // Speed
    ModRule { pattern: "attack speed", severity: Severity::Warning, explanation: "Monsters attack faster" },
    ModRule { pattern: "cast speed", severity: Severity::Warning, explanation: "Monsters cast faster" },
    ModRule { pattern: "movement speed", severity: Severity::Warning, explanation: "Monsters move faster" },
    // Life/ES
    ModRule { pattern: "monster life", severity: Severity::Info, explanation: "Monsters have more life" },
    ModRule { pattern: "more life", severity: Severity::Info, explanation: "Monsters have more life" },
    ModRule { pattern: "energy shield", severity: Severity::Info, explanation: "Monsters have extra energy shield" },
    // Less effect of curses
    ModRule { pattern: "less effect of curses", severity: Severity::Info, explanation: "Curses are less effective on monsters" },
    // Stun
    ModRule { pattern: "cannot be stunned", severity: Severity::Warning, explanation: "Monsters cannot be stunned" },
    ModRule { pattern: "stun buildup", severity: Severity::Warning, explanation: "Monsters build stun faster" },
    ModRule { pattern: "stun threshold", severity: Severity::Info, explanation: "Monsters have increased stun threshold" },
    // Less damage
    ModRule { pattern: "less damage", severity: Severity::Warning, explanation: "You deal less damage" },
    ModRule { pattern: "reduced damage", severity: Severity::Warning, explanation: "You deal reduced damage" },
    // Area/AoE
    ModRule { pattern: "increased area", severity: Severity::Info, explanation: "Monsters have increased area of effect" },
    // Accuracy
    ModRule { pattern: "accurate", severity: Severity::Warning, explanation: "Monsters are more accurate" },
    // Ailments on hit
    ModRule { pattern: "always ignite", severity: Severity::Dangerous, explanation: "Monsters always ignite on hit" },
    ModRule { pattern: "always shock", severity: Severity::Dangerous, explanation: "Monsters always shock on hit" },
    ModRule { pattern: "always freeze", severity: Severity::Dangerous, explanation: "Monsters always freeze on hit" },
    ModRule { pattern: "always poison", severity: Severity::Dangerous, explanation: "Monsters always poison on hit" },
    ModRule { pattern: "always bleed", severity: Severity::Dangerous, explanation: "Monsters always inflict bleeding" },
    // Less block/evasion/armour
    ModRule { pattern: "cannot block", severity: Severity::Dangerous, explanation: "You cannot block" },
    ModRule { pattern: "less armour", severity: Severity::Warning, explanation: "You have less armour" },
    ModRule { pattern: "less evasion", severity: Severity::Warning, explanation: "You have less evasion" },
    // Leech
    ModRule { pattern: "cannot leech", severity: Severity::Dangerous, explanation: "You cannot leech life or mana" },
];

pub struct WaystoneAnalyzer;

impl WaystoneAnalyzer {
    /// Waystones can come as "Waystone (Tier N)" or "Rarity: Waystone".
    pub fn is_waystone(item: &ParsedItem) -> bool {
        item.rarity == Rarity::Waystone || item.name.to_lowercase().contains("waystone")
    }

    /// Analyze a waystone from clipboard text. Returns `None` if not a waystone.
    pub fn analyze(raw_text: &str) -> Option<WaystoneAnalysis> {
        let item = ItemParser::parse(raw_text)?;
        if !Self::is_waystone(&item) {
            return None;
        }
        Some(Self::analyze_item(&item))
    }

    /// Analyze a parsed waystone item.
    pub fn analyze_item(item: &ParsedItem) -> WaystoneAnalysis {
        let mut all_mods: Vec<&crate::item::Mod> = Vec::new();
        all_mods.extend(item.implicit_mods.iter());
        all_mods.extend(item.explicit_mods.iter());
        all_mods.extend(item.corrupted_mods.iter());

        // Mod-derived fallback for older formats where stats appear as mods
        let mut mod_quantity: Option<i32> = None;
        let mut mod_rarity: Option<i32> = None;
        let mut mod_pack_size: Option<i32> = None;
        let mut mod_monster_effectiveness: Option<i32> = None;
        let mut mod_monster_rarity: Option<i32> = None;
        let mut mod_revives: Option<i32> = None;
        let mut mod_drop_chance: Option<i32> = None;

        for mod_ in &all_mods {
            let text = mod_.text.to_lowercase();
            let nums = &mod_.values;
            if text.contains("rarity of items") || text.contains("increased rarity") {
                mod_rarity = nums.first().map(|v| *v as i32);
            } else if text.contains("quantity of items") || text.contains("increased quantity") {
                mod_quantity = nums.first().map(|v| *v as i32);
            } else if text.contains("pack size") {
                mod_pack_size = nums.first().map(|v| *v as i32);
            } else if text.contains("magic monsters") || text.contains("monster effectiveness") {
                mod_monster_effectiveness = nums.first().map(|v| *v as i32);
            } else if text.contains("rare monsters") || text.contains("monster rarity") {
                mod_monster_rarity = nums.first().map(|v| *v as i32);
            } else if text.contains("revives") {
                mod_revives = nums.first().map(|v| *v as i32);
            } else if text.contains("drop chance") || text.contains("waystone drop chance") {
                mod_drop_chance = nums.first().map(|v| *v as i32);
            }
        }

        // Also check implicit mods
        for mod_ in &item.implicit_mods {
            let text = mod_.text.to_lowercase();
            if text.contains("quantity") {
                mod_quantity = mod_.values.first().map(|v| *v as i32);
            } else if text.contains("rarity") {
                mod_rarity = mod_.values.first().map(|v| *v as i32);
            } else if text.contains("pack size") {
                mod_pack_size = mod_.values.first().map(|v| *v as i32);
            }
        }

        // Typed item fields take priority, then mod-derived fallback
        let area_level = item
            .waystone_monster_level
            .or(item.waystone_area_level)
            .or(item.item_level);
        let quantity = item.waystone_quantity.or(mod_quantity);
        let rarity = item.waystone_rarity.or(mod_rarity);
        let pack_size = item.waystone_pack_size.or(mod_pack_size);
        let monster_effectiveness = item
            .waystone_monster_effectiveness
            .or(mod_monster_effectiveness);
        let monster_rarity = item.waystone_monster_rarity.or(mod_monster_rarity);
        let revives = item.waystone_revives.or(mod_revives);
        let drop_chance = item.waystone_drop_chance.or(mod_drop_chance);

        // Flag every mod; unmatched mods are neutral info
        let mut flags: Vec<WaystoneModFlag> = Vec::new();
        for mod_ in &all_mods {
            let lower = mod_.text.to_lowercase();
            if let Some(rule) = RULES
                .iter()
                .find(|r| lower.contains(&r.pattern.to_lowercase()))
            {
                flags.push(WaystoneModFlag {
                    text: mod_.text.clone(),
                    severity: rule.severity,
                    explanation: rule.explanation.to_string(),
                });
            } else {
                flags.push(WaystoneModFlag {
                    text: mod_.text.clone(),
                    severity: Severity::Info,
                    explanation: "No special danger flagged".to_string(),
                });
            }
        }

        // Determine risk level (info flags are neutral and do not count)
        let risk_level = if flags.iter().any(|f| f.severity == Severity::Lethal) {
            RiskLevel::Lethal
        } else {
            let dangerous = flags
                .iter()
                .filter(|f| f.severity == Severity::Dangerous)
                .count();
            let warnings = flags
                .iter()
                .filter(|f| f.severity == Severity::Warning)
                .count();
            if dangerous >= 2 {
                RiskLevel::Dangerous
            } else if dangerous == 1 {
                RiskLevel::Dangerous
            } else if warnings >= 3 {
                RiskLevel::Dangerous
            } else if warnings >= 1 {
                RiskLevel::Caution
            } else {
                RiskLevel::Safe
            }
        };

        // Determine juice level
        let juice_level = {
            let qty = quantity.unwrap_or(0);
            let rar = rarity.unwrap_or(0);
            let pack = pack_size.unwrap_or(0);
            let score = qty as f64 * 1.0 + rar as f64 * 0.8 + pack as f64 * 1.5;

            if score >= 200.0 {
                JuiceLevel::Godly
            } else if score >= 120.0 {
                JuiceLevel::High
            } else if score >= 60.0 {
                JuiceLevel::Medium
            } else if score > 0.0 {
                JuiceLevel::Low
            } else {
                JuiceLevel::None
            }
        };

        // Build warnings text
        let mut warnings: Vec<String> = Vec::new();
        for flag in &flags {
            match flag.severity {
                Severity::Lethal => {
                    warnings.push(format!("☠ {} — {}", flag.text, flag.explanation))
                }
                Severity::Dangerous => {
                    warnings.push(format!("⚠ {} — {}", flag.text, flag.explanation))
                }
                Severity::Warning => {
                    warnings.push(format!("⚡ {} — {}", flag.text, flag.explanation))
                }
                Severity::Info => {}
            }
        }

        // Build regex search string for stash
        let regex_parts: Vec<String> = all_mods
            .iter()
            .map(|mod_| format!("\"{}\"", regex::escape(&mod_.text)))
            .collect();
        let regex_search = if regex_parts.is_empty() {
            String::new()
        } else {
            regex_parts.join(" ")
        };

        WaystoneAnalysis {
            tier: item.waystone_tier,
            area_level,
            quantity,
            rarity,
            pack_size,
            monster_effectiveness,
            monster_rarity,
            revives,
            drop_chance,
            mods: flags,
            corrupted: item.corrupted,
            risk_level,
            juice_level,
            warnings,
            regex_search,
        }
    }
}
