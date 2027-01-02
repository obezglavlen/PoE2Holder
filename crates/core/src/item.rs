use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use regex::Regex;
use serde::{Deserialize, Serialize};

// MARK: - Parsed Item Model

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedItem {
    pub rarity: Rarity,
    pub name: String,
    pub base_type: String,
    #[serde(default)]
    pub item_class: Option<String>,
    #[serde(default)]
    pub item_level: Option<i32>,
    #[serde(default)]
    pub quality: Option<i32>,
    pub corrupted: bool,
    pub identified: bool,

    // Properties (armour, weapon stats, etc.)
    #[serde(default)]
    pub properties: Vec<ItemProperty>,
    // Requirements
    #[serde(default)]
    pub requirements: Vec<ItemProperty>,
    // Mods
    #[serde(default)]
    pub implicit_mods: Vec<Mod>,
    #[serde(default)]
    pub explicit_mods: Vec<Mod>,
    #[serde(default)]
    pub crafted_mods: Vec<Mod>,
    #[serde(default)]
    pub enchant_mods: Vec<Mod>,
    #[serde(default)]
    pub fractured_mods: Vec<Mod>,
    #[serde(default)]
    pub rune_mods: Vec<Mod>,
    #[serde(default)]
    pub corrupted_mods: Vec<Mod>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub desecrated_mods: Vec<Mod>,

    // Waystone specific
    #[serde(default)]
    pub waystone_tier: Option<i32>,
    #[serde(default)]
    pub waystone_area_level: Option<i32>,
    #[serde(default)]
    pub waystone_monster_level: Option<i32>,
    #[serde(default)]
    pub waystone_quantity: Option<i32>,
    #[serde(default)]
    pub waystone_rarity: Option<i32>,
    #[serde(default)]
    pub waystone_pack_size: Option<i32>,
    #[serde(default)]
    pub waystone_monster_rarity: Option<i32>,
    #[serde(default)]
    pub waystone_monster_effectiveness: Option<i32>,
    #[serde(default)]
    pub waystone_revives: Option<i32>,
    #[serde(default)]
    pub waystone_drop_chance: Option<i32>,

    // Gem specific
    #[serde(default)]
    pub gem_level: Option<i32>,
    #[serde(default)]
    pub gem_max_level: Option<i32>,

    // Calculated
    #[serde(default)]
    pub dps: Option<f64>,
    #[serde(default)]
    pub physical_dps: Option<f64>,
    #[serde(default)]
    pub elemental_dps: Option<f64>,
    #[serde(default)]
    pub armour: Option<i32>,
    #[serde(default)]
    pub evasion: Option<i32>,
    #[serde(default)]
    pub energy_shield: Option<i32>,
    #[serde(default)]
    pub block_chance: Option<i32>,
    #[serde(default)]
    pub ward: Option<i32>,
    #[serde(default)]
    pub spirit: Option<i32>,
    #[serde(default)]
    pub attacks_per_second: Option<f64>,
    #[serde(default)]
    pub crit_chance: Option<f64>,
    #[serde(default)]
    pub physical_damage_min: Option<i32>,
    #[serde(default)]
    pub physical_damage_max: Option<i32>,
    #[serde(default)]
    pub elemental_damage_min: Option<i32>,
    #[serde(default)]
    pub elemental_damage_max: Option<i32>,
}

/// Upper bound for prefilled equipment filters, allowing for trade's potential
/// 20% quality values as well as the item's currently displayed values.
pub fn trade_equipment_upper_bound(item: &ParsedItem, index: usize, value: f64) -> f64 {
    let quality = item.quality.unwrap_or(0).max(0) as f64;
    let factor = 120.0 / (100.0 + quality);
    let factor = factor.max(1.0);
    match index {
        // Total DPS includes elemental damage, which quality does not improve.
        0 => match parsed_item_derived(item).physical_dps {
            Some(physical) => value + physical.max(0.0) * (factor - 1.0),
            None => value * factor,
        },
        1 | 3 | 4 | 5 => value * factor,
        _ => value,
    }
}

#[cfg(test)]
mod trade_quality_tests {
    use super::*;

    #[test]
    fn equipment_upper_bound_accounts_for_current_quality_and_physical_dps_only() {
        let mut item = ParsedItem::new(Rarity::Rare, "Test", "Test");
        item.physical_dps = Some(100.0);
        assert!((trade_equipment_upper_bound(&item, 0, 300.0) - 320.0).abs() < 1e-9);
        for index in [1, 3, 4, 5] {
            assert!((trade_equipment_upper_bound(&item, index, 100.0) - 120.0).abs() < 1e-9);
        }
        for index in [2, 6, 7, 8, 9, 10] {
            assert_eq!(trade_equipment_upper_bound(&item, index, 100.0), 100.0);
        }
        item.quality = Some(10);
        assert!((trade_equipment_upper_bound(&item, 3, 110.0) - 120.0).abs() < 1e-9);
        item.quality = Some(40);
        assert_eq!(trade_equipment_upper_bound(&item, 3, 140.0), 140.0);
    }
}

