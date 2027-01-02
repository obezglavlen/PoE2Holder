//! Shared item kit (port of `UI/ItemComponents.swift`): item card, highlighted mod
//! text, mod rows/lists, base-stat cards/editor, error/empty states, accessibility guide.

use std::collections::HashSet;

use dioxus::prelude::*;
use poe2holder_core::{item::trade_equipment_upper_bound, parsed_item_derived, Mod, ModType, ParsedItem, Rarity};

use crate::backend::{BaseStatFilters, HotkeySettings, RangeFilter};
use crate::controls::{ButtonKind, PoButton, PoCheckbox};
use crate::item_card::{
    sort_direction_icon, ItemCard, ItemCardData, ItemCardSort, ItemCardStat,
};
use crate::icons::Icon;
use crate::primitives::{PoDiamond, PoTierBadge, SectionRule};
use crate::theme::THEME;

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
    let item = parsed_item_derived(item);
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
    if item.crit_chance.is_some() {
        indices.push(6);
    }
    if item.attacks_per_second.is_some() {
        indices.push(7);
    }
    if item.ward.is_some() {
        indices.push(8);
    }
    if item.block_chance.is_some() {
        indices.push(9);
    }
    if item.spirit.is_some() {
        indices.push(10);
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
    pub const LABELS: [&'static str; 11] = [
        "DPS", "pDPS", "eDPS", "Armour", "Evasion", "ES", "Crit", "APS", "Ward", "Block", "Spirit",
    ];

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

    pub fn for_price_check(item: &ParsedItem) -> Vec<Self> {
        Self::stat_values(Some(item))
            .into_iter()
            .enumerate()
            .map(|(index, value)| {
                let min = value
                    .filter(|v| *v > 0.0 && !matches!(index, 6 | 7 | 8))
                    .map(|v| v.to_string())
                    .unwrap_or_default();
                Self {
                    min,
                    ..Default::default()
                }
            })
            .collect()
    }

    fn stat_values(from: Option<&ParsedItem>) -> [Option<f64>; 11] {
        let derived = from.map(parsed_item_derived);
        let stat = |value: Option<i32>| value.map(|v| v as f64);
        [
            derived.as_ref().and_then(|i| i.dps),
            derived.as_ref().and_then(|i| i.physical_dps),
            derived.as_ref().and_then(|i| i.elemental_dps),
            stat(derived.as_ref().and_then(|i| i.armour)),
            stat(derived.as_ref().and_then(|i| i.evasion)),
            stat(derived.as_ref().and_then(|i| i.energy_shield)),
            derived.as_ref().and_then(|i| i.crit_chance),
            derived.as_ref().and_then(|i| i.attacks_per_second),
            stat(derived.as_ref().and_then(|i| i.ward)),
            stat(derived.as_ref().and_then(|i| i.block_chance)),
            stat(derived.as_ref().and_then(|i| i.spirit)),
        ]
    }

    /// Pre-fill ranges around current stats, allowing for potential 20% quality in trade.
    pub fn hydrated(from: Option<&ParsedItem>) -> Vec<BaseStatFilter> {
        let values = Self::stat_values(from);
        Self::LABELS
            .iter()
            .enumerate()
            .map(|(index, _)| match values[index] {
                None => BaseStatFilter::default(),
                Some(value) => BaseStatFilter {
                    min: ((value * 0.9).floor() as i64).to_string(),
                    max: ((from.map_or(value, |item| trade_equipment_upper_bound(item, index, value)) * 1.1).ceil() as i64).to_string(),
                    enabled: true,
                },
            })
            .collect()
    }
}

