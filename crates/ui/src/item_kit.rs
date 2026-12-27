//! Shared item kit (port of `UI/ItemComponents.swift`): item card, highlighted mod
//! text, mod rows/lists, base-stat cards/editor, error/empty states, accessibility guide.

use std::collections::HashSet;

use dioxus::prelude::*;
use poe2holder_core::{Mod, ModType, ParsedItem, Rarity};

use crate::backend::{BaseStatFilters, RangeFilter};
use crate::controls::{ButtonKind, PoButton, PoCheckbox, PoField};
use crate::primitives::{OrnamentRule, PoDiamond, PoTierBadge, SectionRule};
use crate::theme::{ARMOUR, ENERGY_SHIELD, THEME};

// MARK: - Shared helpers

/// Rarity ink (`rarityColor` in ItemComponents.swift).
pub fn rarity_color(rarity: Rarity) -> &'static str {
    match rarity {
        Rarity::Normal => THEME.normal,
        Rarity::Magic => THEME.magic,
        Rarity::Rare => THEME.rare,
        Rarity::Unique => THEME.unique,
        Rarity::Currency => THEME.currency,
        Rarity::Gem => THEME.gem,
        Rarity::Waystone => THEME.magic,
        Rarity::Unknown => THEME.text_primary,
    }
}

/// Adaptive price formatting: integer ≥100, one decimal ≥1, two decimals below (`formatPrice`).
pub fn format_price(value: f64) -> String {
    if value >= 100.0 {
        format!("{value:.0}")
    } else if value >= 1.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    }
}

/// True when the item needs at least one toggled mod for a mod-based search.
pub fn requires_mod_selection(item: &ParsedItem) -> bool {
    matches!(item.rarity, Rarity::Rare | Rarity::Magic | Rarity::Waystone)
}

/// Indices into [`BaseStatFilter::LABELS`] for the base stats that exist on this item.
pub fn relevant_base_stat_indices(item: Option<&ParsedItem>) -> Vec<usize> {
    let Some(item) = item else {
        return Vec::new();
    };
    let mut indices: Vec<usize> = Vec::new();
    // Weapons: DPS, pDPS, eDPS
    if item.dps.is_some()
        || item.physical_dps.is_some()
        || item.elemental_dps.is_some()
        || item.attacks_per_second.is_some()
    {
        indices.extend([0, 1, 2]);
    }
    if item.armour.is_some() {
        indices.push(3);
    }
    if item.evasion.is_some() {
        indices.push(4);
    }
    if item.energy_shield.is_some() {
        indices.push(5);
    }
    indices
}

/// A typed number or "" (non-finite / invalid input is ignored).
fn parse_number(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let value = trimmed.parse::<f64>().ok()?;
    value.is_finite().then_some(value)
}

// MARK: - Base stat filters

/// One editable base-stat threshold row (min/max as typed by the user).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseStatFilter {
    pub min: String,
    pub max: String,
    pub enabled: bool,
}

impl Default for BaseStatFilter {
    fn default() -> Self {
        Self {
            min: String::new(),
            max: String::new(),
            enabled: true,
        }
    }
}

