//! Inline SVG replacements for the SF Symbols used by the SwiftUI app
//! (spec §4 "Icons: SF Symbols → inline SVG"). Stroke-based, `currentColor`.

use dioxus::prelude::*;

/// SF Symbol → web icon mapping. Class names keep the SF name readable at call sites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icons {
    /// `doc.on.clipboard` — Paste / panel paste.
    DocOnClipboard,
    /// `safari` — Open in Trade / listing Trade.
    Safari,
    /// `dot.radiowaves.left.and.right` — Live Search.
    RadioWaves,
    /// `checkmark` — copy confirmation.
    Checkmark,
    /// `doc.on.doc` — copy whisper.
    DocOnDoc,
    /// `xmark` — close glyph.
    Xmark,
    /// `xmark.circle.fill`.
    XmarkCircleFill,
    /// `chevron.down`.
    ChevronDown,
    /// `chevron.up`.
    ChevronUp,
    /// `chevron.left`.
    ChevronLeft,
    /// `plus`.
    Plus,
    /// `circle`.
    Circle,
    /// `checkmark.circle.fill`.
    CheckmarkCircleFill,
    /// `checkmark.seal.fill`.
    CheckmarkSealFill,
    /// `exclamationmark.triangle.fill`.
    ExclamationmarkTriangleFill,
    /// `xmark.shield.fill`.
    XmarkShieldFill,
    /// `exclamationmark.shield.fill`.
    ExclamationmarkShieldFill,
    /// `info.circle.fill`.
    InfoCircleFill,
    /// `magnifyingglass` — Search.
    Magnifyingglass,
}

impl Icons {
    pub const fn class(self) -> &'static str {
        match self {
            Self::DocOnClipboard => "po-icon--clipboard",
            Self::Safari => "po-icon--safari",
            Self::RadioWaves => "po-icon--radiowaves",
            Self::Checkmark => "po-icon--checkmark",
            Self::DocOnDoc => "po-icon--copy",
            Self::Xmark => "po-icon--xmark",
            Self::XmarkCircleFill => "po-icon--xmark-circle",
            Self::ChevronDown => "po-icon--chevron-down",
            Self::ChevronUp => "po-icon--chevron-up",
            Self::ChevronLeft => "po-icon--chevron-left",
            Self::Plus => "po-icon--plus",
            Self::Circle => "po-icon--circle",
            Self::CheckmarkCircleFill => "po-icon--check-circle",
            Self::CheckmarkSealFill => "po-icon--seal",
            Self::ExclamationmarkTriangleFill => "po-icon--warning",
            Self::XmarkShieldFill => "po-icon--xmark-shield",
            Self::ExclamationmarkShieldFill => "po-icon--warning-shield",
            Self::InfoCircleFill => "po-icon--info",
            Self::Magnifyingglass => "po-icon--search",
        }
    }
}

