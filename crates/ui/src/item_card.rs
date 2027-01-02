//! Universal item card: one normalized model built from clipboard or trade items, plus the
//! rarity-tinted card component shared by every screen.

use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use dioxus::prelude::*;
use poe2holder_api::{FetchedItem, ItemProperty, PriceSummary};
use poe2holder_core::{
    derive_property_stats, parsed_item_derived, resistance_totals, DerivedStats, ModType,
    ModifierContribution, ParsedItem, Rarity, ResistanceTotals,
};

use crate::controls::{ButtonKind, PoButton, PoCheckbox};
use crate::icons::{Icon, Icons};
use crate::item_kit::{
    base_stat_cells_from_stats, base_stat_grid, rarity_color, BaseStatFilter, HighlightedModText,
};
use crate::primitives::{OrnamentRule, PoDiamond, PoTierBadge, SectionRule};
use crate::theme::{ARMOUR, ENERGY_SHIELD, THEME};
use crate::trade_query_editor::{
    strip_poe_trade_markup, trade_display_name, trade_mod_groups, SortDirection, TradeSort,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemCardStat {
    pub label: String,
    pub value: String,
    pub color: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemCardMod {
    pub text: String,
    pub tier: Option<i32>,
    pub sort_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemCardModGroup {
    pub label: Option<String>,
    pub mods: Vec<ItemCardMod>,
}

/// Optional inline base-stat editor: editable min/max cells replace filterable stats.
#[derive(Clone, PartialEq)]
pub struct ItemCardStatEditor {
    pub filters: Vec<BaseStatFilter>,
    pub indices: Vec<usize>,
    pub on_change: EventHandler<(usize, String, String)>,
}

pub use poe2holder_core::PriceModifiers;

fn toggle_modifier(selection: &mut PriceModifiers, item: &ParsedItem, index: usize) {
    if !selection.enabled_indices.remove(&index) {
        selection.enabled_indices.insert(index);
        let (attributes, elemental) = item.combined_stats();
        if attributes.is_some_and(|s| s.indices.contains(&index)) {
            selection.filters.total_attributes = None;
        }
        if elemental.is_some_and(|s| s.indices.contains(&index)) {
            selection.filters.total_elemental_resistance = None;
        }
    }
}

fn set_all(selection: &mut PriceModifiers, enabled: bool) {
    selection.filters.total_attributes = None;
    selection.filters.total_elemental_resistance = None;
    selection.enabled_indices = if enabled {
        selection.supported_indices.clone()
    } else {
        HashSet::new()
    };
}

/// Modifier indices follow ParsedItem::typed_mods, including unchecked rows.
#[derive(Clone, PartialEq)]
pub struct ItemCardModToggles {
    item: Rc<ParsedItem>,
    selection: PriceModifiers,
    contributions: BTreeMap<usize, ModifierContribution>,
    currency: String,
    on_change: EventHandler<PriceModifiers>,
}

impl ItemCardModToggles {
    pub fn new(
        item: &ParsedItem,
        selection: PriceModifiers,
        summary: Option<&PriceSummary>,
        on_change: EventHandler<PriceModifiers>,
    ) -> Self {
        let (contributions, currency) = summary
            .map(|s| (s.modifier_contributions.clone(), s.currency_label.clone()))
            .unwrap_or_default();
        Self {
            item: Rc::new(item.clone()),
            selection,
            contributions,
            currency,
            on_change,
        }
    }

    fn modifier_details(&self, index: usize) -> Element {
        let Some(rank) = self.selection.ranks.get(index) else {
            return rsx! {};
        };
        let priority = rank.priority();
        let explanation = format!(
            "Rank {} of {} by selection weight ({}). Automatic searches favor higher weights based on item class, modifier type, tier and roll. Ties follow item order. Unchecked modifiers count too.",
            rank.position, self.selection.ranks.len(), rank.weight
        );
        let (price, comparison) =
            contribution_label(self.contributions.get(&index), &self.currency);
        rsx! {
            span { class: "mod-details",
                span { class: "mod-details__rank", title: explanation,
                    "#{rank.position} · {priority}"
                }
                span { class: "mod-details__price", title: comparison,
                    "{price}"
                }
            }
        }
    }

    fn modifier_row(
        &self,
        modifier: &ItemCardMod,
        index: usize,
        key: usize,
        roll_range: Option<[f64; 2]>,
    ) -> Element {
        let enabled = self.selection.enabled_indices.contains(&index);
        let supported = self.selection.supported_indices.contains(&index);
        let mut toggled = self.selection.clone();
        let mut edited = self.selection.clone();
        let change = self.on_change;
        let item = self.item.clone();
        let tooltip = if supported {
            roll_range.map(|[lo, hi]| format!("Roll range {lo}–{hi}"))
        } else {
            Some("No matching trade stat".to_string())
        };
        let default_min = edited.rolls.get(index).copied().flatten();
        let min = edited
            .filters
            .minimums
            .get(&index)
            .copied()
            .unwrap_or(default_min)
            .map(|value| value.to_string())
            .unwrap_or_default();
        let label = format!("Minimum for {}", modifier.text);
        let text_class = if enabled {
            "mod-text--on"
        } else {
            "mod-text--off"
        };
        rsx! {
            div { class: "mod-filter", key: "mod-{key}",
                button {
                    title: tooltip,
                    disabled: !supported,
                    r#type: "button",
                    class: "mod-row",
                    role: "checkbox",
                    "aria-checked": if enabled { "true" } else { "false" },
                    onclick: move |_| {
                        toggle_modifier(&mut toggled, &item, index);
                        change.call(toggled.clone());
                    },
                    span { class: "mod-row__socket", PoCheckbox { checked: enabled } }
                    span { class: "mod-row__body",
                        HighlightedModText { text: modifier.text.clone(), class: text_class.to_string() }
                        {self.modifier_details(index)}
                    }
                    if let Some(tier) = modifier.tier {
                        PoTierBadge { tier: Some(tier) }
                    }
                }
                if enabled && default_min.is_some() {
                    input {
                        class: "item-card__stat-input", inputmode: "decimal",
                        "aria-label": label, placeholder: "Min", value: "{min}",
                        onchange: move |event| {
                            let raw = event.value();
                            let value = raw.parse::<f64>().ok().filter(|v| v.is_finite());
                            if raw.trim().is_empty() || value.is_some() {
                                edited.filters.minimums.insert(index, value);
                                change.call(edited.clone());
                            }
                        }
                    }
                }
            }
        }
    }

    fn combined_rows(&self) -> Element {
        if !matches!(self.item.rarity, Rarity::Rare | Rarity::Magic) {
            return rsx! {};
        }
        let (mut attributes, mut elemental) = self.item.combined_stats();
        if !self.selection.has_attribute_total {
            attributes = None;
        }
        if !self.selection.has_elemental_total {
            elemental = None;
        }
        let mut rows = Vec::new();
        for (label, total, minimum) in [
            (
                "Total Attributes",
                attributes,
                self.selection.filters.total_attributes,
            ),
            (
                "Total Elemental Resistance",
                elemental,
                self.selection.filters.total_elemental_resistance,
            ),
        ] {
            let Some(total) = total else { continue };
            let enabled = minimum.is_some();
            let mut toggled = self.selection.clone();
            let mut edited = self.selection.clone();
            let change = self.on_change;
            let set_min = move |selection: &mut PriceModifiers, value: Option<f64>| {
                if label == "Total Attributes" {
                    selection.filters.total_attributes = value;
                } else {
                    selection.filters.total_elemental_resistance = value;
                }
            };
            set_min(&mut toggled, (!enabled).then_some(total.total));
            if !enabled {
                toggled
                    .enabled_indices
                    .retain(|i| !total.indices.contains(i));
            }
            let value = minimum.unwrap_or(total.total);
            rows.push(rsx! {
                div { class: "mod-filter", key: "{label}",
                    button {
                        class: "mod-row", r#type: "button", role: "checkbox",
                        "aria-checked": enabled,
                        onclick: move |_| change.call(toggled.clone()),
                        PoCheckbox { checked: enabled }
                        span { class: "mod-row__body", "{label} · {total.total}" }
                    }
                    if enabled {
                        input {
                            class: "item-card__stat-input", inputmode: "decimal",
                            "aria-label": "{label} minimum", value: "{value}",
                            onchange: move |event| {
                                if let Ok(min) = event.value().parse::<f64>() {
                                    if min.is_finite() {
                                        set_min(&mut edited, Some(min));
                                        change.call(edited.clone());
                                    }
                                }
                            }
                        }
                    }
                }
            });
        }
        rsx! { for row in rows { {row} } }
    }
}

fn contribution_label(estimate: Option<&ModifierContribution>, currency: &str) -> (String, String) {
    let Some(estimate) = estimate else {
        return ("Insufficient data".into(), format!(
            "Needs at least {} comparable listings with the modifier and {} without it in the same currency. Other search filters must match.",
            ModifierContribution::MIN_LISTINGS, ModifierContribution::MIN_LISTINGS
        ));
    };
    let percent = trimmed_number(estimate.percent());
    let label = format!("Estimated contribution · {percent}% of price");
    let explanation = format!(
        "Median with modifier is {} {} ({} listings). Median without it is {} {} ({} listings). The estimate divides the difference by the median with the modifier. Contributions can overlap and may not add up to 100%.",
        trimmed_number(estimate.with_median), currency, estimate.with_count,
        trimmed_number(estimate.without_median), currency, estimate.without_count
    );
    (label, explanation)
}

/// Optional result sorting (Trade tab only): clicking a sortable mod, base stat or the price
/// re-runs the search sorted by that key.
#[derive(Clone, PartialEq)]
pub struct ItemCardSort {
    pub active: Option<TradeSort>,
    pub on_sort: EventHandler<String>,
}

pub fn sort_direction_icon(direction: SortDirection) -> Icons {
    match direction {
        SortDirection::Asc => Icons::ChevronUp,
        SortDirection::Desc => Icons::ChevronDown,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemCardData {
    pub rarity: Rarity,
    pub name: String,
    pub base_type: String,
    pub item_level: Option<i64>,
    pub quality: Option<i32>,
    pub corrupted: bool,
    pub unidentified: bool,
    pub stats: Vec<ItemCardStat>,
    pub mods: Vec<ItemCardModGroup>,
}

impl ItemCardData {
    pub fn from_parsed(item: &ParsedItem) -> Self {
        let derived = parsed_item_derived(item);
        let mods = parsed_mod_groups(item);
        let property_rows = property_stat_rows(
            item.properties
                .iter()
                .map(|property| (property.name.as_str(), property.values.as_slice())),
        );
        let resistances = resistance_totals(
            mods.iter()
                .flat_map(|group| group.mods.iter())
                .map(|modifier| modifier.text.as_str()),
        );
        Self {
            rarity: item.rarity,
            name: item.name.clone(),
            base_type: item.base_type.clone(),
            item_level: item.item_level.map(i64::from),
            quality: item.quality,
            corrupted: item.corrupted,
            unidentified: !item.identified,
            stats: build_stats(&derived, resistances, &property_rows),
            mods,
        }
    }

    pub fn from_fetched(item: &FetchedItem) -> Self {
        let properties = cleaned_properties(item.properties.as_deref());
        let derived = derive_property_stats(
            properties
                .iter()
                .map(|(name, values)| (name.as_str(), values.as_slice())),
        );
        let property_rows = property_stat_rows(
            properties
                .iter()
                .map(|(name, values)| (name.as_str(), values.as_slice())),
        );
        let quality = properties.iter().find_map(|(name, values)| {
            let lower = name.trim().to_ascii_lowercase();
            if lower != "quality" && !lower.starts_with("quality (") {
                return None;
            }
            let value = values.first().and_then(|row| row.first())?;
            value
                .trim()
                .trim_start_matches('+')
                .trim_end_matches('%')
                .trim()
                .parse::<f64>()
                .ok()
                .map(|value| value as i32)
        });
        let mods: Vec<ItemCardModGroup> = trade_mod_groups(item)
            .into_iter()
            .map(|group| ItemCardModGroup {
                label: group.label.map(str::to_string),
                mods: group
                    .mods
                    .into_iter()
                    .zip(group.tiers)
                    .zip(group.hashes)
                    .map(|((text, tier), sort_key)| ItemCardMod {
                        text,
                        tier,
                        sort_key,
                    })
                    .collect(),
            })
            .collect();
        let resistances = resistance_totals(
            mods.iter()
                .flat_map(|group| group.mods.iter())
                .map(|modifier| modifier.text.as_str()),
        );
        let name = trade_display_name(item);
        let base_type = [item.type_line.as_deref(), item.base_type.as_deref()]
            .into_iter()
            .flatten()
            .map(|line| strip_poe_trade_markup(line).trim().to_string())
            .find(|line| !line.is_empty())
            .unwrap_or_default();
        Self {
            rarity: fetched_rarity(item.frame_type),
            name,
            base_type,
            item_level: item.item_level,
            quality,
            corrupted: item.corrupted == Some(true),
            unidentified: item.identified == Some(false),
            stats: build_stats(&derived, resistances, &property_rows),
            mods,
        }
    }
}

fn fetched_rarity(frame_type: Option<i64>) -> Rarity {
    match frame_type {
        Some(0) => Rarity::Normal,
        Some(1) => Rarity::Magic,
        Some(2) => Rarity::Rare,
        Some(3) => Rarity::Unique,
        Some(4) => Rarity::Gem,
        Some(5) => Rarity::Currency,
        _ => Rarity::Unknown,
    }
}

/// Property names already shown in the derived stat grid or meta line.
const REPRESENTED_PROPERTIES: &[&str] = &[
    "physical damage",
    "elemental damage",
    "fire damage",
    "cold damage",
    "lightning damage",
    "armour",
    "evasion rating",
    "evasion",
    "energy shield",
    "runic ward",
    "ward",
    "block chance",
    "chance to block",
    "spirit",
    "waystone tier",
    "area level",
    "item level",
    "quality",
    "attacks per second",
    "critical hit chance",
    "critical strike chance",
];

fn property_stat_rows<'a, I>(properties: I) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (&'a str, &'a [Vec<String>])>,
{
    properties
        .into_iter()
        .filter_map(|(name, values)| {
            let label = name.trim();
            if label.is_empty() || REPRESENTED_PROPERTIES.contains(&label.to_lowercase().as_str()) {
                return None;
            }
            let value = values
                .iter()
                .filter_map(|row| row.first())
                .map(|cell| cell.trim())
                .filter(|cell| !cell.is_empty())
                .collect::<Vec<_>>()
                .join(", ");
            (!value.is_empty()).then(|| (label.to_string(), value))
        })
        .collect()
}

fn cleaned_properties(properties: Option<&[ItemProperty]>) -> Vec<(String, Vec<Vec<String>>)> {
    let Some(properties) = properties else {
        return Vec::new();
    };
    properties
        .iter()
        .map(|property| {
            let name = strip_poe_trade_markup(&property.name);
            let values = property
                .values
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|value| strip_poe_trade_markup(value))
                        .collect()
                })
                .collect();
            (name, values)
        })
        .collect()
}

fn parsed_mod_groups(item: &ParsedItem) -> Vec<ItemCardModGroup> {
    let mut groups: Vec<ItemCardModGroup> = Vec::new();
    let mut last_kind: Option<ModType> = None;
    for (modifier, kind) in item.typed_mods() {
        if last_kind != Some(kind) {
            groups.push(ItemCardModGroup {
                label: (kind != ModType::Explicit).then(|| kind.display_name().to_string()),
                mods: Vec::new(),
            });
            last_kind = Some(kind);
        }
        if let Some(group) = groups.last_mut() {
            group.mods.push(ItemCardMod {
                text: modifier.text,
                tier: modifier.tier,
                sort_key: None,
            });
        }
    }
    groups
}

/// Groups `extra_listing_mods` output under the "Extra mods" heading for compact result cards.
pub fn extra_mods_group(extra_mods: &[String]) -> Vec<ItemCardModGroup> {
    if extra_mods.is_empty() {
        return Vec::new();
    }
    vec![ItemCardModGroup {
        label: Some("Extra mods".to_string()),
        mods: extra_mods
            .iter()
            .map(|text| ItemCardMod {
                text: text.clone(),
                tier: None,
                sort_key: None,
            })
            .collect(),
    }]
}

fn format_resistance(value: f64) -> String {
    if (value - value.round()).abs() < 1e-9 {
        format!("{value:.0}%")
    } else {
        let text = format!("{value:.1}");
        format!("{}%", text.trim_end_matches('0').trim_end_matches('.'))
    }
}

/// Compact number without trailing zeros (`6.5` → "6.5", `2.0` → "2").
fn trimmed_number(value: f64) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    if (value - value.round()).abs() < 1e-9 {
        format!("{value:.0}")
    } else {
        format!("{value:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

fn build_stats(
    derived: &DerivedStats,
    resistances: ResistanceTotals,
    property_rows: &[(String, String)],
) -> Vec<ItemCardStat> {
    let mut stats: Vec<ItemCardStat> = Vec::new();
    let mut push = |label: &str, value: String, color: &'static str| {
        stats.push(ItemCardStat {
            label: label.to_string(),
            value,
            color,
        });
    };
    if let (Some(min), Some(max)) = (derived.physical_damage_min, derived.physical_damage_max) {
        if max > 0 {
            push("Phys Dmg", format!("{min}–{max}"), THEME.text_primary);
        }
    }
    if let (Some(min), Some(max)) = (derived.elemental_damage_min, derived.elemental_damage_max) {
        if max > 0 {
            push("Elem Dmg", format!("{min}–{max}"), THEME.accent);
        }
    }
    if let Some(dps) = derived.dps {
        push("DPS", format!("{dps:.0}"), THEME.accent);
    }
    if let Some(physical) = derived.physical_dps {
        push("pDPS", format!("{physical:.0}"), THEME.accent);
    }
    if let Some(elemental) = derived.elemental_dps {
        push("eDPS", format!("{elemental:.0}"), THEME.accent);
    }
    if let Some(crit) = derived.crit_chance {
        push(
            "Crit",
            format!("{}%", trimmed_number(crit)),
            THEME.warning,
        );
    }
    if let Some(aps) = derived.attacks_per_second {
        push("APS", trimmed_number(aps), THEME.text_primary);
    }
    if let Some(armour) = derived.armour {
        push("Armour", armour.to_string(), ARMOUR);
    }
    if let Some(evasion) = derived.evasion {
        push("Evasion", evasion.to_string(), THEME.success);
    }
    if let Some(es) = derived.energy_shield {
        push("ES", es.to_string(), ENERGY_SHIELD);
    }
    if let Some(ward) = derived.ward {
        push("Ward", ward.to_string(), THEME.magic);
    }
    if let Some(block) = derived.block_chance {
        push("Block", format!("{block}%"), THEME.magic);
    }
    if let Some(spirit) = derived.spirit {
        push("Spirit", spirit.to_string(), THEME.unique);
    }
    if let Some(fire) = resistances.fire {
        push("Fire Res", format_resistance(fire), THEME.danger);
    }
    if let Some(cold) = resistances.cold {
        push("Cold Res", format_resistance(cold), ENERGY_SHIELD);
    }
    if let Some(lightning) = resistances.lightning {
        push("Lightning Res", format_resistance(lightning), THEME.warning);
    }
    if let Some(chaos) = resistances.chaos {
        push("Chaos Res", format_resistance(chaos), THEME.magic);
    }
    if let Some(tier) = derived.waystone_tier {
        push("Tier", tier.to_string(), THEME.accent);
    }
    if let Some(area) = derived.waystone_area_level {
        push("Area", area.to_string(), THEME.text_secondary);
    }
    for (label, value) in property_rows {
        push(label, value.clone(), THEME.text_secondary);
    }
    stats
}

/// One item card: rarity-tinted panel with name, meta, stats and grouped modifiers. Empty
/// sections are omitted; compact density is used for listing rows and search entries.
#[component]
pub fn ItemCard(
    data: ItemCardData,
    #[props(default)] compact: bool,
    #[props(default)] stat_editor: Option<ItemCardStatEditor>,
    #[props(default)] mod_toggles: Option<ItemCardModToggles>,
    #[props(default)] sort: Option<ItemCardSort>,
) -> Element {
    let ink = rarity_color(data.rarity);
    let compact_class = if compact { "rarity-panel--compact" } else { "" };

    let mut meta_parts: Vec<(String, &'static str)> = Vec::new();
    if let Some(ilvl) = data.item_level {
        meta_parts.push((format!("iLvl {ilvl}"), THEME.text_secondary));
    }
    if let Some(quality) = data.quality {
        if quality > 0 {
            meta_parts.push((format!("Quality +{quality}%"), THEME.text_secondary));
        }
    }
    if data.unidentified {
        meta_parts.push(("Unidentified".to_string(), THEME.text_secondary));
    }
    if data.corrupted {
        meta_parts.push(("Corrupted".to_string(), THEME.danger));
    }

    let (stat_cells, stat_filters, stat_change) = match stat_editor {
        Some(editor) => (
            base_stat_cells_from_stats(&data.stats, &editor.indices),
            editor.filters,
            editor.on_change,
        ),
        None => (
            base_stat_cells_from_stats(&data.stats, &[]),
            Vec::new(),
            EventHandler::new(|_: (usize, String, String)| {}),
        ),
    };
    let mod_groups: Vec<&ItemCardModGroup> = data
        .mods
        .iter()
        .filter(|group| !group.mods.is_empty())
        .collect();
    let group_offsets: Vec<usize> = mod_groups
        .iter()
        .scan(0usize, |offset, group| {
            let start = *offset;
            *offset += group.mods.len();
            Some(start)
        })
        .collect();
    let rolls = mod_toggles
        .as_ref()
        .map(|t| t.item.all_mods())
        .unwrap_or_default();
    let mods_header: Element = match &mod_toggles {
        Some(toggles) => {
            let change = toggles.on_change;
            let mut all = toggles.selection.clone();
            let mut none = toggles.selection.clone();
            set_all(&mut all, true);
            set_all(&mut none, false);
            let selected = toggles.selection.enabled_indices.len();
            let count = format!("{selected}/{}", toggles.selection.supported_indices.len());
            rsx! {
                div { class: "mods-list__header item-card__mods-header",
                    SectionRule { title: "Modifiers" }
                    span { class: "mods-list__count", "{count}" }
                    PoButton {
                        kind: ButtonKind::Quiet,
                        compact: true,
                        onclick: move |_| change.call(all.clone()),
                        "Select all"
                    }
                    PoButton {
                        kind: ButtonKind::Quiet,
                        compact: true,
                        onclick: move |_| change.call(none.clone()),
                        "Deselect all"
                    }
                }
            }
        }
        None => rsx! {},
    };

    rsx! {
        div {
            class: "rarity-panel item-card {compact_class}",
            style: "--rarity-ink: {ink};",
            div { class: "item-card__heading",
                div { class: "item-card__name", "{data.name}" }
                if !data.base_type.is_empty() && data.base_type != data.name {
                    div { class: "item-card__base-type", "{data.base_type}" }
                }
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
            if !stat_cells.is_empty() || !mod_groups.is_empty() {
                OrnamentRule {}
            }
            if !stat_cells.is_empty() {
                {base_stat_grid(&stat_cells, &stat_filters, stat_change, sort.as_ref())}
            }
            if !mod_groups.is_empty() {
                div { class: "item-card__mods",
                    {mods_header}
                    if let Some(toggles) = &mod_toggles {
                        div { class: "mod-details__note",
                            "Contributions compare median prices with and without each modifier. They can overlap and may not add up to 100%."
                        }
                        {toggles.combined_rows()}
                    }
                    for (group_index, group) in mod_groups.iter().enumerate() {
                        div { key: "group-{group_index}", class: "item-card__mod-group",
                            if let Some(label) = &group.label {
                                div { class: "item-card__mod-group-label", "{label}" }
                            }
                            for (mod_index, modifier) in group.mods.iter().enumerate() {
                                {
                                    let flat_index = group_offsets[group_index] + mod_index;
                                    match &mod_toggles {
                                        Some(toggles) => toggles.modifier_row(modifier, flat_index, mod_index, rolls.get(flat_index).and_then(|m| m.roll_range)),
                                        None => {
                                            let sortable = sort.as_ref().and_then(|sort| {
                                                let key = modifier.sort_key.clone()?;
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
                                                        key: "mod-{mod_index}",
                                                        r#type: "button",
                                                        class: "mod-row mod-row--sortable",
                                                        onclick: move |_| on_sort.call(key.clone()),
                                                        PoDiamond {
                                                            size: 5.0,
                                                            filled: false,
                                                            stroke: 2.0,
                                                            class: "mod-row__bullet",
                                                            color: "var(--text-faint)".to_string(),
                                                        }
                                                        span { class: "mod-row__body",
                                                            HighlightedModText { text: modifier.text.clone() }
                                                        }
                                                        if let Some(direction) = active {
                                                            Icon {
                                                                name: sort_direction_icon(direction),
                                                                size: 16,
                                                                class: "mod-row__sort-icon".to_string(),
                                                            }
                                                        }
                                                        if let Some(tier) = modifier.tier {
                                                            PoTierBadge { tier: Some(tier) }
                                                        }
                                                    }
                                                },
                                                None => rsx! {
                                                    div { key: "mod-{mod_index}", class: "mod-row mod-row--readonly",
                                                        PoDiamond {
                                                            size: 5.0,
                                                            filled: false,
                                                            stroke: 2.0,
                                                            class: "mod-row__bullet",
                                                            color: "var(--text-faint)".to_string(),
                                                        }
                                                        div { class: "mod-row__body",
                                                            HighlightedModText { text: modifier.text.clone() }
                                                        }
                                                        if let Some(tier) = modifier.tier {
                                                            PoTierBadge { tier: Some(tier) }
                                                        }
                                                    }
                                                },
                                            }
                                        }
                                    }
                                }
                            }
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
    use crate::trade_query_editor::extra_listing_mods;
    use poe2holder_api::{ModMatch, ModMatchResult};
    use poe2holder_core::{ItemParser, Mod};

    fn stat<'a>(data: &'a ItemCardData, label: &str) -> Option<&'a str> {
        data.stats
            .iter()
            .find(|stat| stat.label == label)
            .map(|stat| stat.value.as_str())
    }

    fn fetched_property(name: &str, value: &str) -> ItemProperty {
        ItemProperty {
            name: name.to_string(),
            values: vec![vec![value.to_string(), "1".to_string()]],
            display_mode: None,
            r#type: None,
        }
    }

    fn core_property(name: &str, value: &str) -> poe2holder_core::ItemProperty {
        poe2holder_core::ItemProperty {
            name: name.to_string(),
            values: vec![vec![value.to_string()]],
            display_mode: None,
            r#type: None,
        }
    }

    #[test]
    fn unchecked_rows_render_rank_and_price_as_separate_labels() {
        fn app() -> Element {
            let item = ItemParser::parse("Item Class: Helmets\nRarity: Rare\nTest\nCap\n--------\n+70 to maximum Life\n+4 to Light Radius").unwrap();
            let selection = PriceModifiers::from_item(&item);
            assert!(!selection.enabled_indices.contains(&1));
            let mut summary = PriceSummary {
                currency_label: "Divine".into(),
                ..Default::default()
            };
            summary.modifier_contributions.insert(
                1,
                ModifierContribution {
                    with_median: 10.0,
                    without_median: 5.0,
                    with_count: 3,
                    without_count: 3,
                },
            );
            let toggles = ItemCardModToggles::new(
                &item,
                selection,
                Some(&summary),
                EventHandler::new(|_| {}),
            );
            rsx! { ItemCard { data: ItemCardData::from_parsed(&item), mod_toggles: Some(toggles) } }
        }
        let mut dom = VirtualDom::new(app);
        let rendered = dom.rebuild_to_vec().edits;
        let text = rendered
            .iter()
            .filter_map(|edit| match edit {
                dioxus::core::Mutation::CreateTextNode { value, .. } => Some(value.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(text.contains(&"#1 · High priority"));
        assert!(text.contains(&"#2 · No priority"));
        assert!(text.contains(&"Estimated contribution · 50% of price"));
        assert!(text.contains(&"Insufficient data"));
    }

    #[test]
    fn selecting_individual_roll_replaces_combined_resistance() {
        let item = poe2holder_core::ItemParser::parse("Item Class: Rings\nRarity: Rare\nTest\nGold Ring\n--------\n+20% to Fire Resistance\n+30% to Cold Resistance").unwrap();
        let mut selection = PriceModifiers::from_item(&item);
        assert_eq!(selection.filters.total_elemental_resistance, Some(50.0));
        toggle_modifier(&mut selection, &item, 1);
        assert!(selection.filters.total_elemental_resistance.is_none());
        assert_eq!(selection.enabled_indices, HashSet::from([1]));
        set_all(&mut selection, true);
        assert_eq!(selection.enabled_indices, HashSet::from([0, 1]));
        set_all(&mut selection, false);
        assert!(selection.enabled_indices.is_empty());
    }

    #[test]
    fn clipboard_and_trade_equivalent_items_have_same_stats() {
        let text = r#"Rarity: Rare
Test Blade
Vaal Blade
--------
Item Level: 80
Quality: 20
--------
Physical Damage: 10-22
Elemental Damage: 5-11
Critical Hit Chance: 6.5%
Attacks per Second: 1.5
Armour: 100
Evasion Rating: 50
Energy Shield: 30
--------
Explicit Modifiers:
+20% to Fire Resistance
+10% to all Elemental Resistances"#;
        let parsed = ItemParser::parse(text).unwrap();
        let fetched = FetchedItem {
            name: Some("Test Blade".to_string()),
            type_line: Some("Vaal Blade".to_string()),
            item_level: Some(80),
            frame_type: Some(2),
            properties: Some(vec![
                fetched_property("Quality", "+20%"),
                fetched_property("Physical Damage", "10-22"),
                fetched_property("Elemental Damage", "5-11"),
                fetched_property("Critical Hit Chance", "6.5%"),
                fetched_property("Attacks per Second", "1.5"),
                fetched_property("Armour", "100"),
                fetched_property("Evasion Rating", "50"),
                fetched_property("Energy Shield", "30"),
            ]),
            explicit_mods: Some(vec![
                "+20% to Fire Resistance".to_string(),
                "+10% to all Elemental Resistances".to_string(),
            ]),
            ..Default::default()
        };
        let from_parsed = ItemCardData::from_parsed(&parsed);
        let from_fetched = ItemCardData::from_fetched(&fetched);
        assert_eq!(from_parsed.stats, from_fetched.stats);
        assert_eq!(from_parsed.rarity, Rarity::Rare);
        assert_eq!(from_fetched.rarity, Rarity::Rare);
        assert_eq!(from_parsed.name, from_fetched.name);
        assert_eq!(from_parsed.base_type, from_fetched.base_type);
        assert_eq!(from_parsed.item_level, from_fetched.item_level);
        assert_eq!(from_parsed.quality, from_fetched.quality);
        assert_eq!(stat(&from_parsed, "Phys Dmg"), Some("10–22"));
        assert_eq!(stat(&from_parsed, "Elem Dmg"), Some("5–11"));
        assert_eq!(stat(&from_parsed, "DPS"), Some("36"));
        assert_eq!(stat(&from_parsed, "pDPS"), Some("24"));
        assert_eq!(stat(&from_parsed, "eDPS"), Some("12"));
        assert_eq!(stat(&from_parsed, "Crit"), Some("6.5%"));
        assert_eq!(stat(&from_parsed, "APS"), Some("1.5"));
        assert_eq!(stat(&from_parsed, "Armour"), Some("100"));
        assert_eq!(stat(&from_parsed, "Evasion"), Some("50"));
        assert_eq!(stat(&from_parsed, "ES"), Some("30"));
        assert_eq!(stat(&from_parsed, "Fire Res"), Some("30%"));
        assert_eq!(stat(&from_parsed, "Cold Res"), Some("10%"));
        assert_eq!(stat(&from_parsed, "Lightning Res"), Some("10%"));
        assert_eq!(stat(&from_parsed, "Chaos Res"), None);
        // Crit and APS are first-class rows, never duplicated as generic property rows.
        assert_eq!(stat(&from_parsed, "Attacks per Second"), None);
        assert_eq!(stat(&from_parsed, "Critical Hit Chance"), None);
        let labels: Vec<&str> = from_parsed
            .stats
            .iter()
            .map(|stat| stat.label.as_str())
            .collect();
        assert_eq!(
            labels,
            vec![
                "Phys Dmg", "Elem Dmg", "DPS", "pDPS", "eDPS", "Crit", "APS", "Armour", "Evasion",
                "ES", "Fire Res", "Cold Res", "Lightning Res",
            ]
        );
    }

    #[test]
    fn fetched_catalyst_quality_is_displayed() {
        let item = FetchedItem {
            properties: Some(vec![fetched_property("Quality (Fire Modifiers)", "+40%")]),
            ..Default::default()
        };
        assert_eq!(ItemCardData::from_fetched(&item).quality, Some(40));
    }


    #[test]
    fn parsed_card_derives_stats_from_properties_when_fields_are_unset() {
        let mut item = ParsedItem::new(Rarity::Rare, "Test Blade", "Vaal Blade");
        item.properties = vec![
            core_property("Physical Damage", "10-20"),
            core_property("Attacks per Second", "1.6"),
            core_property("Critical Strike Chance", "7.5%"),
            core_property("Chance to Block", "20%"),
            core_property("Runic Ward", "40"),
            core_property("Spirit", "100"),
        ];
        let data = ItemCardData::from_parsed(&item);
        assert_eq!(stat(&data, "Phys Dmg"), Some("10–20"));
        assert_eq!(stat(&data, "DPS"), Some("24"));
        assert_eq!(stat(&data, "pDPS"), Some("24"));
        assert_eq!(stat(&data, "Crit"), Some("7.5%"));
        assert_eq!(stat(&data, "APS"), Some("1.6"));
        assert_eq!(stat(&data, "Ward"), Some("40"));
        assert_eq!(stat(&data, "Block"), Some("20%"));
        assert_eq!(stat(&data, "Spirit"), Some("100"));

        // Parser zero-fills damage ranges when the item has none: those count as absent.
        let text = r#"Rarity: Rare
Test Mail
Plate
--------
Physical Damage: 0-0
Elemental Damage: 0-0"#;
        let parsed = ItemParser::parse(text).unwrap();
        let data = ItemCardData::from_parsed(&parsed);
        assert_eq!(stat(&data, "Phys Dmg"), None);
        assert_eq!(stat(&data, "Elem Dmg"), None);
    }

    #[test]
    fn absent_stats_and_zero_damage_ranges_are_omitted() {
        let text = r#"Rarity: Normal
Simple Blade
--------
Physical Damage: 0-0
Elemental Damage: 0-0"#;
        let parsed = ItemParser::parse(text).unwrap();
        let from_parsed = ItemCardData::from_parsed(&parsed);
        assert!(from_parsed.stats.is_empty());

        let empty = ItemCardData::from_fetched(&FetchedItem::default());
        assert!(empty.stats.is_empty());
        assert!(empty.mods.is_empty());

        let zero_ranges = FetchedItem {
            properties: Some(vec![
                fetched_property("Physical Damage", "0-0"),
                fetched_property("Elemental Damage", "0-0"),
            ]),
            ..Default::default()
        };
        assert!(ItemCardData::from_fetched(&zero_ranges).stats.is_empty());
    }

    #[test]
    fn trade_properties_keep_extra_rows_and_strip_markup() {
        let item = FetchedItem {
            properties: Some(vec![
                fetched_property("[Physical|Physical] Damage", "[10-20|10-20]"),
                fetched_property("Fire Damage", "5-10"),
                fetched_property("Cold Damage", "5-10"),
                fetched_property("Attacks per Second", "2.0"),
                fetched_property("Critical Hit Chance", "5%"),
            ]),
            ..Default::default()
        };
        let data = ItemCardData::from_fetched(&item);
        assert_eq!(stat(&data, "Phys Dmg"), Some("10–20"));
        assert_eq!(stat(&data, "Elem Dmg"), Some("10–20"));
        assert_eq!(stat(&data, "DPS"), Some("60"));
        assert_eq!(stat(&data, "pDPS"), Some("30"));
        assert_eq!(stat(&data, "eDPS"), Some("30"));
        assert_eq!(stat(&data, "APS"), Some("2"));
        assert_eq!(stat(&data, "Crit"), Some("5%"));
        assert_eq!(stat(&data, "Attacks per Second"), None);
        assert_eq!(stat(&data, "Critical Hit Chance"), None);
        assert_eq!(stat(&data, "Fire Damage"), None);
        assert_eq!(stat(&data, "Cold Damage"), None);
    }

    #[test]
    fn fetched_trade_mods_use_api_tiers() {
        let item = FetchedItem {
            implicit_mods: Some(vec!["+5 to all Attributes".to_string()]),
            explicit_mods: Some(vec![
                "+10 to maximum Life".to_string(),
                "".to_string(),
                "+25% to Fire Resistance".to_string(),
            ]),
            mod_tiers: Some(std::collections::BTreeMap::from([
                ("implicitMods".to_string(), vec![Some(3)]),
                (
                    "explicitMods".to_string(),
                    vec![Some(1), None, Some(2)],
                ),
            ])),
            mod_hashes: Some(std::collections::BTreeMap::from([
                (
                    "implicitMods".to_string(),
                    vec![Some("stat.implicit.stat_a".to_string())],
                ),
                (
                    "explicitMods".to_string(),
                    vec![Some("stat.explicit.stat_1".to_string()), None, None],
                ),
            ])),
            ..Default::default()
        };
        let data = ItemCardData::from_fetched(&item);
        assert_eq!(data.mods.len(), 2);
        assert_eq!(data.mods[0].label.as_deref(), Some("Implicit"));
        assert_eq!(
            data.mods[0].mods,
            vec![ItemCardMod {
                text: "+5 to all Attributes".to_string(),
                tier: Some(3),
                sort_key: Some("stat.implicit.stat_a".to_string()),
            }]
        );
        assert_eq!(
            data.mods[1].mods,
            vec![
                ItemCardMod {
                    text: "+10 to maximum Life".to_string(),
                    tier: Some(1),
                    sort_key: Some("stat.explicit.stat_1".to_string()),
                },
                ItemCardMod {
                    text: "+25% to Fire Resistance".to_string(),
                    tier: Some(2),
                    sort_key: None,
                },
            ]
        );
    }

    #[test]
    fn waystone_extra_properties_become_stats() {
        let item = FetchedItem {
            properties: Some(vec![
                fetched_property("Waystone Tier", "15"),
                fetched_property("Area Level", "80"),
                fetched_property("Monster Level", "82"),
                fetched_property("Waystone Drop Chance", "25%"),
            ]),
            ..Default::default()
        };
        let data = ItemCardData::from_fetched(&item);
        assert_eq!(stat(&data, "Tier"), Some("15"));
        assert_eq!(stat(&data, "Area"), Some("80"));
        assert_eq!(stat(&data, "Monster Level"), Some("82"));
        assert_eq!(stat(&data, "Waystone Drop Chance"), Some("25%"));
    }

    #[test]
    fn waystone_card_ignores_property_crit_chance_like_parser() {
        let mut waystone = ParsedItem::new(Rarity::Waystone, "Waystone (Tier 15)", "Waystone");
        waystone.properties = vec![
            core_property("Waystone Tier", "15"),
            core_property("Area Level", "80"),
            core_property("Critical Hit Chance", "5%"),
        ];
        let data = ItemCardData::from_parsed(&waystone);
        assert_eq!(stat(&data, "Tier"), Some("15"));
        assert_eq!(stat(&data, "Area"), Some("80"));
        assert_eq!(stat(&data, "Crit"), None);

        let mut rare = ParsedItem::new(Rarity::Rare, "Test Blade", "Vaal Blade");
        rare.properties = vec![core_property("Critical Strike Chance", "5%")];
        assert_eq!(stat(&ItemCardData::from_parsed(&rare), "Crit"), Some("5%"));
    }

    #[test]
    fn gem_level_property_becomes_a_stat() {
        let item = FetchedItem {
            frame_type: Some(4),
            properties: Some(vec![fetched_property("Level", "20")]),
            ..Default::default()
        };
        let data = ItemCardData::from_fetched(&item);
        assert_eq!(stat(&data, "Level"), Some("20"));
    }

    #[test]
    fn fetched_name_and_base_type_fall_back_to_base_type() {
        let item = FetchedItem {
            base_type: Some("Gold Ring".to_string()),
            ..Default::default()
        };
        let data = ItemCardData::from_fetched(&item);
        assert_eq!(data.name, "Gold Ring");
        assert_eq!(data.base_type, "Gold Ring");
    }

    #[test]
    fn trade_item_derives_dps_from_properties() {
        let item = FetchedItem {
            properties: Some(vec![
                fetched_property("Physical Damage", "10-20"),
                fetched_property("Attacks per Second", "2.0"),
            ]),
            ..Default::default()
        };
        let data = ItemCardData::from_fetched(&item);
        assert_eq!(stat(&data, "Phys Dmg"), Some("10–20"));
        assert_eq!(stat(&data, "DPS"), Some("30"));
        assert_eq!(stat(&data, "pDPS"), Some("30"));
        assert_eq!(stat(&data, "Elem Dmg"), None);
        assert_eq!(stat(&data, "eDPS"), None);
    }

    #[test]
    fn resistance_totals_include_all_elemental_and_all_resistances() {
        let item = FetchedItem {
            explicit_mods: Some(vec![
                "+20% to all Elemental Resistances".to_string(),
                "+10% to all Resistances".to_string(),
                "-15% to Fire Resistance".to_string(),
            ]),
            ..Default::default()
        };
        let data = ItemCardData::from_fetched(&item);
        assert_eq!(stat(&data, "Fire Res"), Some("15%"));
        assert_eq!(stat(&data, "Cold Res"), Some("30%"));
        assert_eq!(stat(&data, "Lightning Res"), Some("30%"));
        assert_eq!(stat(&data, "Chaos Res"), Some("10%"));

        let no_resistance = FetchedItem {
            explicit_mods: Some(vec!["+10 to maximum Life".to_string()]),
            ..Default::default()
        };
        let data = ItemCardData::from_fetched(&no_resistance);
        assert_eq!(stat(&data, "Fire Res"), None);
        assert_eq!(stat(&data, "Chaos Res"), None);
    }

    #[test]
    fn mod_groups_and_tiers_differ_between_clipboard_and_trade_items() {
        let text = r#"Rarity: Rare
Doom Loop
Expert Ring
--------
Item Level: 82
--------
Implicit:
+5 to all Attributes
--------
Explicit Modifiers:
+47 to maximum Life (Tier: 2)
+32% to Fire Resistance (Tier: 5)"#;
        let parsed = ItemParser::parse(text).unwrap();
        let clipboard = ItemCardData::from_parsed(&parsed);
        assert_eq!(clipboard.mods.len(), 2);
        assert_eq!(clipboard.mods[0].label.as_deref(), Some("Implicit"));
        assert_eq!(clipboard.mods[0].mods[0].tier, None);
        assert_eq!(clipboard.mods[1].label, None);
        assert_eq!(clipboard.mods[1].mods[0].tier, Some(2));
        assert_eq!(clipboard.mods[1].mods[1].tier, Some(5));

        let fetched = FetchedItem {
            implicit_mods: Some(vec!["+5 to all Attributes".to_string()]),
            explicit_mods: Some(vec!["+10 to maximum Life".to_string()]),
            crafted_mods: Some(vec!["+20% to Fire Resistance".to_string()]),
            ..Default::default()
        };
        let trade = ItemCardData::from_fetched(&fetched);
        let labels: Vec<Option<&str>> = trade
            .mods
            .iter()
            .map(|group| group.label.as_deref())
            .collect();
        assert_eq!(labels, vec![Some("Implicit"), None, Some("Crafted")]);
        assert!(trade
            .mods
            .iter()
            .flat_map(|group| group.mods.iter())
            .all(|modifier| modifier.tier.is_none()));
    }

    #[test]
    fn unicode_dash_and_to_damage_ranges_keep_weapon_stats() {
        let text = "Rarity: Rare\nTest Blade\nVaal Blade\n--------\nPhysical Damage: 19–35\nElemental Damage: 5–10\nCritical Hit Chance: 6.5%\nAttacks per Second: 1.15";
        let parsed = ItemParser::parse(text).unwrap();
        let from_parsed = ItemCardData::from_parsed(&parsed);
        let fetched = FetchedItem {
            name: Some("Test Blade".to_string()),
            type_line: Some("Vaal Blade".to_string()),
            frame_type: Some(2),
            properties: Some(vec![
                fetched_property("Physical Damage", "19–35"),
                fetched_property("Elemental Damage", "5–10"),
                fetched_property("Critical Hit Chance", "6.5%"),
                fetched_property("Attacks per Second", "1.15"),
            ]),
            ..Default::default()
        };
        let from_fetched = ItemCardData::from_fetched(&fetched);
        for data in [&from_parsed, &from_fetched] {
            assert_eq!(stat(data, "Phys Dmg"), Some("19–35"));
            assert_eq!(stat(data, "Elem Dmg"), Some("5–10"));
            assert_eq!(stat(data, "DPS"), Some("40"));
            assert_eq!(stat(data, "pDPS"), Some("31"));
            assert_eq!(stat(data, "eDPS"), Some("9"));
            assert_eq!(stat(data, "Crit"), Some("6.5%"));
            assert_eq!(stat(data, "APS"), Some("1.15"));
        }
        let to_item = FetchedItem {
            properties: Some(vec![fetched_property("Physical Damage", "19 to 35")]),
            ..Default::default()
        };
        assert_eq!(stat(&ItemCardData::from_fetched(&to_item), "Phys Dmg"), Some("19–35"));
    }

    #[test]
    fn flattened_card_mods_align_with_typed_mods_order() {
        let modifier = |text: &str, tier: Option<i32>| Mod {
            text: text.to_string(),
            tier,
            roll_range: None,
            values: Vec::new(),
        };
        let mut item = ParsedItem::new(Rarity::Rare, "Test", "Base");
        item.implicit_mods = vec![modifier("implicit", None)];
        item.explicit_mods = vec![modifier("explicit 1", Some(1)), modifier("explicit 2", Some(2))];
        item.crafted_mods = vec![modifier("crafted", None)];
        item.fractured_mods = vec![modifier("fractured", None)];
        item.enchant_mods = vec![modifier("enchant", None)];
        item.rune_mods = vec![modifier("rune", None)];
        let data = ItemCardData::from_parsed(&item);
        let flattened: Vec<&str> = data
            .mods
            .iter()
            .flat_map(|group| group.mods.iter().map(|modifier| modifier.text.as_str()))
            .collect();
        let typed: Vec<String> = item
            .typed_mods()
            .into_iter()
            .map(|(modifier, _)| modifier.text)
            .collect();
        assert_eq!(flattened, typed);
        let labels: Vec<Option<&str>> = data.mods.iter().map(|group| group.label.as_deref()).collect();
        assert_eq!(
            labels,
            vec![
                Some("Implicit"),
                None,
                Some("Crafted"),
                Some("Fractured"),
                Some("Enchant"),
                Some("Rune"),
            ]
        );
    }

    #[test]
    fn extra_only_mod_filter_keeps_current_behaviour() {
        let item = FetchedItem {
            explicit_mods: Some(vec![
                "+10 to maximum Life".to_string(),
                "+25% to Fire Resistance".to_string(),
            ]),
            ..Default::default()
        };
        let matched = vec![ModMatch {
            r#mod: Mod {
                text: "+80 to maximum Life".to_string(),
                tier: Some(1),
                roll_range: None,
                values: vec![80.0],
            },
            result: ModMatchResult {
                stat_id: "explicit.stat_1".to_string(),
                confidence: 1.0,
                text: "+# to maximum Life".to_string(),
            },
            r#type: ModType::Explicit,
        }];
        let extra = extra_listing_mods(&item, &matched);
        assert_eq!(extra, vec!["+25% to Fire Resistance".to_string()]);
        let groups = extra_mods_group(&extra);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].label.as_deref(), Some("Extra mods"));
        let texts: Vec<&str> = groups[0]
            .mods
            .iter()
            .map(|modifier| modifier.text.as_str())
            .collect();
        assert_eq!(texts, vec!["+25% to Fire Resistance"]);
        assert!(groups[0]
            .mods
            .iter()
            .all(|modifier| modifier.tier.is_none()));
        assert!(extra_mods_group(&[]).is_empty());
    }
}
