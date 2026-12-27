//! Tab screens, settings/onboarding and the floating panel contents.

use dioxus::prelude::*;

/// League selected in Settings; always-mounted tabs watch it so their searches follow Settings.
pub static SETTINGS_LEAGUE: GlobalSignal<Option<String>> = Signal::global(|| None);

pub mod craft;
pub mod item_info;
pub mod live_search;
pub mod onboarding;
pub mod panel;
pub mod price_check;
pub mod settings;
pub mod trade;
pub mod waystones;

pub use craft::CraftTab;
pub use item_info::ItemInfoTab;
pub use live_search::{LiveSearchStatus, LiveSearchTab};
pub use onboarding::OnboardingView;
pub use panel::{
    check_panel_title, normalize_check_kind, CheckPanel, PriceCheckPanel,
};
pub use price_check::PriceCheckTab;
pub use trade::{trade_tab_active, TradeImport, TradeTab, SELECTED_TAB, TRADE_IMPORT};
pub use settings::{
    AccountSettingsView, CacheSettingsView, GameSettingsView, HotkeyEditor, HotkeySettingsView,
    LogViewerView, SettingsView,
};
pub use waystones::{WaystoneDetailView, WaystonesTab};