/// Inline icon. Decorative by default (`aria-hidden`); wrap in an `aria-label` button.
#[component]
pub fn Icon(
    name: Icons,
    #[props(default = 14)] size: u32,
    #[props(default)] class: String,
) -> Element {
    let cls = format!("po-icon {} {class}", name.class());
    let body: Element = match name {
        Icons::DocOnClipboard => rsx! {
            rect { x: "8", y: "4", width: "8", height: "3", rx: "1" }
            path { d: "M8 5.5H6a2 2 0 0 0-2 2V19a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7.5a2 2 0 0 0-2-2h-2" }
            path { d: "M9 12h6M9 16h6" }
        },
        Icons::Safari => rsx! {
            circle { cx: "12", cy: "12", r: "9" }
            path { d: "M15.5 8.5l-2 5-5 2 2-5z" }
        },
        Icons::RadioWaves => rsx! {
            circle { cx: "12", cy: "12", r: "1.4", fill: "currentColor", stroke: "none" }
            path { d: "M8.5 8.5a5 5 0 0 0 0 7M15.5 8.5a5 5 0 0 1 0 7" }
            path { d: "M5.5 5.5a9 9 0 0 0 0 13M18.5 5.5a9 9 0 0 1 0 13" }
        },
        Icons::Checkmark => rsx! {
            path { d: "M20 6 9 17l-5-5" }
        },
        Icons::DocOnDoc => rsx! {
            path { d: "M8 8h11v12H8z" }
            path { d: "M5 16V4h11" }
        },
        Icons::Xmark => rsx! {
            path { d: "M6 6l12 12M18 6 6 18" }
        },
        Icons::XmarkCircleFill => rsx! {
            path { d: "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20z", fill: "currentColor", stroke: "none" }
            path { d: "M9 9l6 6M15 9l-6 6", stroke: "var(--ink)", stroke_width: "2.2" }
        },
        Icons::ChevronDown => rsx! {
            path { d: "m6 9 6 6 6-6" }
        },
        Icons::ChevronUp => rsx! {
            path { d: "m6 15 6-6 6 6" }
        },
        Icons::ChevronLeft => rsx! {
            path { d: "m15 6-6 6 6 6" }
        },
        Icons::Plus => rsx! {
            path { d: "M12 5v14M5 12h14" }
        },
        Icons::Circle => rsx! {
            circle { cx: "12", cy: "12", r: "9" }
        },
        Icons::CheckmarkCircleFill => rsx! {
            path { d: "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20z", fill: "currentColor", stroke: "none" }
            path { d: "m8 12.5 2.8 2.8L16.5 9.5", stroke: "var(--ink)", stroke_width: "2.2" }
        },
        Icons::CheckmarkSealFill => rsx! {
            path {
                d: "M12 2l2.2 1.6 2.7-.3 1.1 2.5 2.5 1.1-.3 2.7L22 12l-1.6 2.2.3 2.7-2.5 1.1-1.1 2.5-2.7-.3L12 22l-2.2-1.6-2.7.3-1.1-2.5-2.5-1.1.3-2.7L2 12l1.6-2.2-.3-2.7 2.5-1.1 1.1-2.5 2.7.3z",
                fill: "currentColor",
                stroke: "none",
            }
            path { d: "m8 12.5 2.8 2.8L16.5 9.5", stroke: "var(--ink)", stroke_width: "2.2" }
        },
        Icons::ExclamationmarkTriangleFill => rsx! {
            path { d: "M12 3 22 20H2z", fill: "currentColor", stroke: "none", stroke_linejoin: "round" }
            path { d: "M12 9.5v5M12 17.2v.4", stroke: "var(--ink)", stroke_width: "2.2" }
        },
        Icons::XmarkShieldFill => rsx! {
            path { d: "M12 2l8 3v6c0 5-3.5 8.5-8 11-4.5-2.5-8-6-8-11V5z", fill: "currentColor", stroke: "none" }
            path { d: "M9 9l6 6M15 9l-6 6", stroke: "var(--ink)", stroke_width: "2" }
        },
        Icons::ExclamationmarkShieldFill => rsx! {
            path { d: "M12 2l8 3v6c0 5-3.5 8.5-8 11-4.5-2.5-8-6-8-11V5z", fill: "currentColor", stroke: "none" }
            path { d: "M12 7.5v5.5M12 16.2v.4", stroke: "var(--ink)", stroke_width: "2" }
        },
        Icons::InfoCircleFill => rsx! {
            path { d: "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20z", fill: "currentColor", stroke: "none" }
            path { d: "M12 11v6M12 7.6v.4", stroke: "var(--ink)", stroke_width: "2.2" }
        },
        Icons::Magnifyingglass => rsx! {
            circle { cx: "11", cy: "11", r: "7" }
            path { d: "m20 20-4-4" }
        },
    };
    rsx! {
        svg {
            class: "{cls}",
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.6",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            {body}
        }
    }
}