impl ParsedItem {
    pub fn new(rarity: Rarity, name: impl Into<String>, base_type: impl Into<String>) -> Self {
        Self {
            rarity,
            name: name.into(),
            base_type: base_type.into(),
            item_class: None,
            item_level: None,
            quality: None,
            corrupted: false,
            identified: true,
            properties: Vec::new(),
            requirements: Vec::new(),
            implicit_mods: Vec::new(),
            explicit_mods: Vec::new(),
            crafted_mods: Vec::new(),
            enchant_mods: Vec::new(),
            fractured_mods: Vec::new(),
            rune_mods: Vec::new(),
            corrupted_mods: Vec::new(),
            desecrated_mods: Vec::new(),
            waystone_tier: None,
            waystone_area_level: None,
            waystone_monster_level: None,
            waystone_quantity: None,
            waystone_rarity: None,
            waystone_pack_size: None,
            waystone_monster_rarity: None,
            waystone_monster_effectiveness: None,
            waystone_revives: None,
            waystone_drop_chance: None,
            gem_level: None,
            gem_max_level: None,
            dps: None,
            physical_dps: None,
            elemental_dps: None,
            armour: None,
            evasion: None,
            energy_shield: None,
            block_chance: None,
            ward: None,
            spirit: None,
            attacks_per_second: None,
            crit_chance: None,
            physical_damage_min: None,
            physical_damage_max: None,
            elemental_damage_min: None,
            elemental_damage_max: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Rarity {
    #[serde(rename = "Normal")]
    Normal,
    #[serde(rename = "Magic")]
    Magic,
    #[serde(rename = "Rare")]
    Rare,
    #[serde(rename = "Unique")]
    Unique,
    #[serde(rename = "Currency")]
    Currency,
    #[serde(rename = "Gem")]
    Gem,
    #[serde(rename = "Waystone")]
    Waystone,
    #[serde(rename = "unknown")]
    Unknown,
}

impl Rarity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Rarity::Normal => "Normal",
            Rarity::Magic => "Magic",
            Rarity::Rare => "Rare",
            Rarity::Unique => "Unique",
            Rarity::Currency => "Currency",
            Rarity::Gem => "Gem",
            Rarity::Waystone => "Waystone",
            Rarity::Unknown => "unknown",
        }
    }

    pub fn from_raw(value: &str) -> Option<Rarity> {
        match value {
            "Normal" => Some(Rarity::Normal),
            "Magic" => Some(Rarity::Magic),
            "Rare" => Some(Rarity::Rare),
            "Unique" => Some(Rarity::Unique),
            "Currency" => Some(Rarity::Currency),
            "Gem" => Some(Rarity::Gem),
            "Waystone" => Some(Rarity::Waystone),
            "unknown" => Some(Rarity::Unknown),
            _ => None,
        }
    }
}

// Equality and hashing are by `text` only (matching the Swift implementation).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mod {
    pub text: String,
    #[serde(default)]
    pub tier: Option<i32>,
    #[serde(default)]
    pub values: Vec<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "rollRange")]
    pub roll_range: Option<[f64; 2]>,
}

impl PartialEq for Mod {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for Mod {}

impl Hash for Mod {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.text.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemProperty {
    pub name: String,
    pub values: Vec<Vec<String>>,
    #[serde(default)]
    pub display_mode: Option<i32>,
    #[serde(default, rename = "type")]
    pub r#type: Option<i32>,
}

// MARK: - Parser

pub struct ItemParser;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Header,
    Properties,
    Requirements,
    Mods,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModCategory {
    Implicit,
    Explicit,
    Crafted,
    Enchant,
    Fractured,
    Rune,
    Corrupted,
    Desecrated,
}

const PROPERTY_NAMES: &[&str] = &[
    "quality",
    "physical damage",
    "elemental damage",
    "fire damage",
    "cold damage",
    "lightning damage",
    "chaos damage",
    "critical hit chance",
    "critical strike chance",
    "attacks per second",
    "reload time",
    "armour",
    "evasion rating",
    "evasion",
    "energy shield",
    "ward",
    "runic ward",
    "block chance",
    "chance to block",
    "spirit",
    "waystone tier",
    "waystone drop chance",
    "waystone drop chance modifier",
    "monster pack size",
    "waystone pack size",
    "waystone packsize",
    "waystone iir",
    "waystone revives",
    "uses remaining",
    "uses left",
    "remaining uses",
    "uses",
    "area level",
    "charm slots",
    "sockets",
    "rune",
    "limited to",
    "radius",
    "stack size",
    "level",
    "monster level",
    "revives available",
    "item rarity",
    "item quantity",
    "pack size",
    "monster rarity",
    "monster effectiveness",
];

const REQUIREMENT_NAMES: &[&str] = &[
    "level",
    "str",
    "dex",
    "int",
    "strength",
    "dexterity",
    "intelligence",
];

fn property_names_set() -> &'static HashSet<&'static str> {
    static SET: std::sync::OnceLock<HashSet<&'static str>> = std::sync::OnceLock::new();
    SET.get_or_init(|| PROPERTY_NAMES.iter().copied().collect())
}

fn requirement_names_set() -> &'static HashSet<&'static str> {
    static SET: std::sync::OnceLock<HashSet<&'static str>> = std::sync::OnceLock::new();
    SET.get_or_init(|| REQUIREMENT_NAMES.iter().copied().collect())
}

impl ItemParser {
    // MARK: - Public

