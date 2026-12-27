//! Reliquary primitives (port of `UI/DesignSystem.swift` shapes, rules and boxes).

use dioxus::prelude::*;

use crate::theme::tier_color;

/// Square rotated 45°, inscribed in its rect — the Reliquary diamond glyph (`PoDiamond`).
/// Filled by default; pass `filled: false` for the outline variant (`stroke` is in viewBox units).
#[component]
pub fn PoDiamond(
    #[props(default = 4.0)] size: f64,
    #[props(default = true)] filled: bool,
    #[props(default = 1.0)] stroke: f64,
    #[props(default)] class: String,
    #[props(default)] color: String,
) -> Element {
    let fill = if filled { "currentColor" } else { "none" };
    let stroke_color = if filled { "none" } else { "currentColor" };
    let style = if color.is_empty() {
        String::new()
    } else {
        format!("color: {color};")
    };
    rsx! {
        svg {
            class: "po-diamond {class}",
            width: "{size}",
            height: "{size}",
            view_box: "0 0 10 10",
            fill: "{fill}",
            stroke: "{stroke_color}",
            stroke_width: "{stroke}",
            style: "{style}",
            "aria-hidden": "true",
            path { d: "M5 0 10 5 5 10 0 5Z" }
        }
    }
}

/// Four L-shaped corner brackets, `leg_length` px legs, 1px accentDim stroke (`CornerBrackets`).
/// Positioned by CSS inside the nearest positioned ancestor (`.po-brackets` insets 4px).
#[component]
pub fn CornerBrackets(#[props(default = 8.0)] leg_length: f64, #[props(default)] class: String) -> Element {
    rsx! {
        span {
            class: "po-brackets {class}",
            style: "--bracket-leg: {leg_length}px;",
            "aria-hidden": "true",
            span { class: "po-brackets__corner po-brackets__corner--tl" }
            span { class: "po-brackets__corner po-brackets__corner--tr" }
            span { class: "po-brackets__corner po-brackets__corner--bl" }
            span { class: "po-brackets__corner po-brackets__corner--br" }
        }
    }
}

/// Fading horizontal divider with a centred accent diamond (`OrnamentRule`).
#[component]
pub fn OrnamentRule(#[props(default)] class: String) -> Element {
    rsx! {
        div { class: "ornament-rule {class}", "aria-hidden": "true",
            span { class: "ornament-rule__line ornament-rule__line--left" }
            PoDiamond { size: 5.0, class: "ornament-rule__diamond" }
            span { class: "ornament-rule__line ornament-rule__line--right" }
        }
    }
}

/// Small-caps accent title followed by a diamond and a fading hairline (`SectionRule`).
#[component]
pub fn SectionRule(
    #[props(default)] title: String,
    #[props(default)] class: String,
    #[props(default)] title_id: Option<String>,
) -> Element {
    rsx! {
        div { class: "section-rule {class}",
            span { id: title_id, class: "section-rule__title", "{title}" }
            span { class: "section-rule__diamond" }
            span { class: "section-rule__line" }
        }
    }
}

/// Beveled framed panel (`poPanel()`). Base recipe has no padding; pass `padded` for the 14px variant.
#[component]
pub fn PoPanel(
    #[props(default)] title: Option<String>,
    #[props(default)] padded: bool,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let pad = if padded { "po-panel--pad" } else { "" };
    rsx! {
        section { class: "po-panel {pad} {class}",
            if let Some(title) = title {
                SectionRule { title }
            }
            div { class: "po-panel__body", {children} }
        }
    }
}

/// Inset input well (`poWell()`).
#[component]
pub fn PoWell(#[props(default)] class: String, children: Element) -> Element {
    rsx! {
        div { class: "po-well {class}", {children} }
    }
}

/// Double-framed plaque (`PoPlaque`); brackets + inner hairline are omitted when `compact`.
#[component]
pub fn PoPlaque(
    #[props(default)] compact: bool,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let compact_class = if compact { "po-plaque--compact" } else { "" };
    rsx! {
        div { class: "po-plaque {compact_class} {class}", {children} }
    }
}

/// Small muted tag (`StatTypeTag`).
#[component]
pub fn Tag(#[props(default)] class: String, children: Element) -> Element {
    rsx! {
        span { class: "tag {class}", {children} }
    }
}

/// Square tier plaque ("T1"…); renders nothing when tier is `None` (`PoTierBadge`).
#[component]
pub fn PoTierBadge(#[props(default)] tier: Option<i32>, #[props(default)] class: String) -> Element {
    let Some(tier) = tier else {
        return rsx! {};
    };
    let color = tier_color(tier);
    rsx! {
        span {
            class: "po-tier-badge {class}",
            style: "--tier-color: {color};",
            "T{tier}"
        }
    }
}

/// Rotating diamond outline spinner (`PoActivity`); CSS stops it under reduced motion.
#[component]
pub fn PoActivity(#[props(default)] class: String) -> Element {
    rsx! {
        span { class: "po-activity {class}", "aria-hidden": "true" }
    }
}
