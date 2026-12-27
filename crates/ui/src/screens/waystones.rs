//! Waystones tab (port of `UI/WaystonesView.swift`): paste → `WaystoneAnalyzer` → detail view.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use poe2holder_core::{ItemParser, ParsedItem, Severity, WaystoneAnalysis, WaystoneAnalyzer};

use crate::backend::BackendHandle;
use crate::controls::{sleep_ms, ButtonKind, PoButton, PoTextEditor};
use crate::icons::{Icon, Icons};
use crate::item_kit::PoEmptyState;
use crate::primitives::SectionRule;
use crate::theme::THEME;

/// Parse pasted text and analyze it when it is a waystone. A parsed non-waystone yields
/// `(Some(item), None)`; unparseable text yields `(None, None)`.
pub(crate) fn parse_waystone(text: &str) -> (Option<ParsedItem>, Option<WaystoneAnalysis>) {
    let Some(item) = ItemParser::parse(text) else {
        return (None, None);
    };
    if !WaystoneAnalyzer::is_waystone(&item) {
        return (Some(item), None);
    }
    let analysis = WaystoneAnalyzer::analyze_item(&item);
    (Some(item), Some(analysis))
}

fn apply_clipboard_waystone(
    text: Option<String>,
    mut paste_content: Signal<String>,
    mut parsed_item: Signal<Option<ParsedItem>>,
    mut analysis: Signal<Option<WaystoneAnalysis>>,
) {
    match text {
        // Non-text clipboard: drop the previous item instead of showing stale results.
        None => {
            paste_content.set(String::new());
            parsed_item.set(None);
            analysis.set(None);
        }
        Some(text) => {
            paste_content.set(text.clone());
            let (item, ws) = parse_waystone(&text);
            parsed_item.set(item);
            analysis.set(ws);
        }
    }
}

/// Waystones tab: fixed input strip above the results scroll. Auto-pastes quietly on mount.
#[component]
pub fn WaystonesTab(#[props(default)] backend: BackendHandle) -> Element {
    let mut paste_content = use_signal(String::new);
    let parsed_item = use_signal(|| None::<ParsedItem>);
    let analysis = use_signal(|| None::<WaystoneAnalysis>);

    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            let backend = backend.clone();
            spawn(async move {
                let text = backend.0.read_clipboard_text().await;
                apply_clipboard_waystone(text, paste_content, parsed_item, analysis);
            });
        });
    }

    let on_input = move |value: String| {
        paste_content.set(value.clone());
        let (item, ws) = parse_waystone(&value);
        let mut parsed_item = parsed_item;
        let mut analysis = analysis;
        parsed_item.set(item);
        analysis.set(ws);
    };
    let backend_paste = backend.clone();
    let on_paste = move |_| {
        let backend = backend_paste.clone();
        spawn(async move {
            let text = backend.0.read_clipboard_text().await;
            apply_clipboard_waystone(text, paste_content, parsed_item, analysis);
        });
    };
    let on_clear = move |_| {
        let mut paste_content = paste_content;
        let mut parsed_item = parsed_item;
        let mut analysis = analysis;
        paste_content.set(String::new());
        parsed_item.set(None);
        analysis.set(None);
    };

    let content: Element = if let Some(ws) = analysis() {
        rsx! { WaystoneDetailView { ws, backend: backend.clone() } }
    } else if parsed_item().is_some() {
        rsx! {
            PoEmptyState {
                message: "Not recognized as a Waystone".to_string(),
                class: "waystones__empty waystones__empty--not-waystone".to_string(),
            }
        }
    } else {
        rsx! {
            PoEmptyState {
                message: "Paste a Waystone from Path of Exile 2".to_string(),
                hint: "Hover over a Waystone in game, press Ctrl+C, then paste here".to_string(),
                class: "waystones__empty".to_string(),
            }
        }
    };

    rsx! {
        div { class: "waystones",
            div { class: "waystones__input",
                div { class: "waystones__actions",
                    PoButton {
                        kind: ButtonKind::Quiet,
                        compact: true,
                        onclick: on_clear,
                        "Clear"
                    }
                    PoButton {
                        kind: ButtonKind::Secondary,
                        onclick: on_paste,
                        Icon { name: Icons::DocOnClipboard, size: 13 }
                        "Paste"
                    }
                }
                PoTextEditor {
                    value: "{paste_content()}",
                    placeholder: "Paste item text…".to_string(),
                    min_height: 60.0,
                    aria_label: "Waystone item text".to_string(),
                    oninput: on_input,
                }
            }
            div { class: "waystones__scroll",
                {content}
            }
        }
    }
}