    /// Parse clipboard text from the game. Returns `None` if it doesn't look like a PoE2 item.
    pub fn parse(raw_text: &str) -> Option<ParsedItem> {
        let lines: Vec<String> = raw_text
            .split('\n')
            .map(|l| {
                l.replace(
                    ['\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{feff}'],
                    "",
                )
                .trim()
                .to_string()
            })
            .filter(|l| !l.is_empty())
            .collect();

        if lines.len() < 2 {
            return None;
        }

        // Split into sections on "--------" separator lines.
        let mut sections: Vec<Vec<String>> = Vec::new();
        let mut current: Vec<String> = Vec::new();
        for line in &lines {
            if is_separator(line) {
                if !current.is_empty() {
                    sections.push(std::mem::take(&mut current));
                }
            } else {
                current.push(line.clone());
            }
        }
        if !current.is_empty() {
            sections.push(current);
        }

        let header = sections.first()?;
        let (rarity, name, base_type, consumed) = parse_item_class(header)?;

        let mut item = ParsedItem::new(rarity, name, base_type);

        if let Some(first_line) = header.first() {
            if first_line.starts_with("Item Class:") {
                let value = first_line[11..].trim();
                if !value.is_empty() {
                    item.item_class = Some(value.to_string());
                }
            }
        }

        // Anything left in the header block (e.g. a direct "Waystone (Tier 1)" copy).
        for line in header.iter().skip(consumed) {
            parse_section(&mut item, &[line.clone()]);
        }
        let mut has_mod_section = false;
        for section in sections.iter().skip(1) {
            if item.rarity == Rarity::Unique
                && has_mod_section
                && detect_section(section) == Section::Mods
                && !section.iter().any(|line| is_unique_modifier(line))
            {
                continue;
            }
            has_mod_section |= detect_section(section) == Section::Mods;
            parse_section(&mut item, section);
        }

        // A bare name and base type need a game property to distinguish them
        // from two unrelated lines of clipboard text.
        if item.rarity == Rarity::Unique
            && item.item_class.is_none()
            && !header[0].starts_with("Rarity:")
            && item.item_level.is_none()
        {
            return None;
        }

        if item.rarity == Rarity::Waystone && item.waystone_tier.is_none() {
            item.waystone_tier = first_int(&item.name, r"\(Tier:?\s*(\d+)\)")
                .or_else(|| first_int(&item.base_type, r"\(Tier:?\s*(\d+)\)"));
        }

        calculate_derived(&mut item);
        Some(item)
    }
}

// MARK: - Section Detection

fn is_separator(line: &str) -> bool {
    line.chars().count() >= 3 && line.chars().all(|c| c == '-')
}

fn split_property(line: &str) -> Option<(String, String)> {
    let colon = line.find(':')?;
    let name = line[..colon].trim();
    let value = line[colon + 1..].trim();
    if name.is_empty() || value.is_empty() {
        return None;
    }
    Some((name.to_string(), value.to_string()))
}

fn is_property_line(line: &str) -> bool {
    let Some((name, _)) = split_property(line) else {
        return false;
    };
    let lower = name.to_lowercase();
    property_names_set().contains(lower.as_str()) || lower.starts_with("quality (")
}

fn is_requirement_line(line: &str) -> bool {
    let Some((name, _)) = split_property(line) else {
        return false;
    };
    requirement_names_set().contains(name.to_lowercase().as_str())
}

fn is_flag_line(line: &str) -> bool {
    [
        "Corrupted",
        "Twice Corrupted",
        "Unidentified",
        "Mirrored",
        "Sanctified",
        "Desecrated",
        "Veiled",
        "Unrevealed",
        "Double Corrupted",
    ]
    .contains(&line)
}

fn detect_section(lines: &[String]) -> Section {
    let Some(first) = lines.first() else {
        return Section::Unknown;
    };

    if first.starts_with("Requirements:") || first.starts_with("Requires:") {
        return Section::Requirements;
    }
    if first.starts_with("Item Level:")
        && lines
            .iter()
            .skip(1)
            .all(|line| is_flag_line(line) || is_property_line(line))
    {
        return Section::Header;
    }
    if lines.iter().all(|l| is_flag_line(l)) {
        return Section::Header;
    }
    if lines.iter().any(|l| is_property_line(l)) {
        // "Level:" alone is a gem property; alongside Str/Dex/Int it is a requirements block.
        if lines
            .iter()
            .any(|l| is_requirement_line(l) && !is_property_line(l))
        {
            return Section::Requirements;
        }
        return Section::Properties;
    }
    if lines.iter().all(|l| is_requirement_line(l)) {
        return Section::Requirements;
    }
    Section::Mods
}

// MARK: - First line parsing

fn parse_item_class(lines: &[String]) -> Option<(Rarity, String, String, usize)> {
    let mut index = 0;
    let mut item_class = String::new();

    if index < lines.len() && lines[index].starts_with("Item Class:") {
        item_class = lines[index][11..].trim().to_string();
        index += 1;
    }

    let mut rarity: Option<Rarity> = None;
    if index < lines.len() && lines[index].starts_with("Rarity:") {
        let rarity_str = lines[index][7..].trim();
        rarity = Some(Rarity::from_raw(rarity_str).unwrap_or(Rarity::Unknown));
        index += 1;
    }

    let name_lines = &lines[index.min(lines.len())..];
    let first = name_lines.first()?;

    let mut resolved = match rarity {
        Some(r) => r,
        None => {
            // Direct item line: "Waystone (Tier 1)"
            if item_class == "Waystones"
                || (first.starts_with("Waystone ")
                    && first_int(first, r"\(Tier:?\s*(\d+)\)").is_some())
            {
                return Some((Rarity::Waystone, first.clone(), first.clone(), index + 1));
            }
            if item_class.contains("Gem") {
                return Some((Rarity::Gem, first.clone(), first.clone(), index + 1));
            }
            // No Rarity line: "Item Name" followed by "Base Type"
            if name_lines.len() < 2 {
                return None;
            }
            return Some((
                Rarity::Unique,
                name_lines[0].clone(),
                name_lines[1].clone(),
                index + 2,
            ));
        }
    };

    let has_name_and_base = resolved == Rarity::Rare || resolved == Rarity::Unique;

    if item_class == "Waystones" {
        resolved = Rarity::Waystone;
    } else if item_class.contains("Gem")
        && (resolved == Rarity::Normal
            || resolved == Rarity::Magic
            || resolved == Rarity::Unknown)
    {
        resolved = Rarity::Gem;
    }

    if resolved == Rarity::Unknown {
        return None;
    }

    // Craft of Exile prefixes custom items with a placeholder name even at normal rarity.
    if resolved == Rarity::Normal && first == "Crafted Item" && name_lines.len() >= 2 {
        return Some((resolved, name_lines[1].clone(), name_lines[1].clone(), index + 2));
    }

    // Rare and unique items have separate name and base type lines.
    if has_name_and_base && name_lines.len() >= 2 {
        return Some((
            resolved,
            name_lines[0].clone(),
            name_lines[1].clone(),
            index + 2,
        ));
    }

    Some((resolved, first.clone(), first.clone(), index + 1))
}

// MARK: - Section parsing

fn parse_section(item: &mut ParsedItem, lines: &[String]) {
    match detect_section(lines) {
        Section::Header => parse_header(item, lines),
        Section::Properties => parse_properties(item, lines),
        Section::Requirements => parse_requirements(item, lines),
        Section::Mods => parse_mods(item, lines),
        Section::Unknown => {}
    }
}

fn parse_header(item: &mut ParsedItem, lines: &[String]) {
    for line in lines {
        if let Some(rest) = line.strip_prefix("Item Level:") {
            item.item_level = clean_value(rest).parse::<i32>().ok();
        } else if matches!(
            line.as_str(),
            "Corrupted" | "Twice Corrupted" | "Double Corrupted"
        ) {
            item.corrupted = true;
        } else if line == "Unidentified" {
            item.identified = false;
        } else if is_property_line(line) {
            parse_properties(item, &[line.clone()]);
        } else if is_requirement_line(line) {
            parse_requirements(item, &[line.clone()]);
        }
    }
}

fn parse_properties(item: &mut ParsedItem, lines: &[String]) {
    for line in lines {
        if let Some(rest) = line.strip_prefix("Item Level:") {
            item.item_level = clean_value(rest).parse::<i32>().ok();
            continue;
        }
        if matches!(
            line.as_str(),
            "Corrupted" | "Twice Corrupted" | "Double Corrupted"
        ) {
            item.corrupted = true;
            continue;
        }
        if line == "Unidentified" {
            item.identified = false;
            continue;
        }
        let Some((name, raw_value)) = split_property(line) else {
            parse_mods(item, &[line.clone()]);
            continue;
        };

        let lower = name.to_lowercase();
        if !(property_names_set().contains(lower.as_str()) || lower.starts_with("quality (")) {
            parse_mods(item, &[line.clone()]);
            continue;
        }

        if lower == "level" && item.rarity == Rarity::Gem {
            let cleaned = clean_value(&raw_value);
            let level_text = cleaned.split_whitespace().next().unwrap_or("");
            if let Ok(level) = level_text.parse::<i32>() {
                item.gem_level = Some(level);
                if raw_value.contains("(Max)") {
                    item.gem_max_level = Some(level);
                }
            }
        }

        let value = clean_value(&raw_value);
        let values: Vec<String> = value.split(',').map(|v| v.trim().to_string()).collect();
        item.properties.push(ItemProperty {
            name: name.clone(),
            values: values.iter().map(|v| vec![v.clone()]).collect(),
            display_mode: None,
            r#type: None,
        });

        let parsed_single = || parse_single_value(&value) as i32;
        match lower.as_str() {
            "quality" => item.quality = Some(parsed_single()),
            _ if lower.starts_with("quality (") => item.quality = Some(parsed_single()),
            "waystone tier" => item.waystone_tier = Some(parsed_single()),
            "area level" => item.waystone_area_level = Some(parsed_single()),
            "monster level" => item.waystone_monster_level = Some(parsed_single()),
            "waystone revives" | "revives available" => {
                item.waystone_revives = Some(parsed_single())
            }
            "waystone iir" | "item rarity" => item.waystone_rarity = Some(parsed_single()),
            "item quantity" => item.waystone_quantity = Some(parsed_single()),
            "waystone packsize" | "waystone pack size" | "monster pack size" | "pack size" => {
                item.waystone_pack_size = Some(parsed_single())
            }
            "waystone drop chance modifier" | "waystone drop chance" => {
                item.waystone_drop_chance = Some(parsed_single())
            }
            "monster rarity" => item.waystone_monster_rarity = Some(parsed_single()),
            "monster effectiveness" => {
                item.waystone_monster_effectiveness = Some(parsed_single())
            }
            _ => {}
        }
    }
}

fn parse_requirements(item: &mut ParsedItem, lines: &[String]) {
    for line in lines {
        if line.starts_with("Requirements:") || line.starts_with("Requires:") {
            continue;
        }
        let Some((name, raw_value)) = split_property(line) else {
            continue;
        };
        let value = clean_value(&raw_value);
        let values: Vec<String> = value.split(',').map(|v| v.trim().to_string()).collect();
        item.requirements.push(ItemProperty {
            name,
            values: values.iter().map(|v| vec![v.clone()]).collect(),
            display_mode: None,
            r#type: None,
        });
    }
}

struct RawModGroup {
    tier: Option<i32>,
    category: Option<ModCategory>,
    lines: Vec<String>,
    ranges: Vec<Option<[f64; 2]>>,
    is_header_group: bool,
}

fn parse_mods(item: &mut ParsedItem, lines: &[String]) {
    let mut groups: Vec<RawModGroup> = Vec::new();
    let mut open_header_index: Option<usize> = None;
    let mut pending_tier: Option<i32> = None;
    let mut pending_category: Option<ModCategory> = None;
    let mut skip_until = 0;
    for (index, line) in lines.iter().enumerate() {
        if index < skip_until {
            continue;
        }
        if let Some(count) = reminder_lines(&lines[index..]) {
            skip_until = index + count;
            continue;
        }

        if is_flavor_line(line) || line.ends_with(" Attribute Requirements") && line.contains("% ")
        {
            open_header_index = None;
            continue;
        }

        // Advanced copy modifier header: { Prefix Modifier "Hale" (Tier: 3) — Life }
        if line.starts_with('{') && line.ends_with('}') {
            pending_tier = first_int(line, r"(?i)\(Tier:\s*(\d+)\)");
            pending_category = category_from_advanced_header(line);
            groups.push(RawModGroup {
                tier: pending_tier,
                category: pending_category,
                lines: Vec::new(),
                ranges: Vec::new(),
                is_header_group: true,
            });
            open_header_index = Some(groups.len() - 1);
            continue;
        }

        if matches!(
            line.as_str(),
            "Corrupted" | "Twice Corrupted" | "Double Corrupted"
        ) {
            item.corrupted = true;
            open_header_index = None;
            continue;
        }
        if line == "Unidentified" {
            item.identified = false;
            open_header_index = None;
            continue;
        }
        if is_flag_line(line) {
            open_header_index = None;
            continue;
        }
        if let Some(rest) = line.strip_prefix("Item Level:") {
            item.item_level = clean_value(rest).parse::<i32>().ok();
            open_header_index = None;
            continue;
        }
        if let Some(header_category) = section_header_category(line) {
            pending_tier = None;
            pending_category = Some(header_category);
            open_header_index = None;
            continue;
        }
        if is_property_line(line) {
            parse_properties(item, &[line.clone()]);
            open_header_index = None;
            continue;
        }

        // Unknown section header (e.g. "Monster Mods:") — not a modifier.
        if line.ends_with(':') {
            open_header_index = None;
            continue;
        }

        let mut text = line
            .trim_end_matches(" — Unscalable Value")
            .trim_end_matches(" – Unscalable Value")
            .trim_end_matches(" - Unscalable Value")
            .to_string();
        let mut mod_category = pending_category;
        if let Some(tag) = trailing_tag(&text) {
            text.truncate(text.len() - tag.len() - 2);
            text = text.trim().to_string();
            mod_category = category_for_tag(tag).or(mod_category);
        }

        // Tier annotation on the mod line: "text (Tier: N)".
        let mut tier = pending_tier;
        static TIER: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
        let re = TIER.get_or_init(|| Regex::new(r"(?i)\(Tier:\s*(\d+)\)").unwrap());
        if let Some(caps) = re.captures(&text) {
            tier = caps[1].parse().ok();
            text = re.replace(&text, "").into_owned();
        }

        let (text, range) = strip_roll_ranges(&text);

        if text.is_empty() {
            continue;
        }

        if mod_category.is_none() && text.starts_with("Grants Skill:") {
            mod_category = Some(ModCategory::Implicit);
        }

        if let Some(index) = open_header_index {
            groups[index].lines.push(text);
            groups[index].ranges.push(range);
            if let Some(category) = mod_category {
                groups[index].category = Some(category);
            }
            if let Some(tier) = tier {
                groups[index].tier = Some(tier);
            }
        } else {
            groups.push(RawModGroup {
                tier,
                category: Some(mod_category.unwrap_or(ModCategory::Explicit)),
                lines: vec![text],
                ranges: vec![range],
                is_header_group: false,
            });
        }
    }

    // Segment each advanced header independently. Plain lines can wrap across
    // adjacent lines of the same type, but never across a new header.
    let mut groups = groups.into_iter().peekable();
    while let Some(mut group) = groups.next() {
        let category = group.category.unwrap_or(ModCategory::Explicit);
        if !group.is_header_group {
            while groups.peek().is_some_and(|next| {
                !next.is_header_group && next.category == group.category && next.tier == group.tier
            }) {
                let next = groups.next().unwrap();
                group.lines.extend(next.lines);
                group.ranges.extend(next.ranges);
            }
        }
        let mut cursor = 0;
        for segment in crate::stat_templates::StatTemplates::shared().segment(&group.lines) {
            let text = segment.join(" ");
            let end = cursor + segment.len();
            let roll_range = group.ranges[cursor..end].iter().flatten().next().copied();
            cursor = end;
            append_mod(
                item,
                Mod {
                    values: extract_values(&text),
                    text,
                    tier: group.tier,
                    roll_range,
                },
                category,
            );
        }
    }
}

fn strip_roll_ranges(text: &str) -> (String, Option<[f64; 2]>) {
    static RANGE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let range = RANGE.get_or_init(|| {
        Regex::new(r"(\d)\((-?\d+(?:\.\d+)?)(?:[-–—](-?\d+(?:\.\d+)?))?\)").unwrap()
    });
    let mut first = None;
    let stripped = range.replace_all(text, |caps: &regex::Captures<'_>| {
        if first.is_none() {
            let low = caps[2].parse::<f64>().unwrap();
            let high = caps
                .get(3)
                .map_or(low, |v| v.as_str().parse::<f64>().unwrap());
            first = Some([low.min(high), low.max(high)]);
        }
        caps[1].to_string()
    });
    (stripped.trim().to_string(), first)
}

fn append_mod(item: &mut ParsedItem, mod_: Mod, category: ModCategory) {
    match category {
        ModCategory::Implicit => item.implicit_mods.push(mod_),
        ModCategory::Explicit => item.explicit_mods.push(mod_),
        ModCategory::Crafted => item.crafted_mods.push(mod_),
        ModCategory::Enchant => item.enchant_mods.push(mod_),
        ModCategory::Fractured => item.fractured_mods.push(mod_),
        ModCategory::Rune => item.rune_mods.push(mod_),
        ModCategory::Corrupted => item.corrupted_mods.push(mod_),
        ModCategory::Desecrated => item.desecrated_mods.push(mod_),
    }
}

// MARK: - Mod helpers

fn is_unique_modifier(line: &str) -> bool {
    line.starts_with(['{', '+', '-'])
        || line.starts_with(|c: char| c.is_ascii_digit())
        || trailing_tag(line).is_some()
        || section_header_category(line).is_some()
        || [
            "Remembrancing ",
            "Glorifying ",
            "Passives in Radius ",
            "Only affects Passives ",
            "Allocates ",
            "Small Passive Skills in Radius ",
            "Notable Passive Skills in Radius ",
        ]
        .iter()
        .any(|prefix| line.starts_with(prefix))
}

fn reminder_lines(lines: &[String]) -> Option<usize> {
    let first = &lines[0];
    let lower = first.to_ascii_lowercase();
    if lower == "all added passive skills are small unless otherwise specified"
        || lower == "added passive skills are never considered to be in radius by other jewels"
        || (lower.contains(" exposure applies -") && lower.ends_with(" seconds"))
    {
        return Some(1);
    }
    if !first.starts_with('(') {
        return None;
    }
    // Only consume a complete explanation. An open parenthesis must not hide
    // the following modifier or the next advanced description.
    let mut text = String::new();
    for (i, line) in lines.iter().take(4).enumerate() {
        if i > 0
            && (line.starts_with(['{', '+', '-']) || line.starts_with(|c: char| c.is_ascii_digit()))
        {
            break;
        }
        text.push_str(line);
        let mut trimmed = text.trim_end_matches('.');
        if let Some(tag) = trailing_tag(trimmed) {
            trimmed = trimmed[..trimmed.len() - tag.len() - 2]
                .trim_end()
                .trim_end_matches('.');
        }
        if trimmed.contains(')') {
            return (trimmed.ends_with(')')
                && trimmed.contains(' ')
                && trimmed.contains(|c: char| c.is_alphabetic()))
            .then_some(i + 1);
        }
        text.push(' ');
    }
    None
}

fn is_flavor_line(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.starts_with("can be used in a map device")
        || lower.contains("waystones can only be used once")
        || lower.starts_with("right click to use")
        || lower.starts_with("travel to ")
        || lower.starts_with("open a portal")
}

fn trailing_tag(line: &str) -> Option<&'static str> {
    const TAGS: &[&str] = &[
        "implicit",
        "explicit",
        "rune",
        "augment",
        "augmented",
        "enchant",
        "fractured",
        "crafted",
        "corrupted",
        "desecrated",
        "mutated",
    ];
    let tag = line.strip_suffix(')')?.rsplit_once('(')?.1;
    TAGS.iter().copied().find(|t| tag.eq_ignore_ascii_case(t))
}

