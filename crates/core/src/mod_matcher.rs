use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{OnceLock, RwLock};

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::item::{Mod, ParsedItem};
use crate::stat_templates::StatTemplates;

/// Maps parsed item mod text to trade API stat IDs.
/// Works by fuzzy-matching mod text against the stat entries from /data/stats.
pub struct ModMatcher {
    inner: RwLock<MatcherInner>,
}

struct MatcherInner {
    stats: Vec<StatEntry>,
    stat_index: HashMap<String, Vec<StatEntry>>, // lowercase word → entries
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
                stats: Vec::new(),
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
            let text = entry.text.to_lowercase();
            for word in text.split_whitespace() {
                if word.chars().count() < 2 {
                    continue;
                }
                let trimmed = word.trim_matches(is_punctuation_char);
                if trimmed.chars().count() < 2 {
                    continue;
                }
                stat_index
                    .entry(trimmed.to_string())
                    .or_default()
                    .push(entry.clone());
            }
        }

        let mut inner = self
            .inner
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner.stats = entries.to_vec();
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

    /// Match a single mod to the best stat entry. Returns the stat ID and confidence 0-1.
    pub fn match_mod(&self, mod_: &Mod, type_: ModType) -> Option<MatchResult> {
        let inner = self
            .inner
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !inner.is_loaded {
            return None;
        }

        let search_text = mod_.text.to_lowercase();

        // 1. Exact match on full text
        if let Some(e) = inner
            .stats
            .iter()
            .find(|s| !is_local_stat(s) && s.text.to_lowercase() == search_text)
        {
            return Some(MatchResult {
                stat_id: e.id.clone(),
                confidence: 1.0,
                text: e.text.clone(),
            });
        }

        // 2. Find the numeric template: replace numbers with #
        let numeric_template = replace_numbers_with_hash(&search_text);
        let mut numeric_fallback: Option<&StatEntry> = None;
        for stat in &inner.stats {
            if is_local_stat(stat) {
                continue;
            }
            if replace_numbers_with_hash(&stat.text.to_lowercase()) == numeric_template {
                if stat.r#type.as_deref() == Some(type_.raw_value()) {
                    return Some(MatchResult {
                        stat_id: stat.id.clone(),
                        confidence: 0.95,
                        text: stat.text.clone(),
                    });
                }
                if numeric_fallback.is_none()
                    && (stat.r#type.is_none() || stat.r#type.as_deref() == Some("explicit"))
                {
                    numeric_fallback = Some(stat);
                }
            }
        }
        if let Some(n) = numeric_fallback {
            return Some(MatchResult {
                stat_id: n.id.clone(),
                confidence: 0.95,
                text: n.text.clone(),
            });
        }

        // 3. Word-level scoring
        let mod_words = words(&search_text);

        if mod_words.is_empty() {
            return None;
        }

        let mut best_score: f64 = 0.0;
        let mut best_stat: Option<&StatEntry> = None;
        let mut best_size_diff = usize::MAX;
        let mut best_word_count = usize::MAX;

        // Score candidates from the index
        let mut candidates: HashSet<StatEntry> = HashSet::new();
        for word in &mod_words {
            if let Some(matches) = inner.stat_index.get(word) {
                candidates.extend(matches.iter().cloned());
            }
        }

        // If no word-level matches, try substring
        if candidates.is_empty() {
            for entry in &inner.stats {
                let entry_text = entry.text.to_lowercase();
                if entry_text.contains(&search_text) || search_text.contains(&entry_text) {
                    candidates.insert(entry.clone());
                }
            }
        }

        for entry in &candidates {
            if is_local_stat(entry) {
                continue;
            }
            let stat_text = entry.text.to_lowercase();
            let stat_word_count = words(&stat_text).len();
            let mod_word_count = mod_words.len();
            let size_diff = stat_word_count.abs_diff(mod_word_count);
            let score = score_match(&stat_text, &mod_words, type_, entry.r#type.as_deref());

            // Prefer the shortest matching entry: break ties by word count closest to the mod's.
            let is_better = if score > best_score {
                true
            } else if score == best_score && best_stat.is_some() && score > 0.0 {
                if size_diff != best_size_diff {
                    size_diff < best_size_diff
                } else {
                    stat_word_count < best_word_count
                }
            } else {
                false
            };

            if is_better {
                best_score = score;
                best_stat = Some(entry);
                best_size_diff = size_diff;
                best_word_count = stat_word_count;
            }
        }

        let best = best_stat?;
        if best_score <= 0.3 {
            return None;
        }

        Some(MatchResult {
            stat_id: best.id.clone(),
            confidence: best_score,
            text: best.text.clone(),
        })
    }

    /// Match all mods from a parsed item and return matched + unmatched lists.
    /// When `selected_indices` is non-nil, only mods at those indices (into `item.allMods`) are matched.
    pub fn match_all(
        &self,
        item: &ParsedItem,
        selected_indices: Option<&HashSet<usize>>,
    ) -> (Vec<ModMatch>, Vec<Mod>) {
        if !self.is_loaded() {
            return (Vec::new(), item.all_mods());
        }

        let mut matched: Vec<ModMatch> = Vec::new();
        let mut unmatched: Vec<Mod> = Vec::new();

        let all_types: [(&[Mod], ModType); 6] = [
            (&item.implicit_mods, ModType::Implicit),
            (&item.explicit_mods, ModType::Explicit),
            (&item.crafted_mods, ModType::Crafted),
            (&item.fractured_mods, ModType::Fractured),
            (&item.enchant_mods, ModType::Enchant),
            (&item.rune_mods, ModType::Rune),
        ];

        let mut index = 0usize;
        for (mods, mod_type) in all_types {
            for mod_ in mods {
                let current = index;
                index += 1;
                if let Some(selected) = selected_indices {
                    if !selected.contains(&current) {
                        continue;
                    }
                }
                if let Some(result) = self.match_item_mod(item, mod_, mod_type) {
                    matched.push(ModMatch {
                        r#mod: mod_.clone(),
                        result,
                        r#type: mod_type,
                    });
                } else {
                    unmatched.push(mod_.clone());
                }
            }
        }

        (matched, unmatched)
    }

    fn match_item_mod(&self, item: &ParsedItem, mod_: &Mod, type_: ModType) -> Option<MatchResult> {
        let template = replace_numbers_with_hash(&mod_.text.to_lowercase());
        if is_local_property_mod(item, &template) {
            let inner = self
                .inner
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let local_text = format!("{} (local)", template.trim_start_matches('+'));
            let candidates: Vec<_> = inner
                .stats
                .iter()
                .filter(|stat| {
                    replace_numbers_with_hash(&stat.text.to_lowercase()).trim_start_matches('+')
                        == local_text
                })
                .collect();
            if !candidates.is_empty() {
                let stat = candidates
                    .iter()
                    .find(|s| s.r#type.as_deref() == Some(type_.raw_value()))
                    .or_else(|| {
                        candidates
                            .iter()
                            .find(|s| s.r#type.is_none() || s.r#type.as_deref() == Some("explicit"))
                    })?;
                return Some(MatchResult {
                    stat_id: stat.id.clone(),
                    confidence: 0.95,
                    text: stat.text.clone(),
                });
            }
        }
        self.match_mod(mod_, type_)
    }
}

// MARK: - Private

fn is_local_stat(stat: &StatEntry) -> bool {
    stat.text.to_ascii_lowercase().ends_with(" (local)")
}

// These modifiers affect an item's own displayed property when it has that property.
// Trade distinguishes those stats with a "(Local)" suffix, absent from clipboard text.
fn is_local_property_mod(item: &ParsedItem, template: &str) -> bool {
    let stats = crate::item::parsed_item_derived(item);
    match template.trim_start_matches('+') {
        "#% increased armour" | "# to armour" => stats.armour.is_some(),
        "#% increased evasion rating" | "# to evasion rating" => stats.evasion.is_some(),
        "#% increased energy shield" | "# to maximum energy shield" => {
            stats.energy_shield.is_some()
        }
        "#% increased block chance" => stats.block_chance.is_some(),
        "#% increased attack speed" => stats.attacks_per_second.is_some(),
        "# to accuracy rating" => stats.attacks_per_second.is_some(),
        "#% increased critical hit chance" | "#% increased critical strike chance" => {
            stats.attacks_per_second.is_some() && stats.crit_chance.is_some()
        }
        "#% increased physical damage" => stats.physical_damage_min.is_some(),
        _ => false,
    }
}

fn is_punctuation_char(c: char) -> bool {
    // Approximates CharacterSet.punctuationCharacters: Unicode P* categories.
    // ASCII math/currency symbols like '+' are symbols, not punctuation, so keep them.
    if c.is_ascii() {
        c.is_ascii_punctuation()
            && !matches!(c, '+' | '<' | '>' | '=' | '^' | '`' | '|' | '~' | '$')
    } else {
        !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control()
    }
}

fn words(text: &str) -> HashSet<String> {
    text.split_whitespace()
        .map(|w| w.trim_matches(is_punctuation_char).to_string())
        .filter(|w| w.chars().count() >= 2)
        .collect()
}

/// Jaccard-style word overlap: common / union, with a size-difference penalty.
fn score_match(
    stat_text: &str,
    mod_words: &HashSet<String>,
    type_: ModType,
    stat_type: Option<&str>,
) -> f64 {
    let stat_words = words(stat_text);
    let common = mod_words.intersection(&stat_words).count();
    let union = mod_words.union(&stat_words).count();
    let mut score = common as f64 / union.max(1) as f64;

    // Penalize size difference so a long stat that merely contains the mod words loses.
    score -= stat_words.len().abs_diff(mod_words.len()) as f64 * 0.02;

    // A stat conditional on "per ..." (e.g. "per blue socketed gem") must not match a plain mod.
    if stat_words.contains("per") && !mod_words.contains("per") {
        score *= 0.2;
    }

    if stat_type == Some(type_.raw_value()) {
        score += 0.05;
    } else if stat_type.is_none() && type_ == ModType::Explicit {
        // keep score as-is
    } else if stat_type.is_some() {
        score -= 0.05;
    }

    score.clamp(0.0, 1.0)
}

fn number_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\d+(?:\.\d+)?").ok())
        .as_ref()
}

fn replace_numbers_with_hash(text: &str) -> String {
    match number_regex() {
        Some(re) => re.replace_all(text, "#").into_owned(),
        None => text.to_string(),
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
    pub r#mod: Mod,
    pub result: MatchResult,
    pub r#type: ModType,
}

impl ModMatch {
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
        }
    }

    pub fn all_cases() -> [ModType; 6] {
        [
            ModType::Explicit,
            ModType::Implicit,
            ModType::Crafted,
            ModType::Fractured,
            ModType::Enchant,
            ModType::Rune,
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
    /// All mods in display order: implicit, explicit, crafted, fractured, enchant, rune.
    pub fn all_mods(&self) -> Vec<Mod> {
        let mut mods = Vec::new();
        mods.extend(self.implicit_mods.iter().cloned());
        mods.extend(self.explicit_mods.iter().cloned());
        mods.extend(self.crafted_mods.iter().cloned());
        mods.extend(self.fractured_mods.iter().cloned());
        mods.extend(self.enchant_mods.iter().cloned());
        mods.extend(self.rune_mods.iter().cloned());
        mods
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
        mods
    }
}