fn severity_icon_and_color(severity: Severity) -> (Icons, &'static str) {
    match severity {
        Severity::Lethal => (Icons::XmarkShieldFill, THEME.corrupted),
        Severity::Dangerous => (Icons::ExclamationmarkShieldFill, THEME.danger),
        Severity::Warning => (Icons::ExclamationmarkTriangleFill, THEME.warning),
        Severity::Info => (Icons::InfoCircleFill, THEME.text_muted),
    }
}

fn info_badge(label: &str, value: String, color: &str) -> Element {
    rsx! {
        div { key: "{label}", class: "po-well waystone-badge",
            span { class: "waystone-badge__value", style: "color: {color};", "{value}" }
            span { class: "waystone-badge__label", "{label}" }
        }
    }
}

/// Waystone risk/juice analysis, badges, warnings, flagged modifiers and stash regex
/// (`WaystoneDetailView`, shared with the Waystone Check panel).
#[component]
pub fn WaystoneDetailView(ws: WaystoneAnalysis, #[props(default)] backend: BackendHandle) -> Element {
    let mut copied = use_signal(|| false);
    let mut copy_token = use_signal(|| 0u64);

    let risk_color = format!("#{}", ws.risk_level.color());
    let juice_color = format!("#{}", ws.juice_level.color());

    let mut row1: Vec<Element> = Vec::new();
    if let Some(tier) = ws.tier {
        row1.push(info_badge("Tier", tier.to_string(), THEME.accent));
    }
    if let Some(area) = ws.area_level {
        row1.push(info_badge("Area Level", area.to_string(), THEME.text_primary));
    }
    if ws.corrupted {
        row1.push(info_badge("Status", "Corrupted".to_string(), THEME.corrupted));
    }
    let mut row2: Vec<Element> = Vec::new();
    if let Some(quantity) = ws.quantity {
        row2.push(info_badge("Quantity", format!("{quantity}%"), THEME.success));
    }
    if let Some(rarity) = ws.rarity {
        row2.push(info_badge("Rarity", format!("{rarity}%"), THEME.rare));
    }
    if let Some(pack) = ws.pack_size {
        row2.push(info_badge("Pack Size", format!("{pack}%"), THEME.magic));
    }
    if let Some(drop) = ws.drop_chance {
        row2.push(info_badge("Drop Chance", format!("{drop}%"), THEME.accent));
    }
    let mut row3: Vec<Element> = Vec::new();
    if let Some(effectiveness) = ws.monster_effectiveness {
        row3.push(info_badge("Magic Mons", format!("{effectiveness}%"), THEME.magic));
    }
    if let Some(monster_rarity) = ws.monster_rarity {
        row3.push(info_badge("Rare Mons", format!("{monster_rarity}%"), THEME.rare));
    }
    if let Some(revives) = ws.revives {
        row3.push(info_badge("Revives", revives.to_string(), THEME.corrupted));
    }

    let mod_rows: Vec<Element> = ws
        .mods
        .iter()
        .enumerate()
        .map(|(index, flag)| {
            let (icon, color) = severity_icon_and_color(flag.severity);
            let text_color = if flag.severity == Severity::Info {
                THEME.text_secondary
            } else {
                THEME.text_primary
            };
            let explanation = flag.explanation.clone();
            let text = flag.text.clone();
            rsx! {
                div { key: "{index}", class: "waystone-mod",
                    span { class: "waystone-mod__icon", style: "color: {color};",
                        Icon { name: icon, size: 13 }
                    }
                    div { class: "waystone-mod__body",
                        span {
                            class: "waystone-mod__text",
                            style: "color: {text_color};",
                            "{text}"
                        }
                        span { class: "waystone-mod__explanation", "{explanation}" }
                    }
                }
            }
        })
        .collect();

    let regex = ws.regex_search.clone();
    let regex_for_copy = regex.clone();
    let on_copy = move |_| {
        let text = regex_for_copy.clone();
        let backend = backend.clone();
        let token = copy_token() + 1;
        copy_token.set(token);
        spawn(async move {
            backend.0.copy_to_clipboard(text).await;
            if copy_token() != token {
                return;
            }
            copied.set(true);
            sleep_ms(1500).await;
            if copy_token() == token {
                copied.set(false);
            }
        });
    };

    rsx! {
        div { class: "waystone-detail",
            div { class: "waystone-detail__wells",
                div { class: "po-well waystone-well",
                    span { class: "waystone-well__label", "Risk" }
                    span {
                        class: "waystone-well__value",
                        style: "color: {risk_color};",
                        "{ws.risk_level.raw_value()}"
                    }
                }
                div { class: "po-well waystone-well",
                    span { class: "waystone-well__label", "Juice" }
                    span {
                        class: "waystone-well__value",
                        style: "color: {juice_color};",
                        "{ws.juice_level.raw_value()}"
                    }
                }
            }

            if !row1.is_empty() {
                div { class: "waystone-badges",
                    for badge in row1 {
                        {badge}
                    }
                }
            }
            if !row2.is_empty() {
                div { class: "waystone-badges",
                    for badge in row2 {
                        {badge}
                    }
                }
            }
            if !row3.is_empty() {
                div { class: "waystone-badges",
                    for badge in row3 {
                        {badge}
                    }
                }
            }

            if !ws.warnings.is_empty() {
                SectionRule { title: "Warnings".to_string() }
                for (index, warning) in ws.warnings.iter().enumerate() {
                    div { key: "warning-{index}", class: "waystone-detail__warning", "{warning}" }
                }
            }

            SectionRule { title: format!("Modifiers ({})", ws.mods.len()) }
            if mod_rows.is_empty() {
                span { class: "waystone-detail__no-mods", "No modifiers" }
            } else {
                for row in mod_rows {
                    {row}
                }
            }

            if !regex.is_empty() {
                div { class: "waystone-regex",
                    SectionRule { title: "Stash Search Regex".to_string() }
                    div { class: "po-well waystone-regex__text", "{regex}" }
                    PoButton {
                        kind: ButtonKind::Secondary,
                        class: "waystone-regex__copy".to_string(),
                        onclick: on_copy,
                        Icon {
                            name: if copied() { Icons::Checkmark } else { Icons::DocOnDoc },
                            size: 13,
                        }
                        if copied() {
                            "Copied!"
                        } else {
                            "Copy Regex"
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
    use poe2holder_core::RiskLevel;

    const WAYSTONE_TEXT: &str = r#"Item Class: Waystones
Rarity: Rare
Abandoned Bearings
Waystone (Tier 15)
--------
Monster Level: 79
Revives Available: 0 (augmented)
Item Rarity: +37% (augmented)
Pack Size: +9% (augmented)
Monster Rarity: +23% (augmented)
Monster Effectiveness: +44% (augmented)
Waystone Drop Chance: +125% (augmented)
--------
Item Level: 80
--------
{ Prefix Modifier "Tough" (Tier: 1) }
25(20-25)% more Monster Life
{ Prefix Modifier "Impacting" (Tier: 1) }
Monsters have 98(90-100)% increased Stun Buildup
{ Prefix Modifier "Fleeting" (Tier: 1) }
Monsters have 10(10-15)% increased Attack, Cast and Movement Speed
{ Prefix Modifier "Infernal" (Tier: 1) }
Monsters deal 17(15-19)% of Damage as Extra Fire
{ Suffix Modifier "of Overpowering" (Tier: 1) }
Monster have 111(100-119)% increased Elemental Ailment Application
{ Suffix Modifier "of the Prism" (Tier: 1) }
+32(30-34)% Monster Elemental Resistances
{ Suffix Modifier "of Flames" (Tier: 1) }
Area has patches of Ignited Ground
{ Suffix Modifier "of Fatigue" (Tier: 1) }
Players have 25(30-25)% less Cooldown Recovery Rate
--------
Can be used in a Map Device, allowing you to enter a Map. Waystones can only be used once.
--------
Corrupted"#;

    const RARE_RING_TEXT: &str = r#"Rarity: Rare
Doom Loop
Gold Ring
--------
Item Level: 80"#;

    #[test]
    fn waystone_text_parses_and_analyzes() {
        let (item, analysis) = parse_waystone(WAYSTONE_TEXT);
        let item = item.expect("waystone should parse");
        assert_eq!(item.rarity, poe2holder_core::Rarity::Waystone);
        let ws = analysis.expect("waystone should analyze");
        assert_eq!(ws.tier, Some(15));
        assert_eq!(ws.area_level, Some(79));
        assert_eq!(ws.rarity, Some(37));
        assert_eq!(ws.pack_size, Some(9));
        assert_eq!(ws.monster_rarity, Some(23));
        assert_eq!(ws.monster_effectiveness, Some(44));
        assert_eq!(ws.revives, Some(0));
        assert_eq!(ws.drop_chance, Some(125));
        assert!(ws.corrupted);
        assert_eq!(ws.mods.len(), 8);
        assert_eq!(ws.risk_level, RiskLevel::Dangerous);
        assert!(ws.mods.iter().any(|m| m.text.contains("Ignited Ground")
            && m.severity == Severity::Dangerous));
        assert!(ws.warnings.iter().any(|w| w.contains("Ignited Ground")));
        assert!(!ws.regex_search.is_empty());
        assert!(ws.regex_search.contains("Ignited Ground"));
    }

    #[test]
    fn non_waystone_and_garbage_do_not_analyze() {
        let (item, ws) = parse_waystone(RARE_RING_TEXT);
        assert_eq!(item.expect("ring should parse").name, "Doom Loop");
        assert!(ws.is_none());

        assert!(parse_waystone("not an item at all").0.is_none());
        assert!(parse_waystone("not an item at all").1.is_none());
    }
}