fn category_for_tag(tag: &str) -> Option<ModCategory> {
    match tag {
        "implicit" => Some(ModCategory::Implicit),
        "rune" | "augment" | "augmented" => Some(ModCategory::Rune),
        "explicit" => Some(ModCategory::Explicit),
        "desecrated" => Some(ModCategory::Desecrated),
        "enchant" => Some(ModCategory::Enchant),
        "fractured" => Some(ModCategory::Fractured),
        "crafted" => Some(ModCategory::Crafted),
        "corrupted" => Some(ModCategory::Corrupted),
        _ => None,
    }
}

fn category_from_advanced_header(line: &str) -> Option<ModCategory> {
    let head = line
        .trim_start_matches('{')
        .trim()
        .split('"')
        .next()?
        .to_ascii_lowercase();
    if head.contains("desecrated") {
        return Some(ModCategory::Desecrated);
    }
    if head.contains("fractured") {
        return Some(ModCategory::Fractured);
    }
    if head.contains("crafted") {
        return Some(ModCategory::Crafted);
    }
    match head.split_whitespace().next()? {
        "implicit" => Some(ModCategory::Implicit),
        "enchant" | "enchantment" => Some(ModCategory::Enchant),
        "rune" | "augment" => Some(ModCategory::Rune),
        "corrupted" => Some(ModCategory::Corrupted),
        "prefix" | "suffix" | "explicit" => Some(ModCategory::Explicit),
        _ => None,
    }
}

