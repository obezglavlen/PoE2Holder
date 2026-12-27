//! Port of `Sources/Poe2Holder/UI/Theme.swift` (palette + `PoFont`).
//!
//! Pure data: no Dioxus dependency. Hex strings keep the `#` so they can be
//! dropped straight into CSS or inline styles.

/// Soot + bronze + gold palette, mirroring `Theme.swift` 1:1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    // Core palette
    pub abyss: &'static str,
    pub background: &'static str,
    pub well: &'static str,
    pub surface: &'static str,
    pub surface_high: &'static str,
    pub border_subtle: &'static str,
    pub border: &'static str,
    pub bevel: &'static str,
    /// Swift: `Color(red: 0, green: 0, blue: 0).opacity(0.65)`.
    pub scrim: &'static str,

    // Gold ramp
    pub gold_deep: &'static str,
    pub accent_dim: &'static str,
    pub accent: &'static str,
    pub accent_bright: &'static str,
    pub gold_fill_top: &'static str,
    pub gold_fill_bottom: &'static str,
    pub ink: &'static str,

    // Text
    pub text_primary: &'static str,
    pub text_secondary: &'static str,
    pub text_muted: &'static str,
    pub text_faint: &'static str,

    // Rarity / currency inks
    pub normal: &'static str,
    pub magic: &'static str,
    pub rare: &'static str,
    pub unique: &'static str,
    pub gem: &'static str,
    pub currency: &'static str,
    pub divine: &'static str,
    pub exalt: &'static str,

    // Semantic
    pub corrupted: &'static str,
    pub danger: &'static str,
    pub warning: &'static str,
    pub success: &'static str,
}

pub const THEME: Theme = Theme {
    abyss: "#060504",
    background: "#0C0A08",
    well: "#090705",
    surface: "#15110C",
    surface_high: "#1F1912",
    border_subtle: "#2A2118",
    border: "#4A3A26",
    bevel: "#6E5735",
    scrim: "rgba(0, 0, 0, 0.65)",

    gold_deep: "#6B5227",
    accent_dim: "#9A7B45",
    accent: "#D2B272",
    accent_bright: "#F0D9A3",
    gold_fill_top: "#D9BA79",
    gold_fill_bottom: "#A27E42",
    ink: "#171008",

    text_primary: "#E6DFCF",
    text_secondary: "#B3A891",
    text_muted: "#93876F",
    text_faint: "#6A5F4E",

    normal: "#C8C8C8",
    magic: "#8888FF",
    rare: "#E9C64C",
    unique: "#C9762F",
    gem: "#1BA29B",
    currency: "#CDBB93",
    divine: "#F5D67B",
    exalt: "#E9DD8E",

    corrupted: "#D20000",
    danger: "#EA6A52",
    warning: "#E0A04A",
    success: "#93A56B",
};

/// Tier colors (1 = best), mirroring `Theme.tierColors`.
pub const TIER_COLORS: [&str; 6] = [
    "#E2503C", // T0 / highest
    "#E2503C", // T1
    "#E06E3E", // T2
    "#DE8B46", // T3
    "#D6A44E", // T4
    "#C9B472", // T5
];

/// Clamps a tier (1 = best, 0 = highest) into [`TIER_COLORS`].
pub fn tier_color(tier: i32) -> &'static str {
    TIER_COLORS[tier.clamp(0, TIER_COLORS.len() as i32 - 1) as usize]
}

// Inline ink literals from DesignSystem.swift / ItemComponents.swift.
/// `PoButtonBody` disabled primary fill (`Color(hex: "2A231B")`).
pub const GOLD_FILL_DISABLED: &str = "#2A231B";
/// `ItemCardView` Armour stat ink (`Color(hex: "D08A5A")`).
pub const ARMOUR: &str = "#D08A5A";
/// `ItemCardView` Energy Shield stat ink (`Color(hex: "7FB7C9")`).
pub const ENERGY_SHIELD: &str = "#7FB7C9";

/// Bundled Alegreya stack with the system serif fallback from `PoFont`.
pub const SERIF_FAMILY: &str = "\"Alegreya\", Georgia, \"Times New Roman\", serif";
/// Bundled Alegreya Sans stack with the system sans fallback from `PoFont`.
pub const SANS_FAMILY: &str = "\"Alegreya Sans\", -apple-system, BlinkMacSystemFont, \"Segoe UI\", sans-serif";

/// `PoFont.Weight`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontWeight {
    Regular,
    Medium,
    SemiBold,
    Bold,
    Italic,
}

impl FontWeight {
    /// Bundled serif face name; `PoFont.serif` has no medium face and falls back to Regular.
    pub const fn serif_face(self) -> &'static str {
        match self {
            Self::SemiBold => "Alegreya-SemiBold",
            Self::Bold => "Alegreya-Bold",
            Self::Italic => "Alegreya-Italic",
            Self::Regular | Self::Medium => "Alegreya-Regular",
        }
    }

    /// Bundled sans face name; `PoFont.sans` only ships regular, medium and bold.
    pub const fn sans_face(self) -> &'static str {
        match self {
            Self::Medium => "AlegreyaSans-Medium",
            Self::Bold => "AlegreyaSans-Bold",
            Self::Regular | Self::SemiBold | Self::Italic => "AlegreyaSans-Regular",
        }
    }

    /// CSS `font-weight` equivalent for the browser font stack.
    pub const fn css_weight(self) -> u16 {
        match self {
            Self::Regular | Self::Italic => 400,
            Self::Medium => 500,
            Self::SemiBold => 600,
            Self::Bold => 700,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_css_mirrors_palette() {
        let css = include_str!("style.css");
        let tokens = [
            ("--abyss", THEME.abyss),
            ("--background", THEME.background),
            ("--well", THEME.well),
            ("--surface", THEME.surface),
            ("--surface-high", THEME.surface_high),
            ("--border-subtle", THEME.border_subtle),
            ("--border", THEME.border),
            ("--bevel", THEME.bevel),
            ("--scrim", THEME.scrim),
            ("--gold-deep", THEME.gold_deep),
            ("--accent-dim", THEME.accent_dim),
            ("--accent", THEME.accent),
            ("--accent-bright", THEME.accent_bright),
            ("--gold-fill-top", THEME.gold_fill_top),
            ("--gold-fill-bottom", THEME.gold_fill_bottom),
            ("--ink", THEME.ink),
            ("--gold-fill-disabled", GOLD_FILL_DISABLED),
            ("--text-primary", THEME.text_primary),
            ("--text-secondary", THEME.text_secondary),
            ("--text-muted", THEME.text_muted),
            ("--text-faint", THEME.text_faint),
            ("--normal", THEME.normal),
            ("--magic", THEME.magic),
            ("--rare", THEME.rare),
            ("--unique", THEME.unique),
            ("--gem", THEME.gem),
            ("--currency", THEME.currency),
            ("--divine", THEME.divine),
            ("--exalt", THEME.exalt),
            ("--corrupted", THEME.corrupted),
            ("--danger", THEME.danger),
            ("--warning", THEME.warning),
            ("--success", THEME.success),
            ("--armour", ARMOUR),
            ("--energy-shield", ENERGY_SHIELD),
        ];
        for (var, value) in tokens {
            let expected = format!("{var}: {value};");
            assert!(css.contains(&expected), "style.css missing `{expected}`");
        }
        for (i, color) in TIER_COLORS.iter().enumerate() {
            let expected = format!("--tier-{i}: {color};");
            assert!(css.contains(&expected), "style.css missing `{expected}`");
        }
    }
}