impl BaseStatFilter {
    /// Fixed row order, matching the trade API keys in [`BaseStatFilters`].
    pub const LABELS: [&'static str; 6] = ["DPS", "pDPS", "eDPS", "Armour", "Evasion", "Energy Shield"];

    pub fn range(&self) -> Option<RangeFilter> {
        if !self.enabled {
            return None;
        }
        let lo = if self.min.is_empty() {
            None
        } else {
            parse_number(&self.min)
        };
        let hi = if self.max.is_empty() {
            None
        } else {
            parse_number(&self.max)
        };
        if lo.is_none() && hi.is_none() {
            return None;
        }
        Some(RangeFilter { min: lo, max: hi })
    }

    /// Pre-fill the 6 rows from the parsed item's derived stats (-10% / +10%), leaving
    /// missing stats blank. Min is `floor(v * 0.9)`, max is `ceil(v * 1.1)`.
    pub fn hydrated(from: Option<&ParsedItem>) -> Vec<BaseStatFilter> {
        let stat = |value: Option<i32>| value.map(|v| v as f64);
        let values: [Option<f64>; 6] = [
            from.and_then(|i| i.dps),
            from.and_then(|i| i.physical_dps),
            from.and_then(|i| i.elemental_dps),
            stat(from.and_then(|i| i.armour)),
            stat(from.and_then(|i| i.evasion)),
            stat(from.and_then(|i| i.energy_shield)),
        ];
        Self::LABELS
            .iter()
            .enumerate()
            .map(|(index, _)| match values[index] {
                None => BaseStatFilter::default(),
                Some(value) => BaseStatFilter {
                    min: ((value * 0.9).floor() as i64).to_string(),
                    max: ((value * 1.1).ceil() as i64).to_string(),
                    enabled: true,
                },
            })
            .collect()
    }
}

/// UI helpers on the wire [`BaseStatFilters`] DTO (inherent impls live in `poe2holder-api`).
pub trait BaseStatFiltersExt {
    /// Maps the 6 editable rows (DPS, pDPS, eDPS, Armour, Evasion, Energy Shield) to API filters.
    fn from_rows(rows: &[BaseStatFilter]) -> Self;
    fn is_empty(&self) -> bool;
}

impl BaseStatFiltersExt for BaseStatFilters {
    fn from_rows(rows: &[BaseStatFilter]) -> Self {
        let range = |index: usize| rows.get(index).and_then(|row| row.range());
        Self {
            dps: range(0),
            pdps: range(1),
            edps: range(2),
            ar: range(3),
            ev: range(4),
            es: range(5),
        }
    }

    fn is_empty(&self) -> bool {
        self.dps.is_none()
            && self.pdps.is_none()
            && self.edps.is_none()
            && self.ar.is_none()
            && self.ev.is_none()
            && self.es.is_none()
    }
}

// MARK: - Highlighted mod text

/// One slice of a mod line: plain text or a highlighted numeric value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModSegment {
    Text(String),
    Number(String),
}

impl ModSegment {
    pub fn text(&self) -> &str {
        match self {
            Self::Text(s) | Self::Number(s) => s,
        }
    }
}

/// Splits mod text on `-?\d+(?:\.\d+)?` (same pattern as `highlightedModText`).
/// Every byte of the input lands in exactly one segment; HTML in the input stays plain text.
pub fn mod_segments(text: &str) -> Vec<ModSegment> {
    let bytes = text.as_bytes();
    let mut segments = Vec::new();
    let mut cursor = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let start = i;
        let mut j = i;
        if bytes[j] == b'-' {
            j += 1;
        }
        let digits_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j == digits_start {
            i = start + 1;
            continue;
        }
        if j + 1 < bytes.len() && bytes[j] == b'.' && bytes[j + 1].is_ascii_digit() {
            j += 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
        }
        if start > cursor {
            segments.push(ModSegment::Text(text[cursor..start].to_string()));
        }
        segments.push(ModSegment::Number(text[start..j].to_string()));
        cursor = j;
        i = j;
    }
    if cursor < text.len() {
        segments.push(ModSegment::Text(text[cursor..].to_string()));
    }
    segments
}

/// Mod text with numeric values highlighted in gold. Renders escaped text nodes inside
/// `<span>`s — never HTML strings (`dangerous_inner_html` is never used for item data).
#[component]
pub fn HighlightedModText(#[props(default)] text: String, #[props(default)] class: String) -> Element {
    let nodes: Vec<Element> = mod_segments(&text)
        .into_iter()
        .map(|segment| match segment {
            ModSegment::Number(number) => rsx! { span { class: "mod-number", "{number}" } },
            ModSegment::Text(text) => rsx! { span { "{text}" } },
        })
        .collect();
    rsx! {
        span { class: "mod-text {class}",
            for node in nodes {
                {node}
            }
        }
    }
}