fn section_header_category(line: &str) -> Option<ModCategory> {
    match line {
        "Implicit:" => Some(ModCategory::Implicit),
        "Explicit Modifiers:" => Some(ModCategory::Explicit),
        "Crafted Modifiers:" => Some(ModCategory::Crafted),
        "Enchantments:" => Some(ModCategory::Enchant),
        "Fractured Modifiers:" => Some(ModCategory::Fractured),
        "Rune Modifiers:" | "Augments:" => Some(ModCategory::Rune),
        "Desecrated Modifiers:" => Some(ModCategory::Desecrated),
        "Corrupted Modifiers:" => Some(ModCategory::Corrupted),
        _ => None,
    }
}

fn first_int(text: &str, pattern: &str) -> Option<i32> {
    let regex = Regex::new(pattern).ok()?;
    let captures = regex.captures(text)?;
    captures.get(1)?.as_str().parse::<i32>().ok()
}

pub(crate) fn extract_values(text: &str) -> Vec<f64> {
    static NUMBERS: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    NUMBERS
        .get_or_init(|| Regex::new(r"-?\d+(?:\.\d+)?").unwrap())
        .find_iter(text)
        .filter_map(|m| m.as_str().parse::<f64>().ok())
        .collect()
}

fn clean_value(value: &str) -> String {
    value
        .replace(" (augmented)", "")
        .replace(" (unmet)", "")
        .replace(" (local)", "")
        .trim()
        .to_string()
}

