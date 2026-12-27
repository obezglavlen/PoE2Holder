use std::collections::HashSet;
use std::sync::{OnceLock, RwLock};

use regex::Regex;

/// Known trade-stat text templates (from `/api/trade2/data/stats` plus a small built-in set).
/// Used to decide whether adjacent clipboard lines are one wrapped modifier or separate mods.
pub struct StatTemplates {
    templates: RwLock<HashSet<String>>,
}

impl StatTemplates {
    pub fn shared() -> &'static StatTemplates {
        static SHARED: OnceLock<StatTemplates> = OnceLock::new();
        SHARED.get_or_init(|| StatTemplates {
            templates: RwLock::new(HashSet::from([Self::normalize(BUILTIN)])),
        })
    }

    /// Merge stat texts fetched from the trade API.
    pub fn update(&self, texts: &[String]) {
        let normalized: Vec<String> = texts.iter().map(|t| Self::normalize(t)).collect();
        let mut guard = self
            .templates
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.extend(normalized);
    }

    pub fn matches(&self, text: &str) -> bool {
        let key = Self::normalize(text);
        let guard = self
            .templates
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.contains(&key)
    }

    /// Split clipboard mod lines into modifiers. Lines are joined only when the joined text matches
    /// a known stat template and the lines do not each match on their own (a wrapped modifier).
    pub fn segment(&self, lines: &[String]) -> Vec<Vec<String>> {
        let count = lines.len();
        if count <= 1 {
            return lines.iter().map(|l| vec![l.clone()]).collect();
        }

        // Hybrid mods: every line is a complete stat on its own.
        if lines.iter().all(|l| self.matches(l)) {
            return lines.iter().map(|l| vec![l.clone()]).collect();
        }

        // Find the partition with the fewest segments where every segment matches a stat template.
        let mut best = vec![usize::MAX; count + 1];
        let mut previous: Vec<Option<usize>> = vec![None; count + 1];
        best[0] = 0;
        for start in 0..count {
            if best[start] == usize::MAX {
                continue;
            }
            for end in (start + 1)..=count {
                let joined = lines[start..end].join(" ");
                if self.matches(&joined) && best[start] + 1 < best[end] {
                    best[end] = best[start] + 1;
                    previous[end] = Some(start);
                }
            }
        }

        if best[count] != usize::MAX {
            let mut segments: Vec<Vec<String>> = Vec::new();
            let mut end = count;
            while end > 0 {
                let start = previous[end].unwrap_or(0);
                segments.push(lines[start..end].to_vec());
                end = start;
            }
            segments.reverse();
            return segments;
        }

        // Unknown stats (templates not loaded yet): only join when a known template matches.
        let mut result: Vec<Vec<String>> = Vec::new();
        let mut index = 0;
        while index < count {
            if self.matches(&lines[index]) {
                result.push(vec![lines[index].clone()]);
                index += 1;
                continue;
            }
            let mut joined = false;
            if index + 1 < count {
                for end in (index + 2)..=count {
                    if self.matches(&lines[index..end].join(" ")) {
                        result.push(lines[index..end].to_vec());
                        index = end;
                        joined = true;
                        break;
                    }
                }
            }
            if !joined {
                result.push(vec![lines[index].clone()]);
                index += 1;
            }
        }
        result
    }

    // MARK: - Normalization

    /// Lowercase, numbers -> #, drop leading +/- on numbers, collapse whitespace.
    pub fn normalize(text: &str) -> String {
        let mut value = text.to_lowercase();
        if let Some(re) = number_regex() {
            value = re.replace_all(&value, "#").into_owned();
        }
        value = value.replace("+#", "#");
        value = value.replace("-#", "#");
        value = value.replace('—', "-");
        if let Some(re) = whitespace_regex() {
            value = re.replace_all(&value, " ").into_owned();
        }
        value = value.trim().to_string();
        // Swift uses CharacterSet(".") with trimmingCharacters, which trims both ends.
        value = value.trim_matches('.').to_string();
        value
    }
}

const BUILTIN: &str =
    "Ambushing Hits with this Weapon inflict Corrupted Blood on Hit equal to #% of Damage dealt";

fn number_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\d+(?:\.\d+)?").ok())
        .as_ref()
}

fn whitespace_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+").ok()).as_ref()
}