// MARK: - Item card

struct LedgerStat {
    label: &'static str,
    value: String,
    color: &'static str,
}

fn item_stats(item: &ParsedItem) -> Vec<LedgerStat> {
    let mut list: Vec<LedgerStat> = Vec::new();
    let mut push = |label: &'static str, value: String, color: &'static str| {
        list.push(LedgerStat {
            label,
            value,
            color,
        });
    };
    if let Some(dps) = item.dps {
        push("DPS", format!("{dps:.0}"), THEME.accent);
    }
    if let Some(physical) = item.physical_dps {
        push("pDPS", format!("{physical:.0}"), THEME.accent);
    }
    if let Some(armour) = item.armour {
        push("Armour", armour.to_string(), ARMOUR);
    }
    if let Some(evasion) = item.evasion {
        push("Evasion", evasion.to_string(), THEME.success);
    }
    if let Some(es) = item.energy_shield {
        push("ES", es.to_string(), ENERGY_SHIELD);
    }
    if let Some(ward) = item.ward {
        push("Ward", ward.to_string(), THEME.magic);
    }
    if let Some(block) = item.block_chance {
        push("Block", format!("{block}%"), THEME.magic);
    }
    if let Some(spirit) = item.spirit {
        push("Spirit", spirit.to_string(), THEME.unique);
    }
    if let Some(tier) = item.waystone_tier {
        push("Tier", tier.to_string(), THEME.accent);
    }
    if let Some(area) = item.waystone_area_level {
        push("Area", area.to_string(), THEME.text_secondary);
    }
    list
}