// MARK: - Derived values

/// Stats calculated from item property rows (shared by the clipboard parser and trade cards).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DerivedStats {
    pub dps: Option<f64>,
    pub physical_dps: Option<f64>,
    pub elemental_dps: Option<f64>,
    pub armour: Option<i32>,
    pub evasion: Option<i32>,
    pub energy_shield: Option<i32>,
    pub block_chance: Option<i32>,
    pub ward: Option<i32>,
    pub spirit: Option<i32>,
    pub attacks_per_second: Option<f64>,
    pub crit_chance: Option<f64>,
    pub physical_damage_min: Option<i32>,
    pub physical_damage_max: Option<i32>,
    pub elemental_damage_min: Option<i32>,
    pub elemental_damage_max: Option<i32>,
    pub waystone_tier: Option<i32>,
    pub waystone_area_level: Option<i32>,
}

/// Derives combat/defence stats from `(property name, value rows)` pairs.
pub fn derive_property_stats<'a, I>(properties: I) -> DerivedStats
where
    I: IntoIterator<Item = (&'a str, &'a [Vec<String>])>,
{
    let mut derived = DerivedStats::default();
    let mut phys_min: f64 = 0.0;
    let mut phys_max: f64 = 0.0;
    let mut elem_min: f64 = 0.0;
    let mut elem_max: f64 = 0.0;
    let mut chaos_min: f64 = 0.0;
    let mut chaos_max: f64 = 0.0;

    for (name, values) in properties {
        let value = values
            .first()
            .and_then(|v| v.first())
            .map(|s| s.as_str())
            .unwrap_or("");
        match name.trim().to_lowercase().as_str() {
            "physical damage" => {
                if let Some((min, max)) = parse_damage_range(value) {
                    phys_min = min;
                    phys_max = max;
                }
            }
            "elemental damage" => {
                for part in values {
                    let part_value = part.first().map(|s| s.as_str()).unwrap_or("");
                    if let Some((min, max)) = parse_damage_range(part_value) {
                        elem_min += min;
                        elem_max += max;
                    }
                }
            }
            "fire damage" => {
                if let Some((min, max)) = parse_damage_range(value) {
                    elem_min += min;
                    elem_max += max;
                }
            }
            "cold damage" => {
                if let Some((min, max)) = parse_damage_range(value) {
                    elem_min += min;
                    elem_max += max;
                }
            }
            "lightning damage" => {
                if let Some((min, max)) = parse_damage_range(value) {
                    elem_min += min;
                    elem_max += max;
                }
            }
            "chaos damage" => {
                if let Some((min, max)) = parse_damage_range(value) {
                    chaos_min = min;
                    chaos_max = max;
                }
            }
            "attacks per second" => {
                derived.attacks_per_second = Some(parse_single_value(value));
            }
            "critical hit chance" | "critical strike chance" => {
                derived.crit_chance = Some(parse_single_value(value));
            }
            "armour" => derived.armour = Some(parse_single_value(value) as i32),
            "evasion rating" | "evasion" => {
                derived.evasion = Some(parse_single_value(value) as i32)
            }
            "energy shield" => derived.energy_shield = Some(parse_single_value(value) as i32),
            "runic ward" | "ward" => derived.ward = Some(parse_single_value(value) as i32),
            "block chance" | "chance to block" => {
                derived.block_chance = Some(parse_single_value(value) as i32)
            }
            "spirit" => derived.spirit = Some(parse_single_value(value) as i32),
            "waystone tier" => derived.waystone_tier = Some(parse_single_value(value) as i32),
            "area level" => derived.waystone_area_level = Some(parse_single_value(value) as i32),
            _ => {}
        }
    }

    derived.physical_damage_min = Some(phys_min as i32);
    derived.physical_damage_max = Some(phys_max as i32);
    derived.elemental_damage_min = Some(elem_min as i32);
    derived.elemental_damage_max = Some(elem_max as i32);

    let aps = derived.attacks_per_second.unwrap_or(1.0);

    if phys_max > 0.0 {
        derived.physical_dps = Some((phys_min + phys_max) / 2.0 * aps);
    }
    if elem_max > 0.0 {
        derived.elemental_dps = Some((elem_min + elem_max) / 2.0 * aps);
    }
    let total_min = phys_min + elem_min + chaos_min;
    let total_max = phys_max + elem_max + chaos_max;
    if total_max > 0.0 && derived.attacks_per_second.is_some() {
        derived.dps = Some((total_min + total_max) / 2.0 * aps);
    }
    derived
}

