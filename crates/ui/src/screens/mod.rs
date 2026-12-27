//! Tab screens, settings/onboarding and the floating panel contents.

use dioxus::prelude::*;

/// Current league shared by Settings, Trade, Price Check and Craft.
pub static SETTINGS_LEAGUE: GlobalSignal<Option<String>> = Signal::global(|| None);

static SAVING_LEAGUE: GlobalSignal<bool> = Signal::global(|| false);

async fn change_league(
    backend: &crate::backend::BackendHandle,
    league: String,
) -> Result<(), String> {
    let mut saving = SAVING_LEAGUE.signal();
    if *saving.peek() {
        return Err("A league change is already in progress.".into());
    }
    saving.set(true);
    let result = backend.0.set_league(league.clone()).await;
    if result.is_ok() {
        SETTINGS_LEAGUE.signal().set(Some(league));
    }
    saving.set(false);
    result
}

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