/// UI helpers on the wire [`BaseStatFilters`] DTO (inherent impls live in `poe2holder-api`).
pub trait BaseStatFiltersExt {
    /// Maps the 11 editable rows (in `BaseStatFilter::LABELS` order) to API filters.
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
            crit: range(6),
            aps: range(7),
            ward: range(8),
            block: range(9),
            spirit: range(10),
        }
    }

    fn is_empty(&self) -> bool {
        self.dps.is_none()
            && self.pdps.is_none()
            && self.edps.is_none()
            && self.ar.is_none()
            && self.ev.is_none()
            && self.es.is_none()
            && self.crit.is_none()
            && self.aps.is_none()
            && self.ward.is_none()
            && self.block.is_none()
            && self.spirit.is_none()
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

/// Read-only item detail: the full item card (stats and all modifiers). Shared by Item Info
/// and the check panel.
#[component]
pub fn ItemDetailsCard(item: ParsedItem, #[props(default)] compact: bool) -> Element {
    rsx! {
        ItemCard {
            data: ItemCardData::from_parsed(&item),
            compact,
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
                    "Select all"
                }
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
                    onclick: move |_| on_set_all.call(false),
                    "Deselect all"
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

/// Filterable base-stat indices in the item card's display order (Phys/Elem Dmg are read-only).
pub const BASE_STAT_DISPLAY_ORDER: [usize; 11] = [0, 1, 2, 6, 7, 3, 4, 5, 8, 9, 10];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BaseStatCell {
    Editable { index: usize, label: &'static str, color: &'static str },
    ReadOnly { label: String, value: String, color: &'static str },
}

/// Editor cells in card stat order: filterable base stats become editable min/max cells,
/// all other card stats (damage ranges, resistances, waystone Tier/Area, properties) stay
/// read-only. Indices absent from the card stats (e.g. stored bounds) are appended once in
/// `BASE_STAT_DISPLAY_ORDER`.
pub(crate) fn base_stat_cells_from_stats(
    stats: &[ItemCardStat],
    indices: &[usize],
) -> Vec<BaseStatCell> {
    let mut cells: Vec<BaseStatCell> = stats
        .iter()
        .map(|stat| {
            let editable = BaseStatFilter::LABELS
                .iter()
                .position(|label| *label == stat.label)
                .filter(|index| indices.contains(index));
            match editable {
                Some(index) => BaseStatCell::Editable {
                    index,
                    label: BaseStatFilter::LABELS[index],
                    color: stat.color,
                },
                None => BaseStatCell::ReadOnly {
                    label: stat.label.clone(),
                    value: stat.value.clone(),
                    color: stat.color,
                },
            }
        })
        .collect();
    let mut emitted: HashSet<usize> = cells
        .iter()
        .filter_map(|cell| match cell {
            BaseStatCell::Editable { index, .. } => Some(*index),
            BaseStatCell::ReadOnly { .. } => None,
        })
        .collect();
    for &index in &BASE_STAT_DISPLAY_ORDER {
        if indices.contains(&index) && emitted.insert(index) {
            cells.push(BaseStatCell::Editable {
                index,
                label: BaseStatFilter::LABELS[index],
                color: THEME.accent,
            });
        }
    }
    cells
}

fn base_stat_cells(item: Option<&ParsedItem>, indices: &[usize]) -> Vec<BaseStatCell> {
    let Some(item) = item else {
        return Vec::new();
    };
    base_stat_cells_from_stats(&ItemCardData::from_parsed(item).stats, indices)
}

/// Trade sort key for a base stat card label (`None` for non-sortable stats/properties).
pub fn base_stat_sort_key(label: &str) -> Option<&'static str> {
    match label {
        "DPS" => Some("dps"),
        "pDPS" => Some("pdps"),
        "eDPS" => Some("edps"),
        "Crit" => Some("crit"),
        "APS" => Some("aps"),
        "Armour" => Some("ar"),
        "Evasion" => Some("ev"),
        "ES" => Some("es"),
        "Ward" => Some("ward"),
        "Block" => Some("block"),
        "Spirit" => Some("spirit"),
        _ => None,
    }
}

fn base_stat_cell_view(
    cell: &BaseStatCell,
    filters: &[BaseStatFilter],
    on_change: EventHandler<(usize, String, String)>,
    sort: Option<&ItemCardSort>,
) -> Element {
    match cell {
        BaseStatCell::ReadOnly {
            label,
            value,
            color,
        } => {
            let color = *color;
            let sortable = sort.and_then(|sort| {
                let key = base_stat_sort_key(label)?;
                let active = sort
                    .active
                    .as_ref()
                    .filter(|active| active.key == key)
                    .map(|active| active.direction);
                Some((key, active, sort.on_sort))
            });
            match sortable {
                Some((key, active, on_sort)) => rsx! {
                    button {
                        r#type: "button",
                        class: "item-card__stat item-card__stat--sortable",
                        onclick: move |_| on_sort.call(key.to_string()),
                        span { class: "item-card__stat-value", style: "color: {color};",
                            "{value}"
                            if let Some(direction) = active {
                                Icon {
                                    name: sort_direction_icon(direction),
                                    size: 16,
                                    class: "item-card__sort-icon".to_string(),
                                }
                            }
                        }
                        span { class: "item-card__stat-label", "{label}" }
                    }
                },
                None => rsx! {
                    div { class: "item-card__stat",
                        span { class: "item-card__stat-value", style: "color: {color};", "{value}" }
                        span { class: "item-card__stat-label", "{label}" }
                    }
                },
            }
        }
        BaseStatCell::Editable { index, label, color } => {
            let index = *index;
            let color = *color;
            let row = filters.get(index).cloned().unwrap_or_default();
            let min = row.min;
            let max = row.max;
            let max_for_min = max.clone();
            let min_for_max = min.clone();
            rsx! {
                div { class: "item-card__stat",
                    div { class: "item-card__stat-value item-card__stat-editor", style: "color: {color};",
                        input {
                            r#type: "text",
                            class: "item-card__stat-input",
                            inputmode: "decimal",
                            placeholder: "Min",
                            "aria-label": format!("{label} Min"),
                            value: "{min}",
                            oninput: move |event| {
                                on_change.call((index, event.value(), max_for_min.clone()))
                            },
                        }
                        span { class: "item-card__stat-range-sep", "–" }
                        input {
                            r#type: "text",
                            class: "item-card__stat-input",
                            inputmode: "decimal",
                            placeholder: "Max",
                            "aria-label": format!("{label} Max"),
                            value: "{max}",
                            oninput: move |event| {
                                on_change.call((index, min_for_max.clone(), event.value()))
                            },
                        }
                    }
                    span { class: "item-card__stat-label", "{label}" }
                }
            }
        }
    }
}

/// Shared item-card stat grid; editable cells render inline underlined min/max inputs.
pub(crate) fn base_stat_grid(
    cells: &[BaseStatCell],
    filters: &[BaseStatFilter],
    on_change: EventHandler<(usize, String, String)>,
    sort: Option<&ItemCardSort>,
) -> Element {
    let rows: Vec<Vec<&BaseStatCell>> = cells
        .chunks(3)
        .map(|chunk| chunk.iter().collect())
        .collect();
    rsx! {
        div { class: "item-card__stats",
            for (row_index, row) in rows.iter().enumerate() {
                div { key: "row-{row_index}", class: "item-card__stat-row",
                    for (cell_index, cell) in row.iter().enumerate() {
                        if cell_index > 0 {
                            span { class: "item-card__stat-divider" }
                        }
                        {base_stat_cell_view(*cell, filters, on_change, sort)}
                    }
                }
            }
        }
    }
}

/// Editable base stats in the item-card stat grid: min/max cells for the item's filterable
/// stats, plus read-only cells for the remaining card stats in card order.
#[component]
pub fn BaseStatsEditorView(
    filters: Vec<BaseStatFilter>,
    indices: Vec<usize>,
    on_change: EventHandler<(usize, String, String)>,
    #[props(default)] item: Option<ParsedItem>,
) -> Element {
    let cells = base_stat_cells(item.as_ref(), &indices);
    if cells.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "base-stats-editor",
            span { class: "base-stats__title", "Base stats" }
            {base_stat_grid(&cells, &filters, on_change, None)}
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

/// Instruction and optional shortcut or next step for an empty view.
#[component]
pub fn PoEmptyState(
    message: String,
    #[props(default)] hint: String,
    #[props(default)] class: String,
) -> Element {
    rsx! {
        div { class: "po-empty-state {class}",
            span { class: "po-empty-state__message", "{message}" }
            if !hint.is_empty() {
                span { class: "po-empty-state__hint", "{hint}" }
            }
        }
    }
}

/// The two item tabs use different shortcuts for the same clipboard workflow.
#[component]
pub fn ItemPastePrompt(hotkey: HotkeySettings, is_windows: bool) -> Element {
    let shortcut = if is_windows {
        hotkey.display_for_windows()
    } else {
        hotkey.display_string()
    };
    rsx! {
        div { class: "po-empty-state item-paste-prompt",
            span { class: "po-empty-state__message", "Copy an item in game, then select Paste" }
            span { class: "po-empty-state__hint",
                "Or hover over an item and press "
                kbd { "{shortcut}" }
            }
        }
    }
}

/// Compact permission notice shared by the main-window warnings.
#[component]
pub fn PermissionGuideView(
    title: String,
    message: String,
    on_open_settings: EventHandler<()>,
    #[props(default)] on_recheck: Option<EventHandler<()>>,
) -> Element {
    rsx! {
        div { class: "accessibility-guide", role: "status",
            div { class: "accessibility-guide__text",
                span { class: "accessibility-guide__title", "{title}" }
                span { class: "accessibility-guide__body", "{message}" }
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
            PermissionGuideView {
                title: title.to_string(),
                message: "Auto-copy cannot send Control+Option+Command+C without it. Enable Poe2Holder in System Settings → Privacy & Security → Accessibility.".to_string(),
                on_open_settings,
                on_recheck,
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
    use crate::theme::{ARMOUR, ENERGY_SHIELD};

    #[test]
    fn base_stat_sort_keys_cover_only_filterable_stats() {
        for (label, key) in [
            ("DPS", "dps"),
            ("pDPS", "pdps"),
            ("eDPS", "edps"),
            ("Crit", "crit"),
            ("APS", "aps"),
            ("Armour", "ar"),
            ("Evasion", "ev"),
            ("ES", "es"),
            ("Ward", "ward"),
            ("Block", "block"),
            ("Spirit", "spirit"),
        ] {
            assert_eq!(base_stat_sort_key(label), Some(key), "{label}");
        }
        for label in ["Phys Dmg", "Elem Dmg", "Fire Res", "Tier", "Area", "Item Level"] {
            assert_eq!(base_stat_sort_key(label), None, "{label}");
        }
    }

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
        assert_eq!(relevant_base_stat_indices(Some(&aps_only)), vec![0, 1, 2, 7]);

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
    fn relevant_base_stat_indices_include_crit_aps_ward_block_spirit() {
        let mut item = ParsedItem::new(Rarity::Rare, "Plate", "Plate");
        item.crit_chance = Some(5.0);
        item.ward = Some(50);
        item.block_chance = Some(20);
        item.spirit = Some(100);
        assert_eq!(relevant_base_stat_indices(Some(&item)), vec![6, 8, 9, 10]);

        let mut weapon = ParsedItem::new(Rarity::Rare, "Bow", "Bow");
        weapon.attacks_per_second = Some(1.2);
        assert_eq!(relevant_base_stat_indices(Some(&weapon)), vec![0, 1, 2, 7]);
    }

    #[test]
    fn hydrated_rows_round_min_down_and_max_up() {
        let empty = BaseStatFilter::hydrated(None);
        assert_eq!(empty.len(), 11);
        assert!(empty.iter().all(|row| row == &BaseStatFilter::default()));

        let mut item = ParsedItem::new(Rarity::Rare, "Plate", "Plate");
        item.dps = Some(300.0);
        item.quality = Some(20);
        item.physical_dps = Some(123.4);
        item.armour = Some(487);
        let rows = BaseStatFilter::hydrated(Some(&item));
        assert_eq!(rows.len(), 11);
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
        for row in &rows[6..] {
            assert_eq!(row, &BaseStatFilter::default());
        }
        assert!(rows[0].enabled);
    }

    #[test]
    fn hydrated_rows_include_quality_projection() {
        let mut item = ParsedItem::new(Rarity::Rare, "Test", "Test");
        item.armour = Some(1000);
        item.dps = Some(300.0);
        item.physical_dps = Some(100.0);
        item.elemental_dps = Some(200.0);
        let rows = BaseStatFilter::hydrated(Some(&item));
        assert_eq!(rows[3].min, "900");
        assert_eq!(rows[3].max, "1320");
        assert_eq!(rows[0].max, "352");
        assert_eq!(rows[2].max, "221");
    }


    #[test]
    fn hydrated_rows_cover_crit_aps_ward_block_and_spirit() {
        let mut item = ParsedItem::new(Rarity::Rare, "Plate", "Plate");
        item.crit_chance = Some(6.5);
        item.attacks_per_second = Some(1.5);
        item.ward = Some(40);
        item.block_chance = Some(30);
        item.spirit = Some(80);
        let rows = BaseStatFilter::hydrated(Some(&item));
        assert_eq!(rows[6].min, "5");
        assert_eq!(rows[6].max, "8");
        assert_eq!(rows[7].min, "1");
        assert_eq!(rows[7].max, "2");
        assert_eq!(rows[8].min, "36");
        assert_eq!(rows[8].max, "44");
        assert_eq!(rows[9].min, "27");
        assert_eq!(rows[9].max, "33");
        assert_eq!(rows[10].min, "72");
        assert_eq!(rows[10].max, "88");
    }

    #[test]
    fn base_stat_display_order_drives_appended_editable_cells() {
        let mut all = BASE_STAT_DISPLAY_ORDER.to_vec();
        all.sort_unstable();
        assert_eq!(all, (0..11).collect::<Vec<_>>());

        let item = ParsedItem::new(Rarity::Normal, "Nothing", "Nothing");
        let cells = base_stat_cells(Some(&item), &[10, 8, 0, 6, 0]);
        let editable: Vec<(usize, &str)> = cells
            .iter()
            .filter_map(|cell| match cell {
                BaseStatCell::Editable { index, label, .. } => Some((*index, *label)),
                BaseStatCell::ReadOnly { .. } => None,
            })
            .collect();
        assert_eq!(
            editable,
            vec![(0, "DPS"), (6, "Crit"), (8, "Ward"), (10, "Spirit")]
        );
    }

    #[test]
    fn base_stat_cells_include_stored_bounds_for_stats_absent_from_card() {
        use crate::trade_query_editor::editable_base_stat_indices;

        // Armour with Ar+ES plus a stored DPS bound.
        let mut armour = ParsedItem::new(Rarity::Rare, "Plate", "Plate");
        armour.armour = Some(1000);
        armour.energy_shield = Some(100);
        let mut rows = BaseStatFilter::hydrated(Some(&armour));
        rows[0].min = "100".to_string();
        let indices = editable_base_stat_indices(&armour, &rows);
        assert_eq!(
            base_stat_cells(Some(&armour), &indices),
            vec![
                BaseStatCell::Editable {
                    index: 3,
                    label: "Armour",
                    color: ARMOUR,
                },
                BaseStatCell::Editable {
                    index: 5,
                    label: "ES",
                    color: ENERGY_SHIELD,
                },
                BaseStatCell::Editable {
                    index: 0,
                    label: "DPS",
                    color: THEME.accent,
                },
            ]
        );

        // Elemental-only weapon with a stored pDPS bound.
        let mut weapon = ParsedItem::new(Rarity::Rare, "Test Blade", "Vaal Blade");
        weapon.properties = vec![
            poe2holder_core::ItemProperty {
                name: "Elemental Damage".to_string(),
                values: vec![vec!["5-10".to_string()]],
                display_mode: None,
                r#type: None,
            },
            poe2holder_core::ItemProperty {
                name: "Attacks per Second".to_string(),
                values: vec![vec!["2.0".to_string()]],
                display_mode: None,
                r#type: None,
            },
        ];
        let mut rows = BaseStatFilter::hydrated(Some(&weapon));
        rows[1].min = "20".to_string();
        let indices = editable_base_stat_indices(&weapon, &rows);
        assert_eq!(
            base_stat_cells(Some(&weapon), &indices),
            vec![
                BaseStatCell::ReadOnly {
                    label: "Elem Dmg".to_string(),
                    value: "5–10".to_string(),
                    color: THEME.accent,
                },
                BaseStatCell::Editable {
                    index: 0,
                    label: "DPS",
                    color: THEME.accent,
                },
                BaseStatCell::Editable {
                    index: 2,
                    label: "eDPS",
                    color: THEME.accent,
                },
                BaseStatCell::Editable {
                    index: 7,
                    label: "APS",
                    color: THEME.text_primary,
                },
                BaseStatCell::Editable {
                    index: 1,
                    label: "pDPS",
                    color: THEME.accent,
                },
            ]
        );
    }

    #[test]
    fn property_crit_chance_reaches_card_relevant_and_hydrated() {
        let mut item = ParsedItem::new(Rarity::Rare, "Test Blade", "Vaal Blade");
        item.properties = vec![poe2holder_core::ItemProperty {
            name: "Critical Strike Chance".to_string(),
            values: vec![vec!["6.5%".to_string()]],
            display_mode: None,
            r#type: None,
        }];
        assert!(item.crit_chance.is_none());
        let card = ItemCardData::from_parsed(&item);
        assert!(card
            .stats
            .iter()
            .any(|stat| stat.label == "Crit" && stat.value == "6.5%"));
        assert_eq!(relevant_base_stat_indices(Some(&item)), vec![6]);
        let rows = BaseStatFilter::hydrated(Some(&item));
        assert_eq!(rows[6].min, "5");
        assert_eq!(rows[6].max, "8");
    }

    #[test]
    fn base_stat_cells_follow_card_order_for_weapon() {
        let mut weapon = ParsedItem::new(Rarity::Rare, "Test Blade", "Vaal Blade");
        weapon.physical_damage_min = Some(10);
        weapon.physical_damage_max = Some(20);
        weapon.elemental_damage_min = Some(5);
        weapon.elemental_damage_max = Some(10);
        weapon.attacks_per_second = Some(2.0);
        weapon.crit_chance = Some(6.5);
        weapon.physical_dps = Some(30.0);
        weapon.elemental_dps = Some(15.0);
        weapon.dps = Some(45.0);
        let indices = relevant_base_stat_indices(Some(&weapon));
        let cells = base_stat_cells(Some(&weapon), &indices);
        assert_eq!(
            cells,
            vec![
                BaseStatCell::ReadOnly {
                    label: "Phys Dmg".to_string(),
                    value: "10–20".to_string(),
                    color: THEME.text_primary,
                },
                BaseStatCell::ReadOnly {
                    label: "Elem Dmg".to_string(),
                    value: "5–10".to_string(),
                    color: THEME.accent,
                },
                BaseStatCell::Editable {
                    index: 0,
                    label: "DPS",
                    color: THEME.accent,
                },
                BaseStatCell::Editable {
                    index: 1,
                    label: "pDPS",
                    color: THEME.accent,
                },
                BaseStatCell::Editable {
                    index: 2,
                    label: "eDPS",
                    color: THEME.accent,
                },
                BaseStatCell::Editable {
                    index: 6,
                    label: "Crit",
                    color: THEME.warning,
                },
                BaseStatCell::Editable {
                    index: 7,
                    label: "APS",
                    color: THEME.text_primary,
                },
            ]
        );
    }

    #[test]
    fn base_stat_cells_from_stats_appends_missing_indices_without_duplicates() {
        let mut waystone = ParsedItem::new(Rarity::Waystone, "Waystone (Tier 15)", "Waystone");
        waystone.waystone_tier = Some(15);
        waystone.waystone_area_level = Some(80);
        let stats = ItemCardData::from_parsed(&waystone).stats;
        let cells = base_stat_cells_from_stats(&stats, &[0, 3, 3, 0, 10, 10]);
        assert_eq!(
            cells,
            vec![
                BaseStatCell::ReadOnly {
                    label: "Tier".to_string(),
                    value: "15".to_string(),
                    color: THEME.accent,
                },
                BaseStatCell::ReadOnly {
                    label: "Area".to_string(),
                    value: "80".to_string(),
                    color: THEME.text_secondary,
                },
                BaseStatCell::Editable {
                    index: 0,
                    label: "DPS",
                    color: THEME.accent,
                },
                BaseStatCell::Editable {
                    index: 3,
                    label: "Armour",
                    color: THEME.accent,
                },
                BaseStatCell::Editable {
                    index: 10,
                    label: "Spirit",
                    color: THEME.accent,
                },
            ]
        );
        // No index appears twice across all cells.
        let mut seen: Vec<usize> = cells
            .iter()
            .filter_map(|cell| match cell {
                BaseStatCell::Editable { index, .. } => Some(*index),
                BaseStatCell::ReadOnly { .. } => None,
            })
            .collect();
        let total = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), total);
    }

    #[test]
    fn base_stat_cells_keep_waystone_tier_and_area_read_only() {
        let mut waystone = ParsedItem::new(Rarity::Waystone, "Waystone (Tier 15)", "Waystone");
        waystone.waystone_tier = Some(15);
        waystone.waystone_area_level = Some(80);
        let indices = relevant_base_stat_indices(Some(&waystone));
        assert!(indices.is_empty());
        let cells = base_stat_cells(Some(&waystone), &indices);
        assert_eq!(
            cells,
            vec![
                BaseStatCell::ReadOnly {
                    label: "Tier".to_string(),
                    value: "15".to_string(),
                    color: THEME.accent,
                },
                BaseStatCell::ReadOnly {
                    label: "Area".to_string(),
                    value: "80".to_string(),
                    color: THEME.text_secondary,
                },
            ]
        );
        assert!(!cells.iter().any(|cell| matches!(cell, BaseStatCell::Editable { .. })));

        assert!(base_stat_cells(None, &[0, 1, 2]).is_empty());
        let empty = ParsedItem::new(Rarity::Normal, "Nothing", "Nothing");
        assert!(base_stat_cells(Some(&empty), &relevant_base_stat_indices(Some(&empty))).is_empty());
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

        let mut all_rows = BaseStatFilter::hydrated(None);
        for (index, row) in all_rows.iter_mut().enumerate() {
            row.min = (index + 1).to_string();
        }
        let filters = BaseStatFilters::from_rows(&all_rows);
        assert_eq!(filters.dps.as_ref().and_then(|r| r.min), Some(1.0));
        assert_eq!(filters.pdps.as_ref().and_then(|r| r.min), Some(2.0));
        assert_eq!(filters.edps.as_ref().and_then(|r| r.min), Some(3.0));
        assert_eq!(filters.ar.as_ref().and_then(|r| r.min), Some(4.0));
        assert_eq!(filters.ev.as_ref().and_then(|r| r.min), Some(5.0));
        assert_eq!(filters.es.as_ref().and_then(|r| r.min), Some(6.0));
        assert_eq!(filters.crit.as_ref().and_then(|r| r.min), Some(7.0));
        assert_eq!(filters.aps.as_ref().and_then(|r| r.min), Some(8.0));
        assert_eq!(filters.ward.as_ref().and_then(|r| r.min), Some(9.0));
        assert_eq!(filters.block.as_ref().and_then(|r| r.min), Some(10.0));
        assert_eq!(filters.spirit.as_ref().and_then(|r| r.min), Some(11.0));
        assert!(!filters.is_empty());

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