/// Merged derived stats for a parsed item: property-derived values with parsed fields
/// winning where set. Parser zero-filled damage ranges count as absent, and waystones
/// ignore property crit chance like the parser.
pub fn parsed_item_derived(item: &ParsedItem) -> DerivedStats {
    let property_derived = derive_property_stats(
        item.properties
            .iter()
            .map(|property| (property.name.as_str(), property.values.as_slice())),
    );
    let range = |lo: Option<i32>,
                 hi: Option<i32>,
                 fallback_lo: Option<i32>,
                 fallback_hi: Option<i32>| {
        if hi.unwrap_or(0) > 0 {
            (lo, hi)
        } else if fallback_hi.unwrap_or(0) > 0 {
            (fallback_lo, fallback_hi)
        } else {
            (lo.or(fallback_lo), hi.or(fallback_hi))
        }
    };
    let (physical_damage_min, physical_damage_max) = range(
        item.physical_damage_min,
        item.physical_damage_max,
        property_derived.physical_damage_min,
        property_derived.physical_damage_max,
    );
    let (elemental_damage_min, elemental_damage_max) = range(
        item.elemental_damage_min,
        item.elemental_damage_max,
        property_derived.elemental_damage_min,
        property_derived.elemental_damage_max,
    );
    DerivedStats {
        dps: item.dps.or(property_derived.dps),
        physical_dps: item.physical_dps.or(property_derived.physical_dps),
        elemental_dps: item.elemental_dps.or(property_derived.elemental_dps),
        armour: item.armour.or(property_derived.armour),
        evasion: item.evasion.or(property_derived.evasion),
        energy_shield: item.energy_shield.or(property_derived.energy_shield),
        block_chance: item.block_chance.or(property_derived.block_chance),
        ward: item.ward.or(property_derived.ward),
        spirit: item.spirit.or(property_derived.spirit),
        attacks_per_second: item
            .attacks_per_second
            .or(property_derived.attacks_per_second),
        crit_chance: if item.rarity == Rarity::Waystone {
            item.crit_chance
        } else {
            item.crit_chance.or(property_derived.crit_chance)
        },
        physical_damage_min,
        physical_damage_max,
        elemental_damage_min,
        elemental_damage_max,
        waystone_tier: item.waystone_tier.or(property_derived.waystone_tier),
        waystone_area_level: item
            .waystone_area_level
            .or(property_derived.waystone_area_level),
    }
}