/// PoE-style item tooltip: rarity-tinted header, meta line, ornament rule and ledger stat
/// columns (`ItemCardView` + `RarityPanelModifier`).
#[component]
pub fn ItemCardView(item: ParsedItem, #[props(default)] compact: bool) -> Element {
    let ink = rarity_color(item.rarity);
    let compact_class = if compact { "rarity-panel--compact" } else { "" };

    let mut meta_parts: Vec<(String, &'static str)> = Vec::new();
    if let Some(ilvl) = item.item_level {
        meta_parts.push((format!("iLvl {ilvl}"), THEME.text_secondary));
    }
    if let Some(quality) = item.quality {
        if quality > 0 {
            meta_parts.push((format!("Q +{quality}%"), THEME.text_secondary));
        }
    }
    if item.corrupted {
        meta_parts.push(("CORRUPTED".to_string(), THEME.danger));
    }

    let rows: Vec<Vec<LedgerStat>> = item_stats(&item)
        .chunks(3)
        .map(|chunk| {
            chunk
                .iter()
                .map(|s| LedgerStat {
                    label: s.label,
                    value: s.value.clone(),
                    color: s.color,
                })
                .collect()
        })
        .collect();

    rsx! {
        div {
            class: "rarity-panel item-card {compact_class}",
            style: "--rarity-ink: {ink};",
            div { class: "item-card__name", "{item.name}" }
            if item.base_type != item.name {
                div { class: "item-card__base-type", "{item.base_type}" }
            }
            if !meta_parts.is_empty() {
                div { class: "item-card__meta",
                    for (index, (text, color)) in meta_parts.iter().enumerate() {
                        if index > 0 {
                            PoDiamond { size: 3.0, color: THEME.text_faint.to_string() }
                        }
                        span { style: "color: {color};", "{text}" }
                    }
                }
            }
            if !rows.is_empty() {
                OrnamentRule {}
                div { class: "item-card__stats",
                    for (row_index, row) in rows.iter().enumerate() {
                        div { key: "row-{row_index}", class: "item-card__stat-row",
                            for (stat_index, stat) in row.iter().enumerate() {
                                if stat_index > 0 {
                                    span { class: "item-card__stat-divider" }
                                }
                                div { class: "item-card__stat",
                                    span {
                                        class: "item-card__stat-value",
                                        style: "color: {stat.color};",
                                        "{stat.value}"
                                    }
                                    span { class: "item-card__stat-label", "{stat.label}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Read-only item detail: item card, base stats and modifiers. Shared by Item Info and the
/// check panel.
#[component]
pub fn ItemDetailsCard(item: ParsedItem, #[props(default)] compact: bool) -> Element {
    rsx! {
        div { class: "item-details",
            ItemCardView { item: item.clone(), compact }
            BaseStatsReadOnlyView { item: item.clone() }
            ModsReadOnlyView { item, selected_indices: None }
        }
    }
}

// MARK: - Mods

/// One toggleable modifier row: checkbox socket, gold numbers, optional tier badge.
/// The whole row is a `role="checkbox"` button.
#[component]
pub fn ModRowView(
    modifier: Mod,
    kind: ModType,
    enabled: bool,
    on_toggle: EventHandler<()>,
    #[props(default)] class: String,
) -> Element {
    let text_class = if enabled {
        "mod-text--on"
    } else {
        "mod-text--off"
    };
    rsx! {
        button {
            r#type: "button",
            class: "mod-row {class}",
            role: "checkbox",
            "aria-checked": if enabled { "true" } else { "false" },
            onclick: move |_| on_toggle.call(()),
            span { class: "mod-row__socket",
                PoCheckbox { checked: enabled }
            }
            span { class: "mod-row__body",
                if kind != ModType::Explicit {
                    span { class: "mod-row__type", "{kind.display_name()}" }
                }
                HighlightedModText {
                    text: modifier.text.clone(),
                    class: text_class.to_string(),
                }
            }
            if let Some(tier) = modifier.tier {
                PoTierBadge { tier: Some(tier) }
            }
        }
    }
}

/// Modifier list with Select All / Deselect All and per-mod checkboxes (`ModsListView`).
#[component]
pub fn ModsListView(
    item: ParsedItem,
    enabled_indices: HashSet<usize>,
    on_toggle: EventHandler<usize>,
    on_set_all: EventHandler<bool>,
) -> Element {
    let typed = item.typed_mods();
    let total = typed.len();
    let selected_count = enabled_indices.len();
    let rows: Vec<Element> = typed
        .into_iter()
        .enumerate()
        .map(|(index, (modifier, kind))| {
            let enabled = enabled_indices.contains(&index);
            rsx! {
                ModRowView {
                    key: "{index}",
                    modifier,
                    kind,
                    enabled,
                    on_toggle: move |_| on_toggle.call(index),
                }
            }
        })
        .collect();
    rsx! {
        div { class: "mods-list",
            div { class: "mods-list__header",
                SectionRule { title: "Modifiers" }
                span { class: "mods-list__count", "{selected_count}/{total}" }
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
                    onclick: move |_| on_set_all.call(true),
                    "Select All"
                }
                span { class: "mods-list__dot", "·" }
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
                    onclick: move |_| on_set_all.call(false),
                    "Deselect All"
                }
            }
            div { class: "po-well mods-list__well",
                for row in rows {
                    {row}
                }
            }
        }
    }
}

/// Read-only modifier list in the same visual language as [`ModsListView`], with diamond
/// bullets. When `selected_indices` is given (indices into `item.typed_mods()`), only those
/// mods are shown.
#[component]
pub fn ModsReadOnlyView(
    item: ParsedItem,
    #[props(default)] selected_indices: Option<Vec<usize>>,
) -> Element {
    let mut mods: Vec<(Mod, ModType)> = item.typed_mods();
    if let Some(selected) = &selected_indices {
        mods = mods
            .into_iter()
            .enumerate()
            .filter(|(index, _)| selected.contains(index))
            .map(|(_, entry)| entry)
            .collect();
    }
    if mods.is_empty() {
        return rsx! {};
    }
    let count = mods.len();
    let rows: Vec<Element> = mods
        .into_iter()
        .enumerate()
        .map(|(index, (modifier, kind))| {
            rsx! {
                div { key: "{index}", class: "mod-row mod-row--readonly",
                    PoDiamond {
                        size: 5.0,
                        filled: false,
                        stroke: 2.0,
                        class: "mod-row__bullet",
                        color: "var(--text-faint)".to_string(),
                    }
                    div { class: "mod-row__body",
                        if kind != ModType::Explicit {
                            span { class: "mod-row__type", "{kind.display_name()}" }
                        }
                        HighlightedModText { text: modifier.text.clone() }
                    }
                    if let Some(tier) = modifier.tier {
                        PoTierBadge { tier: Some(tier) }
                    }
                }
            }
        })
        .collect();
    rsx! {
        div { class: "mods-list",
            div { class: "mods-list__header",
                SectionRule { title: "Modifiers" }
                span { class: "mods-list__count", "{count}" }
            }
            div { class: "po-well mods-list__well",
                for row in rows {
                    {row}
                }
            }
        }
    }
}

// MARK: - Base stat views (radius 8 cards)

/// Editable min/max rows for the item's relevant base stats (`BaseStatsEditorView`).
#[component]
pub fn BaseStatsEditorView(
    filters: Vec<BaseStatFilter>,
    indices: Vec<usize>,
    on_change: EventHandler<(usize, String, String)>,
) -> Element {
    if indices.is_empty() {
        return rsx! {};
    }
    let mut sorted = indices;
    sorted.sort_unstable();
    sorted.dedup();
    let rows: Vec<Element> = sorted
        .into_iter()
        .filter(|index| *index < BaseStatFilter::LABELS.len())
        .map(|index| {
            let label = BaseStatFilter::LABELS[index];
            let row = filters.get(index).cloned().unwrap_or_default();
            let min = row.min.clone();
            let max = row.max.clone();
            let max_for_min = row.max.clone();
            let min_for_max = row.min.clone();
            rsx! {
                div { key: "{index}", class: "base-stats__row",
                    span { class: "base-stats__label", "{label}" }
                    PoField {
                        class: "base-stats__field",
                        aria_label: format!("{label} Min"),
                        placeholder: "Min",
                        numeric: true,
                        value: "{min}",
                        oninput: move |value| on_change.call((index, value, max_for_min.clone())),
                    }
                    PoField {
                        class: "base-stats__field",
                        aria_label: format!("{label} Max"),
                        placeholder: "Max",
                        numeric: true,
                        value: "{max}",
                        oninput: move |value| on_change.call((index, min_for_max.clone(), value)),
                    }
                }
            }
        })
        .collect();
    rsx! {
        div { class: "base-stats",
            span { class: "base-stats__title", "Base stats" }
            for row in rows {
                {row}
            }
        }
    }
}

/// Read-only base stats card (`BaseStatsCard`).
#[component]
pub fn BaseStatsCard(rows: Vec<(String, String)>) -> Element {
    if rows.is_empty() {
        return rsx! {};
    }
    let nodes: Vec<Element> = rows
        .into_iter()
        .enumerate()
        .map(|(index, (label, value))| {
            rsx! {
                div { key: "{index}", class: "base-stats__row",
                    span { class: "base-stats__label base-stats__label--ro", "{label}" }
                    span { class: "base-stats__value", "{value}" }
                }
            }
        })
        .collect();
    rsx! {
        div { class: "base-stats",
            span { class: "base-stats__title", "Base stats" }
            for node in nodes {
                {node}
            }
        }
    }
}

/// Read-only base stat values for the item's relevant stats (`BaseStatsReadOnlyView`).
#[component]
pub fn BaseStatsReadOnlyView(item: ParsedItem) -> Element {
    let rows: Vec<(String, String)> = relevant_base_stat_indices(Some(&item))
        .into_iter()
        .filter_map(|index| {
            let value = match index {
                0 => item.dps.map(|v| format!("{v:.0}")),
                1 => item.physical_dps.map(|v| format!("{v:.0}")),
                2 => item.elemental_dps.map(|v| format!("{v:.0}")),
                3 => item.armour.map(|v| v.to_string()),
                4 => item.evasion.map(|v| v.to_string()),
                5 => item.energy_shield.map(|v| v.to_string()),
                _ => None,
            }?;
            Some((BaseStatFilter::LABELS[index].to_string(), value))
        })
        .collect();
    rsx! {
        BaseStatsCard { rows }
    }
}

// MARK: - Feedback

/// Reliquary failure block: accent label, message and a corrupted-ink left stripe
/// (`PoErrorBanner`).
#[component]
pub fn PoErrorBanner(#[props(default)] message: String, #[props(default)] class: String) -> Element {
    rsx! {
        div {
            class: "po-error-banner {class}",
            role: "status",
            "aria-live": "polite",
            span { class: "po-error-banner__label", "Failed" }
            span { class: "po-error-banner__message", "{message}" }
        }
    }
}

/// Recessed empty socket: 48×48 well with a diamond outline, instruction line and optional
/// hint (`PoEmptyState`).
#[component]
pub fn PoEmptyState(
    message: String,
    #[props(default)] hint: String,
    #[props(default)] class: String,
) -> Element {
    rsx! {
        div { class: "po-empty-state {class}",
            div { class: "po-empty-state__socket po-well",
                PoDiamond { size: 14.0, filled: false, stroke: 1.07 }
            }
            span { class: "po-empty-state__message", "{message}" }
            if !hint.is_empty() {
                span { class: "po-empty-state__hint", "{hint}" }
            }
        }
    }
}

/// Explains why auto-copy needs Accessibility and how to grant it (`AccessibilityGuideView`).
#[component]
pub fn AccessibilityGuideView(
    #[props(default)] compact: bool,
    on_open_settings: EventHandler<()>,
    #[props(default)] on_recheck: Option<EventHandler<()>>,
) -> Element {
    let title = "Accessibility permission needed";
    if compact {
        rsx! {
            div { class: "accessibility-guide",
                div { class: "accessibility-guide__text",
                    span { class: "accessibility-guide__title", "{title}" }
                    span {
                        class: "accessibility-guide__body",
                        "Auto-copy cannot send Control+Option+Command+C without it. Enable Poe2Holder in System Settings → Privacy & Security → Accessibility."
                    }
                }
                PoButton {
                    kind: ButtonKind::Primary,
                    compact: true,
                    onclick: move |_| on_open_settings.call(()),
                    "Open Settings"
                }
                if let Some(on_recheck) = on_recheck {
                    PoButton {
                        kind: ButtonKind::Quiet,
                        compact: true,
                        onclick: move |_| on_recheck.call(()),
                        "Re-check"
                    }
                }
            }
        }
    } else {
        rsx! {
            div { class: "accessibility-guide accessibility-guide--full",
                span { class: "accessibility-guide__title", "{title}" }
                span {
                    class: "accessibility-guide__body",
                    "Auto-copy needs Accessibility permission so Poe2Holder can send Control+Option+Command+C to the game. Without it, the price-check hotkey cannot copy the item under your cursor."
                }
                div { class: "accessibility-guide__steps",
                    span { "1. Click Open Accessibility Settings" }
                    span { "2. Enable Poe2Holder in the Accessibility list" }
                    span { "3. Come back and click Re-check, then press the hotkey again" }
                }
                div { class: "accessibility-guide__actions",
                    PoButton {
                        kind: ButtonKind::Primary,
                        compact: true,
                        onclick: move |_| on_open_settings.call(()),
                        "Open Accessibility Settings"
                    }
                    if let Some(on_recheck) = on_recheck {
                        PoButton {
                            kind: ButtonKind::Quiet,
                            compact: true,
                            onclick: move |_| on_recheck.call(()),
                            "Re-check"
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlighted_mod_text_splits_numbers() {
        assert_eq!(
            mod_segments("Adds 10 to 20 Fire Damage"),
            vec![
                ModSegment::Text("Adds ".to_string()),
                ModSegment::Number("10".to_string()),
                ModSegment::Text(" to ".to_string()),
                ModSegment::Number("20".to_string()),
                ModSegment::Text(" Fire Damage".to_string()),
            ]
        );
        assert_eq!(
            mod_segments("+24% to Cold Resistance"),
            vec![
                ModSegment::Text("+".to_string()),
                ModSegment::Number("24".to_string()),
                ModSegment::Text("% to Cold Resistance".to_string()),
            ]
        );
        assert_eq!(
            mod_segments("Adds -5.5 to 10"),
            vec![
                ModSegment::Text("Adds ".to_string()),
                ModSegment::Number("-5.5".to_string()),
                ModSegment::Text(" to ".to_string()),
                ModSegment::Number("10".to_string()),
            ]
        );
        // Same `-?\d+` behaviour as the Swift regex: the '-' joins the following number.
        assert_eq!(
            mod_segments("10-20"),
            vec![
                ModSegment::Number("10".to_string()),
                ModSegment::Number("-20".to_string()),
            ]
        );
        assert_eq!(
            mod_segments("no numbers"),
            vec![ModSegment::Text("no numbers".to_string())]
        );
        assert_eq!(
            mod_segments("ends with 5."),
            vec![
                ModSegment::Text("ends with ".to_string()),
                ModSegment::Number("5".to_string()),
                ModSegment::Text(".".to_string()),
            ]
        );
        assert!(mod_segments("").is_empty());
    }

    #[test]
    fn highlighted_mod_text_never_turns_markup_into_html() {
        let input = "<script>alert(1)</script> <img src=x onerror=alert(2)> +7% to <b>Life</b>";
        let segments = mod_segments(input);
        let rebuilt: String = segments.iter().map(ModSegment::text).collect();
        assert_eq!(rebuilt, input, "segments must round-trip the input exactly");
        for segment in &segments {
            if let ModSegment::Number(number) = segment {
                assert!(
                    !number.contains('<') && !number.contains('>') && !number.contains('&'),
                    "number segment must only hold numeric text: {number}"
                );
                assert!(number
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '.' || c == '-'));
            }
        }
        // HTML characters only ever appear inside plain Text segments, which Dioxus escapes.
        let html_in_numbers = segments.iter().filter(|s| {
            matches!(s, ModSegment::Number(n) if n.contains('<') || n.contains('>'))
        });
        assert_eq!(html_in_numbers.count(), 0);
        assert!(segments
            .iter()
            .any(|s| matches!(s, ModSegment::Text(t) if t.contains("<script>"))));
        // A string with no digits stays one text segment.
        assert_eq!(
            mod_segments("</span><script>"),
            vec![ModSegment::Text("</span><script>".to_string())]
        );
    }

    #[test]
    fn format_price_boundaries() {
        assert_eq!(format_price(123.456), "123");
        assert_eq!(format_price(100.0), "100");
        // Branch is chosen before rounding, as in Swift: 99.96 stays on the ≥1 branch.
        assert_eq!(format_price(99.96), "100.0");
        assert_eq!(format_price(12.34), "12.3");
        assert_eq!(format_price(1.0), "1.0");
        assert_eq!(format_price(0.996), "1.00");
        assert_eq!(format_price(0.5), "0.50");
        assert_eq!(format_price(0.0), "0.00");
    }

    #[test]
    fn requires_mod_selection_matches_swift() {
        for (rarity, expected) in [
            (Rarity::Rare, true),
            (Rarity::Magic, true),
            (Rarity::Waystone, true),
            (Rarity::Unique, false),
            (Rarity::Normal, false),
            (Rarity::Currency, false),
            (Rarity::Gem, false),
        ] {
            let item = ParsedItem::new(rarity, "X", "Y");
            assert_eq!(requires_mod_selection(&item), expected, "{rarity:?}");
        }
    }

    #[test]
    fn relevant_base_stat_indices_covers_item_stats() {
        assert_eq!(relevant_base_stat_indices(None), Vec::<usize>::new());

        let mut weapon = ParsedItem::new(Rarity::Rare, "Bow", "Bow");
        weapon.dps = Some(300.0);
        assert_eq!(relevant_base_stat_indices(Some(&weapon)), vec![0, 1, 2]);

        let mut aps_only = ParsedItem::new(Rarity::Rare, "Bow", "Bow");
        aps_only.attacks_per_second = Some(1.5);
        assert_eq!(relevant_base_stat_indices(Some(&aps_only)), vec![0, 1, 2]);

        let mut armour = ParsedItem::new(Rarity::Rare, "Plate", "Plate");
        armour.armour = Some(1000);
        armour.energy_shield = Some(100);
        assert_eq!(relevant_base_stat_indices(Some(&armour)), vec![3, 5]);

        let mut all = ParsedItem::new(Rarity::Rare, "Garb", "Garb");
        all.physical_dps = Some(10.0);
        all.armour = Some(1);
        all.evasion = Some(2);
        all.energy_shield = Some(3);
        assert_eq!(relevant_base_stat_indices(Some(&all)), vec![0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn hydrated_rows_round_min_down_and_max_up() {
        let empty = BaseStatFilter::hydrated(None);
        assert_eq!(empty.len(), 6);
        assert!(empty.iter().all(|row| row == &BaseStatFilter::default()));

        let mut item = ParsedItem::new(Rarity::Rare, "Plate", "Plate");
        item.dps = Some(300.0);
        item.physical_dps = Some(123.4);
        item.armour = Some(487);
        let rows = BaseStatFilter::hydrated(Some(&item));
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0].min, "270");
        assert_eq!(rows[0].max, "330");
        // floor(111.06) = 111, ceil(135.74) = 136
        assert_eq!(rows[1].min, "111");
        assert_eq!(rows[1].max, "136");
        // floor(438.3) = 438, ceil(535.7) = 536
        assert_eq!(rows[3].min, "438");
        assert_eq!(rows[3].max, "536");
        assert_eq!(rows[2], BaseStatFilter::default());
        assert_eq!(rows[4], BaseStatFilter::default());
        assert_eq!(rows[5], BaseStatFilter::default());
        assert!(rows[0].enabled);
    }

    #[test]
    fn base_stat_filters_map_from_editor_rows() {
        let mut rows = BaseStatFilter::hydrated(None);
        rows[4].min = "400".to_string();
        let filters = BaseStatFilters::from_rows(&rows);
        assert_eq!(filters.ev.as_ref().and_then(|r| r.min), Some(400.0));
        assert_eq!(filters.ev.as_ref().and_then(|r| r.max), None);
        assert!(filters.dps.is_none());
        assert!(!filters.is_empty());
        assert!(BaseStatFilters::from_rows(&BaseStatFilter::hydrated(None)).is_empty());

        let invalid = [
            BaseStatFilter {
                min: "nan".to_string(),
                max: "inf".to_string(),
                enabled: true,
            },
            BaseStatFilter {
                min: "abc".to_string(),
                ..Default::default()
            },
        ];
        assert!(BaseStatFilters::from_rows(&invalid).is_empty());
        let disabled = [BaseStatFilter {
            min: "100".to_string(),
            enabled: false,
            ..Default::default()
        }];
        assert!(BaseStatFilters::from_rows(&disabled).is_empty());
        let parsed = [BaseStatFilter {
            min: " 100 ".to_string(),
            ..Default::default()
        }];
        assert_eq!(
            BaseStatFilters::from_rows(&parsed).dps,
            Some(RangeFilter {
                min: Some(100.0),
                max: None
            })
        );
    }
}