fn calculate_derived(item: &mut ParsedItem) {
    let derived = derive_property_stats(
        item.properties
            .iter()
            .map(|prop| (prop.name.as_str(), prop.values.as_slice())),
    );
    item.attacks_per_second = derived.attacks_per_second;
    if item.rarity != Rarity::Waystone {
        item.crit_chance = derived.crit_chance;
    }
    item.armour = derived.armour;
    item.evasion = derived.evasion;
    item.energy_shield = derived.energy_shield;
    item.block_chance = derived.block_chance;
    item.ward = derived.ward;
    item.spirit = derived.spirit;
    item.physical_damage_min = derived.physical_damage_min;
    item.physical_damage_max = derived.physical_damage_max;
    item.elemental_damage_min = derived.elemental_damage_min;
    item.elemental_damage_max = derived.elemental_damage_max;
    item.physical_dps = derived.physical_dps;
    item.elemental_dps = derived.elemental_dps;
    item.dps = derived.dps;
    item.waystone_tier = derived.waystone_tier.or(item.waystone_tier);
    item.waystone_area_level = derived.waystone_area_level.or(item.waystone_area_level);
}

fn parse_damage_range(text: &str) -> Option<(f64, f64)> {
    let parts: Vec<&str> = if text.contains(" to ") {
        text.split(" to ").collect()
    } else {
        text.split(|c| matches!(c, '-' | '\u{2013}' | '\u{2014}' | '\u{2212}'))
            .collect()
    };
    if parts.len() != 2 {
        return None;
    }
    let min = parts[0].trim().parse::<f64>().ok()?;
    let max = parts[1].trim().parse::<f64>().ok()?;
    Some((min, max))
}

fn parse_single_value(text: &str) -> f64 {
    let cleaned = text.replace('%', "");
    cleaned.trim().parse::<f64>().unwrap_or(0.0)
}
