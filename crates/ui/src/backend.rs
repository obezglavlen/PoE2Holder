//! Typed UI ↔ backend boundary.
//!
//! Command names mirror the frozen contract in `docs/IPC_CONTRACT.md` (snake_case). The wire
//! DTOs live in `poe2holder-api` (shared with the Tauri shell, single source of truth).
//! Screens only talk to [`Backend`]; [`MockBackend`] backs local dev and tests, while
//! [`crate::tauri_backend::TauriBackend`] bridges to the real shell through Tauri IPC.
//!
//! Methods are async (boxed futures) because Tauri `invoke` returns a Promise: on wasm the
//! main thread is the JS event loop, so blocking on a channel would deadlock the Promise.
//! Screens `spawn` the futures in Dioxus.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use poe2holder_core::{CraftRecipe, ItemParser, ParsedItem, Rarity};
use poe2holder_core::controller::ControllerBinding;

use crate::trade_query_editor::TradeSearchConfigExt;

pub use poe2holder_api::{
    AppState, BaseStatFilters, CraftCostEstimate, DiscoveryResult, FetchedItem, FetchedListing,
    FilterGroup, HotkeySettings, ItemProperty, ItemSearchConfig, ItemTypeEntry, ItemTypeGroup,
    ListingAccount, ListingInfo, ListingPrice, LiveSearchConfig, LiveSearchEntryView, ModMatch,
    NavigatePayload, OpenSettingsPayload, PanelCheckShowPayload, PanelShowPayload,
    Poe2ScoutCurrency, Poe2ScoutPricePoint, PriceCheckPayload, PriceSummary, PricedResult,
    QueryMode, RangeFilter, SortCriteria, StatCondition, StatCountValue, StatEntry,
    StatFilterGroup, StatRange, StatusFilter, TradeFilterDef, TradeFilterGroupDef,
    TradeFilterInputDef, TradeFilterInputState, TradeFilterOption, TradeFilterOptionDef,
    TradeFilterValue, TradeMetadata, TradeQueryBody, TradeSearchConfig, TradeSearchResult,
    TradeStatRow, TradeTabQuery,
};

/// Future returned by [`Backend`] methods (`'static` so Dioxus `spawn` can own it).
pub type BackendFuture<T> = Pin<Box<dyn Future<Output = T>>>;

/// Human-readable label for the dominant listing currency id.
pub fn currency_label(currency: &str) -> String {
    match currency.to_lowercase().as_str() {
        "divine" => "Divine".to_string(),
        "chaos" => "Chaos".to_string(),
        "exalted" => "Exalted".to_string(),
        "alch" => "Alchemy".to_string(),
        "regal" => "Regal".to_string(),
        "vaal" => "Vaal".to_string(),
        "annul" => "Annulment".to_string(),
        "mirror" => "Mirror".to_string(),
        "aug" => "Augmentation".to_string(),
        "transmute" => "Transmutation".to_string(),
        _ => currency.to_string(),
    }
}

/// Presentation helpers on the wire DTOs (kept in the UI so `api` stays pure serde).
pub trait PricedResultExt {
    fn whisper(&self) -> Option<&str>;
}

impl PricedResultExt for PricedResult {
    fn whisper(&self) -> Option<&str> {
        self.whisper
            .as_deref()
            .or(self.listing.listing.whisper.as_deref())
    }
}

pub trait ListingInfoExt {
    /// Mirrors `FetchedListing.displayPrice` (`"12 divine"` / `"1.5 divine"` / `"No price"`).
    fn display_price(&self) -> String;
    fn seller(&self) -> Option<&str>;
}

impl ListingInfoExt for ListingInfo {
    fn display_price(&self) -> String {
        let Some(price) = &self.price else {
            return "No price".to_string();
        };
        let (Some(amount), Some(currency)) = (price.amount, price.currency.as_deref()) else {
            return "No price".to_string();
        };
        let fmt = if amount.fract() == 0.0 {
            format!("{amount:.0}")
        } else {
            format!("{amount:.1}")
        };
        format!("{fmt} {currency}")
    }

    fn seller(&self) -> Option<&str> {
        self.account
            .as_ref()
            .and_then(|a| a.last_character_name.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

/// Backend commands the UI needs. Names match the frozen command contract.
pub trait Backend {
    fn app_state(&self) -> BackendFuture<AppState>;
    fn read_clipboard_text(&self) -> BackendFuture<Option<String>>;
    fn copy_to_clipboard(&self, text: String) -> BackendFuture<()>;
    fn price_modifier_defaults(
        &self,
        item: ParsedItem,
    ) -> BackendFuture<poe2holder_core::PriceModifiers> {
        Box::pin(async move { poe2holder_core::PriceModifiers::from_item(&item) })
    }
    fn price_check(&self, payload: PriceCheckPayload) -> BackendFuture<Result<PriceSummary, String>>;
    fn set_league(&self, league: String) -> BackendFuture<Result<(), String>>;
    fn open_trade_url(&self, league: String, search_id: Option<String>) -> BackendFuture<()>;
    fn scout_currencies(&self, league: &str) -> BackendFuture<Vec<Poe2ScoutCurrency>>;
    fn scout_price_history(
        &self,
        item: &ParsedItem,
        league: &str,
        currency: &str,
    ) -> BackendFuture<Result<Vec<Poe2ScoutPricePoint>, String>>;
    /// Frozen command `craft_recipes` (no args): all bundled + user craft recipes.
    fn craft_recipes(&self) -> BackendFuture<Vec<CraftRecipe>>;
    /// Frozen command `craft_cost` (`{ recipeId, league }`): chaos estimate + unpriced actions.
    fn craft_cost(&self, recipe_id: String, league: String) -> BackendFuture<CraftCostEstimate>;
    // Settings / onboarding / system (frozen contract in docs/IPC_CONTRACT.md).
    fn set_auto_copy(&self, enabled: bool) -> BackendFuture<Result<(), String>>;
    fn set_auto_update(&self, enabled: bool) -> BackendFuture<Result<(), String>>;
    fn check_updates(&self) -> BackendFuture<Result<Option<String>, String>>;
    fn install_update(&self, version: String) -> BackendFuture<Result<(), String>>;
    fn check_accessibility(&self) -> BackendFuture<bool>;
    fn open_accessibility_settings(&self) -> BackendFuture<()>;
    fn check_input_monitoring(&self) -> BackendFuture<bool>;
    fn open_input_monitoring_settings(&self) -> BackendFuture<()>;
    fn open_external(&self, url: String) -> BackendFuture<()>;
    fn pick_folder(&self) -> BackendFuture<Option<String>>;
    fn rescan_games(&self) -> BackendFuture<Vec<DiscoveryResult>>;
    fn validate_game_path(&self, path: String) -> BackendFuture<Option<DiscoveryResult>>;
    fn save_game_discovery(&self, discovery: DiscoveryResult) -> BackendFuture<Result<(), String>>;
    fn complete_onboarding(&self, discovery: DiscoveryResult) -> BackendFuture<Result<(), String>>;
    fn clear_game_path(&self) -> BackendFuture<Result<(), String>>;
    fn has_poesessid(&self) -> BackendFuture<bool>;
    /// Write-only secret: the value never comes back out of the backend.
    fn save_poesessid(&self, value: String) -> BackendFuture<Result<(), String>>;
    fn clear_poesessid(&self) -> BackendFuture<Result<(), String>>;
    fn set_hotkey(
        &self,
        which: String,
        key: String,
        modifiers: i64,
    ) -> BackendFuture<Result<(), String>>;
    fn set_controller_bindings(&self, bindings: BTreeMap<String, ControllerBinding>) -> BackendFuture<Result<(), String>>;
    fn record_controller_binding(&self, which: String) -> BackendFuture<Result<ControllerBinding, String>>;
    fn cache_size_bytes(&self) -> BackendFuture<u64>;
    fn clear_cache(&self) -> BackendFuture<()>;
    fn read_log(&self) -> BackendFuture<String>;
    fn clear_log(&self) -> BackendFuture<()>;

    // Trade + Live Search (frozen contract in docs/IPC_CONTRACT.md).
    /// Frozen command `trade_metadata` (no args): `/data/filters`, `/data/stats`, `/data/items`.
    fn trade_metadata(&self) -> BackendFuture<Result<TradeMetadata, String>>;
    /// Frozen command `trade_search` (`{ league, query }`).
    fn trade_search(
        &self,
        league: String,
        query: TradeTabQuery,
    ) -> BackendFuture<Result<TradeSearchResult, String>>;
    /// Frozen command `trade_fetch` (`{ ids, searchId }`), batches of ≤ 10 ids.
    fn trade_fetch(
        &self,
        ids: Vec<String>,
        search_id: String,
    ) -> BackendFuture<Result<Vec<FetchedListing>, String>>;
    /// Frozen command `listing_trade_url` (`{ config, listing }`).
    fn listing_trade_url(
        &self,
        config: TradeSearchConfig,
        listing: FetchedListing,
    ) -> BackendFuture<Result<String, String>>;
    /// Frozen command `live_search_list` (no args).
    fn live_search_list(&self) -> BackendFuture<Vec<LiveSearchEntryView>>;
    /// Frozen command `live_search_add_trade` (`{ config }`).
    fn live_search_add_trade(&self, config: TradeSearchConfig) -> BackendFuture<()>;
    /// Frozen command `live_search_add_item` (`{ item, selectedModIndices, baseStats, league }`).
    fn live_search_add_item(
        &self,
        item: ParsedItem,
        selected_mod_indices: Vec<usize>,
        base_stats: BaseStatFilters,
        league: String,
    ) -> BackendFuture<()>;
    /// Frozen command `live_search_update` (`{ entryId, config }`).
    fn live_search_update(&self, entry_id: String, config: LiveSearchConfig) -> BackendFuture<()>;
    /// Frozen command `live_search_remove` (`{ entryId }`).
    fn live_search_remove(&self, entry_id: String) -> BackendFuture<()>;
    /// Frozen command `live_search_clear` (no args).
    fn live_search_clear(&self) -> BackendFuture<()>;
    /// Frozen command `live_search_restart` (`{ entryId }`).
    fn live_search_restart(&self, entry_id: String) -> BackendFuture<()>;
    /// Frozen command `live_search_import_config` (`{ entryId }`).
    fn live_search_import_config(&self, entry_id: String) -> BackendFuture<Result<TradeTabQuery, String>>;
    /// Frozen command `live_search_listing_trade_url` (`{ entryId, listing }`).
    fn live_search_listing_trade_url(
        &self,
        entry_id: String,
        listing: FetchedListing,
    ) -> BackendFuture<Result<String, String>>;
    /// Subscribe to the frozen `live_search:snapshot` event (`LiveSearchEntryView[]`).
    /// The callback lives for the app lifetime (the Live Search tab stays mounted).
    fn subscribe_live_snapshots(&self, callback: Rc<dyn Fn(Vec<LiveSearchEntryView>)>);

    // Floating panels + shell events (frozen contract in docs/IPC_CONTRACT.md).
    /// Frozen command `panel_paste` (`{ kind }`): reads the clipboard and emits a fresh
    /// `panel:show` / `panel:check-show`.
    fn panel_paste(&self, kind: String) -> BackendFuture<()>;
    /// Frozen command `panel_hide` (no args): hides both panels and resets their payloads.
    fn panel_hide(&self) -> BackendFuture<()>;
    /// Frozen command `panel_current` (`{ kind }`): latest backed payload for catch-up on mount.
    fn panel_current(&self, kind: String) -> BackendFuture<Option<serde_json::Value>>;
    /// Subscribe to `app:navigate` (`{ tab }`) → tab id.
    fn subscribe_navigate(&self, callback: Rc<dyn Fn(String)>);
    /// Subscribe to `app:open-settings` (`{ section }`) → section id.
    fn subscribe_open_settings(&self, callback: Rc<dyn Fn(String)>);
    /// Subscribe to `panel:show` (Price Check panel state).
    fn subscribe_panel_show(&self, callback: Rc<dyn Fn(PanelShowPayload)>);
    /// Subscribe to `panel:check-show` (Item / Waystone check panel state).
    fn subscribe_panel_check_show(&self, callback: Rc<dyn Fn(PanelCheckShowPayload)>);
}

/// Shared handle passed through props/context; cheap clone, compared by pointer.
#[derive(Clone)]
pub struct BackendHandle(pub Rc<dyn Backend>);

impl BackendHandle {
    pub fn new<B: Backend + 'static>(backend: B) -> Self {
        Self(Rc::new(backend))
    }
}

impl PartialEq for BackendHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Default for BackendHandle {
    fn default() -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            Self::new(crate::tauri_backend::TauriBackend::new())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self::new(MockBackend::new())
        }
    }
}

/// In-memory backend for tests and local dev (`cargo run -p poe2holder-ui`).
pub struct MockBackend {
    state: RefCell<AppState>,
    clipboard: RefCell<Option<String>>,
    live_searches: RefCell<Vec<LiveSearchEntryView>>,
    next_live_id: Cell<u64>,
    live_snapshot_callback: RefCell<Option<Rc<dyn Fn(Vec<LiveSearchEntryView>)>>>,
    navigate_callback: RefCell<Option<Rc<dyn Fn(String)>>>,
    open_settings_callback: RefCell<Option<Rc<dyn Fn(String)>>>,
    panel_show_callback: RefCell<Option<Rc<dyn Fn(PanelShowPayload)>>>,
    panel_check_show_callback: RefCell<Option<Rc<dyn Fn(PanelCheckShowPayload)>>>,
    panel_price: RefCell<Option<PanelShowPayload>>,
    panel_check: RefCell<Option<PanelCheckShowPayload>>,
}

impl Default for MockBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MockBackend {
    pub fn new() -> Self {
        Self {
            state: RefCell::new(AppState::default()),
            clipboard: RefCell::new(None),
            live_searches: RefCell::new(Vec::new()),
            next_live_id: Cell::new(1),
            live_snapshot_callback: RefCell::new(None),
            navigate_callback: RefCell::new(None),
            open_settings_callback: RefCell::new(None),
            panel_show_callback: RefCell::new(None),
            panel_check_show_callback: RefCell::new(None),
            panel_price: RefCell::new(None),
            panel_check: RefCell::new(None),
        }
    }

    fn emit_navigate(&self, tab: &str) {
        let callback = self.navigate_callback.borrow().clone();
        if let Some(callback) = callback {
            callback(tab.to_string());
        }
    }

    fn next_live_id(&self) -> String {
        let id = self.next_live_id.get();
        self.next_live_id.set(id + 1);
        format!("mock-live-{id}")
    }

    fn emit_live_snapshot(&self) {
        let entries = self.live_searches.borrow().clone();
        let callback = self.live_snapshot_callback.borrow().clone();
        if let Some(callback) = callback {
            callback(entries);
        }
    }

    pub fn with_clipboard(text: impl Into<String>) -> Self {
        let backend = Self::new();
        *backend.clipboard.borrow_mut() = Some(text.into());
        backend
    }

    pub fn clipboard_text(&self) -> Option<String> {
        self.clipboard.borrow().clone()
    }
}

impl Backend for MockBackend {
    fn app_state(&self) -> BackendFuture<AppState> {
        let state = self.state.borrow().clone();
        Box::pin(async move { state })
    }

    fn set_controller_bindings(&self, bindings: BTreeMap<String, ControllerBinding>) -> BackendFuture<Result<(), String>> {
        self.state.borrow_mut().controller_bindings = bindings;
        Box::pin(async { Ok(()) })
    }

    fn record_controller_binding(&self, _which: String) -> BackendFuture<Result<ControllerBinding, String>> {
        Box::pin(async { Err("Controller input is unavailable in preview.".to_owned()) })
    }

    fn read_clipboard_text(&self) -> BackendFuture<Option<String>> {
        let text = self.clipboard.borrow().clone();
        Box::pin(async move { text })
    }

    fn copy_to_clipboard(&self, text: String) -> BackendFuture<()> {
        *self.clipboard.borrow_mut() = Some(text);
        Box::pin(async {})
    }

    fn set_league(&self, league: String) -> BackendFuture<Result<(), String>> {
        self.state.borrow_mut().league = league;
        Box::pin(async { Ok(()) })
    }

    fn open_trade_url(&self, league: String, search_id: Option<String>) -> BackendFuture<()> {
        let _ = (league, search_id); // no-op in dev
        Box::pin(async {})
    }

    fn price_check(&self, payload: PriceCheckPayload) -> BackendFuture<Result<PriceSummary, String>> {
        let result = if payload.league.trim().is_empty() {
            Err("No league selected.".to_string())
        } else {
            Ok(mock_summary(&payload))
        };
        Box::pin(async move { result })
    }

    fn scout_currencies(&self, _league: &str) -> BackendFuture<Vec<Poe2ScoutCurrency>> {
        let currencies = vec![
            Poe2ScoutCurrency {
                api_id: "divine".to_string(),
                text: "Divine Orb".to_string(),
            },
            Poe2ScoutCurrency {
                api_id: "chaos".to_string(),
                text: "Chaos Orb".to_string(),
            },
            Poe2ScoutCurrency {
                api_id: "exalted".to_string(),
                text: "Exalted Orb".to_string(),
            },
        ];
        Box::pin(async move { currencies })
    }

    fn scout_price_history(
        &self,
        _item: &ParsedItem,
        _league: &str,
        currency: &str,
    ) -> BackendFuture<Result<Vec<Poe2ScoutPricePoint>, String>> {
        let prices: [f64; 10] = [1.4, 1.55, 1.5, 1.8, 1.75, 2.1, 2.0, 2.35, 2.3, 2.6];
        let base = if currency.eq_ignore_ascii_case("divine") {
            10.0
        } else {
            1.0
        };
        const START: f64 = 1_797_508_800.0; // 2026-12-17T12:00:00Z
        let points = prices
            .iter()
            .enumerate()
            .map(|(i, p)| Poe2ScoutPricePoint {
                price: (p * base * 100.0).round() / 100.0,
                time: START + i as f64 * 86_400.0,
                quantity: None,
            })
            .collect();
        Box::pin(async move { Ok(points) })
    }

    fn craft_recipes(&self) -> BackendFuture<Vec<CraftRecipe>> {
        let recipes = poe2holder_core::craft::default_recipes();
        Box::pin(async move { recipes })
    }

    fn craft_cost(&self, recipe_id: String, league: String) -> BackendFuture<CraftCostEstimate> {
        let _ = league; // fake cost does not depend on the league
        let recipes = poe2holder_core::craft::default_recipes();
        let estimate = match recipes.iter().find(|recipe| recipe.id == recipe_id) {
            Some(recipe) => {
                let quantity: i32 = recipe
                    .steps
                    .iter()
                    .filter(|step| step.quantity > 0)
                    .map(|step| step.quantity)
                    .sum();
                CraftCostEstimate {
                    chaos: quantity as f64 * 1.5,
                    unpriced_actions: Vec::new(),
                }
            }
            None => CraftCostEstimate {
                chaos: 0.0,
                unpriced_actions: Vec::new(),
            },
        };
        Box::pin(async move { estimate })
    }

    fn set_auto_copy(&self, enabled: bool) -> BackendFuture<Result<(), String>> {
        let mut state = self.state.borrow_mut();
        if enabled && !state.auto_copy_supported {
            return Box::pin(async {
                Err("Copy the item in-game before pressing a hotkey.".to_owned())
            });
        }
        state.auto_copy_enabled = enabled;
        Box::pin(async { Ok(()) })
    }

    fn set_auto_update(&self, enabled: bool) -> BackendFuture<Result<(), String>> {
        self.state.borrow_mut().auto_update_enabled = enabled;
        Box::pin(async { Ok(()) })
    }

    fn check_updates(&self) -> BackendFuture<Result<Option<String>, String>> {
        Box::pin(async { Err("Updates are unavailable in this build.".to_string()) })
    }

    fn install_update(&self, _version: String) -> BackendFuture<Result<(), String>> {
        Box::pin(async { Err("Updates are unavailable in this build.".to_string()) })
    }

    fn check_accessibility(&self) -> BackendFuture<bool> {
        let trusted = self.state.borrow().accessibility_trusted;
        Box::pin(async move { trusted })
    }

    fn open_accessibility_settings(&self) -> BackendFuture<()> {
        Box::pin(async {})
    }

    fn check_input_monitoring(&self) -> BackendFuture<bool> {
        Box::pin(async { true })
    }

    fn open_input_monitoring_settings(&self) -> BackendFuture<()> {
        Box::pin(async {})
    }

    fn open_external(&self, _url: String) -> BackendFuture<()> {
        Box::pin(async {})
    }

    fn pick_folder(&self) -> BackendFuture<Option<String>> {
        Box::pin(async { None })
    }

    fn rescan_games(&self) -> BackendFuture<Vec<DiscoveryResult>> {
        Box::pin(async { Vec::new() })
    }

    fn validate_game_path(&self, path: String) -> BackendFuture<Option<DiscoveryResult>> {
        let trimmed = path.trim().to_string();
        let result = (!trimmed.is_empty()).then(|| DiscoveryResult {
            log_path: Some(format!("{trimmed}/logs/Client.txt")),
            game_path: trimmed,
            prefix_path: None,
            config_path: None,
            executable: String::new(),
            display_name: String::new(),
        });
        Box::pin(async move { result })
    }

    fn save_game_discovery(&self, discovery: DiscoveryResult) -> BackendFuture<Result<(), String>> {
        let mut state = self.state.borrow_mut();
        state.game_path = Some(discovery.game_path);
        state.log_path = discovery.log_path;
        state.prefix_path = discovery.prefix_path;
        state.is_setup_complete = true;
        drop(state);
        Box::pin(async { Ok(()) })
    }

    fn complete_onboarding(&self, discovery: DiscoveryResult) -> BackendFuture<Result<(), String>> {
        self.save_game_discovery(discovery)
    }

    fn clear_game_path(&self) -> BackendFuture<Result<(), String>> {
        let mut state = self.state.borrow_mut();
        state.game_path = None;
        state.log_path = None;
        state.prefix_path = None;
        state.is_setup_complete = false;
        drop(state);
        Box::pin(async { Ok(()) })
    }

    fn has_poesessid(&self) -> BackendFuture<bool> {
        let has = self.state.borrow().has_poesessid;
        Box::pin(async move { has })
    }

    fn save_poesessid(&self, value: String) -> BackendFuture<Result<(), String>> {
        // Mirror the real command: only the non-secret flag is kept, blank deletes.
        let cleared = value.trim().is_empty();
        self.state.borrow_mut().has_poesessid = !cleared;
        Box::pin(async { Ok(()) })
    }

    fn clear_poesessid(&self) -> BackendFuture<Result<(), String>> {
        self.state.borrow_mut().has_poesessid = false;
        Box::pin(async { Ok(()) })
    }

    fn set_hotkey(
        &self,
        which: String,
        key: String,
        modifiers: i64,
    ) -> BackendFuture<Result<(), String>> {
        let settings = HotkeySettings { key, modifiers };
        let mut state = self.state.borrow_mut();
        if modifiers == 0
            || settings.key.len() != 1
            || !settings.key.as_bytes()[0].is_ascii_alphanumeric()
        {
            return Box::pin(async {
                Err("Choose a supported key and at least one modifier.".to_owned())
            });
        }
        for (action, binding) in [
            ("priceCheck", &state.hotkey),
            ("quickTrade", &state.quick_trade_hotkey),
            ("itemCheck", &state.item_check_hotkey),
            ("waystoneCheck", &state.waystone_check_hotkey),
        ] {
            if which != action
                && binding.modifiers == modifiers
                && binding.key.eq_ignore_ascii_case(&settings.key)
            {
                return Box::pin(async { Err("This shortcut is already assigned.".to_owned()) });
            }
        }
        match which.as_str() {
            "priceCheck" => state.hotkey = settings,
            "quickTrade" => state.quick_trade_hotkey = settings,
            "itemCheck" => state.item_check_hotkey = settings,
            "waystoneCheck" => state.waystone_check_hotkey = settings,
            _ => return Box::pin(async { Err("Unknown hotkey action.".to_owned()) }),
        }
        Box::pin(async { Ok(()) })
    }

    fn cache_size_bytes(&self) -> BackendFuture<u64> {
        Box::pin(async { 0 })
    }

    fn clear_cache(&self) -> BackendFuture<()> {
        Box::pin(async {})
    }

    fn read_log(&self) -> BackendFuture<String> {
        Box::pin(async { String::new() })
    }

    fn clear_log(&self) -> BackendFuture<()> {
        Box::pin(async {})
    }

    fn trade_metadata(&self) -> BackendFuture<Result<TradeMetadata, String>> {
        Box::pin(async { Ok(mock_trade_metadata()) })
    }

    fn trade_search(
        &self,
        league: String,
        _query: TradeTabQuery,
    ) -> BackendFuture<Result<TradeSearchResult, String>> {
        let result = if league.trim().is_empty() {
            Err("No league selected.".to_string())
        } else {
            let ids = vec![
                "mock-listing-1".to_string(),
                "mock-listing-2".to_string(),
            ];
            Ok(TradeSearchResult {
                id: "mock-search-id".to_string(),
                total: ids.len() as i64,
                result: ids,
            })
        };
        Box::pin(async move { result })
    }

    fn trade_fetch(
        &self,
        ids: Vec<String>,
        _search_id: String,
    ) -> BackendFuture<Result<Vec<FetchedListing>, String>> {
        let listings = ids
            .iter()
            .enumerate()
            .map(|(index, id)| mock_listing(id, index))
            .collect();
        Box::pin(async move { Ok(listings) })
    }

    fn listing_trade_url(
        &self,
        config: TradeSearchConfig,
        _listing: FetchedListing,
    ) -> BackendFuture<Result<String, String>> {
        let result = if config.league.trim().is_empty() {
            Err("No league selected.".to_string())
        } else {
            Ok(format!(
                "https://pathofexile2.com/trade/search/poe2/{}",
                config.league.trim()
            ))
        };
        Box::pin(async move { result })
    }

    fn live_search_list(&self) -> BackendFuture<Vec<LiveSearchEntryView>> {
        let list = self.live_searches.borrow().clone();
        Box::pin(async move { list })
    }

    fn live_search_add_trade(&self, config: TradeSearchConfig) -> BackendFuture<()> {
        let id = self.next_live_id();
        self.live_searches.borrow_mut().push(LiveSearchEntryView {
            id,
            config: LiveSearchConfig::Trade(config),
            status: "live".to_string(),
            new_results: Vec::new(),
            failed_message: None,
        });
        self.emit_live_snapshot();
        self.emit_navigate("liveSearch");
        Box::pin(async {})
    }

    fn live_search_add_item(
        &self,
        item: ParsedItem,
        selected_mod_indices: Vec<usize>,
        base_stats: BaseStatFilters,
        league: String,
    ) -> BackendFuture<()> {
        let id = self.next_live_id();
        let config = ItemSearchConfig {
            item,
            selected_mod_indices: selected_mod_indices.into_iter().collect(),
            base_stats,
            league,
        };
        self.live_searches.borrow_mut().push(LiveSearchEntryView {
            id,
            config: LiveSearchConfig::Item(config),
            status: "live".to_string(),
            new_results: Vec::new(),
            failed_message: None,
        });
        self.emit_live_snapshot();
        self.emit_navigate("liveSearch");
        Box::pin(async {})
    }

    fn live_search_update(&self, entry_id: String, config: LiveSearchConfig) -> BackendFuture<()> {
        if let Some(entry) = self
            .live_searches
            .borrow_mut()
            .iter_mut()
            .find(|entry| entry.id == entry_id)
        {
            entry.config = config;
            entry.status = "live".to_string();
            entry.failed_message = None;
            entry.new_results = Vec::new();
        }
        self.emit_live_snapshot();
        Box::pin(async {})
    }

    fn live_search_remove(&self, entry_id: String) -> BackendFuture<()> {
        self.live_searches
            .borrow_mut()
            .retain(|entry| entry.id != entry_id);
        self.emit_live_snapshot();
        Box::pin(async {})
    }

    fn live_search_clear(&self) -> BackendFuture<()> {
        self.live_searches.borrow_mut().clear();
        self.emit_live_snapshot();
        Box::pin(async {})
    }

    fn live_search_restart(&self, entry_id: String) -> BackendFuture<()> {
        if let Some(entry) = self
            .live_searches
            .borrow_mut()
            .iter_mut()
            .find(|entry| entry.id == entry_id)
        {
            entry.status = "live".to_string();
            entry.failed_message = None;
            entry.new_results = Vec::new();
        }
        self.emit_live_snapshot();
        Box::pin(async {})
    }

    fn live_search_import_config(
        &self,
        entry_id: String,
    ) -> BackendFuture<Result<TradeTabQuery, String>> {
        let entry = self
            .live_searches
            .borrow()
            .iter()
            .find(|entry| entry.id == entry_id)
            .cloned();
        let result = match entry {
            None => Err("Unknown live search entry.".to_string()),
            Some(entry) => {
                let groups = mock_trade_metadata().filter_groups;
                match entry.config {
                    LiveSearchConfig::Trade(config) => {
                        Ok(config.build_query(&groups, None, None, None))
                    }
                    LiveSearchConfig::Item(config) => {
                        let mut trade = TradeSearchConfig {
                            league: config.league,
                            status: "any".to_string(),
                            name: None,
                            r#type: None,
                            name_input: config.item.base_type.clone(),
                            filter_states: HashMap::new(),
                            stat_rows: Vec::new(),
                            stat_mode: "and".to_string(),
                            stat_count_min: String::new(),
                            rarity: config.item.rarity,
                        };
                        if config.item.rarity == Rarity::Unique {
                            trade.name = Some(config.item.name.clone());
                            trade.r#type = Some(config.item.base_type.clone());
                            trade.name_input = config.item.name.clone();
                        }
                        Ok(trade.build_query(&groups, None, None, None))
                    }
                }
            }
        };
        Box::pin(async move { result })
    }

    fn live_search_listing_trade_url(
        &self,
        entry_id: String,
        _listing: FetchedListing,
    ) -> BackendFuture<Result<String, String>> {
        let league = self
            .live_searches
            .borrow()
            .iter()
            .find(|entry| entry.id == entry_id)
            .map(|entry| match &entry.config {
                LiveSearchConfig::Trade(config) => config.league.clone(),
                LiveSearchConfig::Item(config) => config.league.clone(),
            });
        let result = match league {
            Some(league) if !league.trim().is_empty() => Ok(format!(
                "https://pathofexile2.com/trade/search/poe2/{}",
                league.trim()
            )),
            Some(_) => Err("No league selected.".to_string()),
            None => Err("Unknown live search entry.".to_string()),
        };
        Box::pin(async move { result })
    }

    fn subscribe_live_snapshots(&self, callback: Rc<dyn Fn(Vec<LiveSearchEntryView>)>) {
        *self.live_snapshot_callback.borrow_mut() = Some(callback);
    }

    fn panel_paste(&self, kind: String) -> BackendFuture<()> {
        let text = self.clipboard.borrow().clone();
        let empty = text.as_deref().map_or(true, |t| t.trim().is_empty());
        let parsed = if empty {
            None
        } else {
            text.as_deref().and_then(ItemParser::parse)
        };
        let error = if empty {
            Some("Clipboard is empty. Copy an item in-game first.".to_string())
        } else if parsed.is_none() {
            Some("Clipboard does not contain a valid PoE2 item.".to_string())
        } else {
            None
        };
        if kind == "item" || kind == "waystone" {
            let payload = PanelCheckShowPayload {
                kind,
                item: parsed,
                error,
                needs_accessibility_permission: false,
            };
            *self.panel_check.borrow_mut() = Some(payload.clone());
            let callback = self.panel_check_show_callback.borrow().clone();
            if let Some(callback) = callback {
                callback(payload);
            }
        } else {
            let (league, leagues) = {
                let state = self.state.borrow();
                (state.league.clone(), state.leagues.clone())
            };
            let payload = PanelShowPayload {
                kind: "priceCheck".to_string(),
                auto_search: parsed.is_some(),
                item: parsed,
                error,
                needs_accessibility_permission: false,
                league,
                leagues,
            };
            *self.panel_price.borrow_mut() = Some(payload.clone());
            let callback = self.panel_show_callback.borrow().clone();
            if let Some(callback) = callback {
                callback(payload);
            }
        }
        Box::pin(async {})
    }

    fn panel_hide(&self) -> BackendFuture<()> {
        *self.panel_price.borrow_mut() = None;
        *self.panel_check.borrow_mut() = None;
        Box::pin(async {})
    }

    fn panel_current(&self, kind: String) -> BackendFuture<Option<serde_json::Value>> {
        let value = match kind.as_str() {
            "item" | "waystone" | "panel-check" => self
                .panel_check
                .borrow()
                .as_ref()
                .and_then(|payload| serde_json::to_value(payload).ok()),
            _ => self
                .panel_price
                .borrow()
                .as_ref()
                .and_then(|payload| serde_json::to_value(payload).ok()),
        };
        Box::pin(async move { value })
    }

    fn subscribe_navigate(&self, callback: Rc<dyn Fn(String)>) {
        *self.navigate_callback.borrow_mut() = Some(callback);
    }

    fn subscribe_open_settings(&self, callback: Rc<dyn Fn(String)>) {
        *self.open_settings_callback.borrow_mut() = Some(callback);
    }

    fn subscribe_panel_show(&self, callback: Rc<dyn Fn(PanelShowPayload)>) {
        *self.panel_show_callback.borrow_mut() = Some(callback);
    }

    fn subscribe_panel_check_show(&self, callback: Rc<dyn Fn(PanelCheckShowPayload)>) {
        *self.panel_check_show_callback.borrow_mut() = Some(callback);
    }
}

fn mock_listing(id: &str, index: usize) -> FetchedListing {
    let price = 2.0 + index as f64;
    FetchedListing {
        id: id.to_string(),
        item: FetchedItem {
            name: Some("Mock Item".to_string()),
            type_line: Some("Gold Ring".to_string()),
            base_type: Some("Gold Ring".to_string()),
            item_level: Some(80),
            frame_type: Some(2),
            properties: Some(vec![ItemProperty {
                name: "Item Level".to_string(),
                values: vec![vec!["80".to_string()]],
                display_mode: None,
                r#type: None,
            }]),
            explicit_mods: Some(vec!["+10 to maximum Life".to_string()]),
            ..Default::default()
        },
        listing: ListingInfo {
            price: Some(ListingPrice {
                r#type: None,
                amount: Some(price),
                currency: Some("divine".to_string()),
            }),
            account: Some(ListingAccount {
                name: None,
                last_character_name: Some(format!("MockSeller{}", index + 1)),
            }),
            whisper: Some(format!(
                "Hi, I would like to buy your Mock Item listed for {price} divine in Standard."
            )),
            ..Default::default()
        },
    }
}

fn mock_trade_metadata() -> TradeMetadata {
    let opt = |id: &str, text: &str| TradeFilterOption {
        id: Some(id.to_string()),
        text: Some(text.to_string()),
    };
    let filter = |id: &str, text: &str, min_max: bool, option: Option<TradeFilterOptionDef>| TradeFilterDef {
        id: id.to_string(),
        text: Some(text.to_string()),
        full_span: None,
        min_max: Some(min_max),
        input: None,
        option,
    };
    TradeMetadata {
        filter_groups: vec![
            TradeFilterGroupDef {
                id: "status_filters".to_string(),
                title: Some("Status".to_string()),
                hidden: None,
                filters: vec![filter(
                    "status",
                    "Status",
                    false,
                    Some(TradeFilterOptionDef {
                        options: vec![opt("online", "Online"), opt("any", "Any")],
                    }),
                )],
            },
            TradeFilterGroupDef {
                id: "type_filters".to_string(),
                title: Some("Type Filters".to_string()),
                hidden: None,
                filters: vec![
                    filter(
                        "rarity",
                        "Item Rarity",
                        false,
                        Some(TradeFilterOptionDef {
                            options: vec![
                                opt("any", "Any"),
                                opt("normal", "Normal"),
                                opt("magic", "Magic"),
                                opt("rare", "Rare"),
                                opt("unique", "Unique"),
                            ],
                        }),
                    ),
                    filter("ilvl", "Item Level", true, None),
                ],
            },
            TradeFilterGroupDef {
                id: "equipment_filters".to_string(),
                title: Some("Equipment Filters".to_string()),
                hidden: None,
                filters: vec![filter("dps", "Damage per Second", true, None)],
            },
        ],
        stats: vec![
            StatEntry::new("explicit.stat_1", "+# to maximum Life", Some("explicit")),
            StatEntry::new("pseudo.stat_1", "# total maximum Life", Some("pseudo")),
            StatEntry::new("explicit.stat_2", "+#% to Fire Resistance", Some("explicit")),
        ],
        item_types: vec![
            ItemTypeGroup {
                id: "currency".to_string(),
                label: "Currency".to_string(),
                entries: vec![ItemTypeEntry {
                    r#type: Some("Exalted Orb".to_string()),
                    text: Some("Exalted Orb".to_string()),
                    name: None,
                }],
            },
            ItemTypeGroup {
                id: "unique".to_string(),
                label: "Unique".to_string(),
                entries: vec![ItemTypeEntry {
                    r#type: Some("Stellar Amulet".to_string()),
                    text: Some("Astramentis Stellar Amulet".to_string()),
                    name: Some("Astramentis".to_string()),
                }],
            },
            ItemTypeGroup {
                id: "accessory".to_string(),
                label: "Accessory".to_string(),
                entries: vec![ItemTypeEntry {
                    r#type: Some("Gold Ring".to_string()),
                    text: Some("Gold Ring".to_string()),
                    name: None,
                }],
            },
        ],
    }
}

fn mock_summary(payload: &PriceCheckPayload) -> PriceSummary {
    let item = &payload.item;
    let median = match item.rarity {
        Rarity::Unique => 42.0,
        Rarity::Rare => 2.5,
        Rarity::Magic => 0.4,
        _ => 1.0,
    };
    let currency = if median >= 1.0 { "divine" } else { "exalted" };
    let display_name = if item.name.is_empty() {
        item.base_type.clone()
    } else {
        item.name.clone()
    };
    let query_mode = if matches!(item.rarity, Rarity::Rare | Rarity::Magic | Rarity::Waystone) {
        QueryMode::Similar
    } else {
        QueryMode::Exact
    };
    let results = [0.9_f64, 1.0, 1.1]
        .iter()
        .enumerate()
        .map(|(i, factor)| PricedResult {
            id: format!("mock-result-{i}"),
            listing: FetchedListing {
                id: format!("mock-listing-{i}"),
                item: FetchedItem {
                    name: Some(display_name.clone()),
                    type_line: Some(item.base_type.clone()),
                    base_type: Some(item.base_type.clone()),
                    item_level: item.item_level.map(i64::from),
                    frame_type: Some(2),
                    explicit_mods: Some(
                        item.explicit_mods.iter().map(|m| m.text.clone()).collect(),
                    ),
                    implicit_mods: None,
                    ..Default::default()
                },
                listing: ListingInfo {
                    price: Some(ListingPrice {
                        r#type: None,
                        amount: Some((median * factor * 10.0).round() / 10.0),
                        currency: Some(currency.to_string()),
                    }),
                    account: Some(ListingAccount {
                        name: None,
                        last_character_name: Some(format!("MockSeller{}", i + 1)),
                    }),
                    whisper: Some(format!(
                        "Hi, I would like to buy your {} listed for {:.1} {} in {}.",
                        display_name,
                        median * factor,
                        currency,
                        payload.league
                    )),
                    ..Default::default()
                },
            },
            chaos_value: None,
            whisper: None,
        })
        .collect::<Vec<_>>();
    let prices: Vec<f64> = results
        .iter()
        .filter_map(|r| r.listing.listing.price.as_ref()?.amount)
        .collect();
    let min_price = prices.iter().copied().reduce(f64::min);
    let max_price = prices.iter().copied().reduce(f64::max);
    let listings = results.iter().map(|r| r.listing.clone()).collect();
    PriceSummary {
        id: "mock-summary".to_string(),
        query_mode,
        results,
        min_price,
        max_price,
        median_price: Some(median),
        mean_price: Some(median),
        total_listings: 3,
        matched_mods: payload
            .selected_mod_indices
            .as_ref()
            .map_or_else(|| item.all_mods().len(), Vec::len),
        unmatched_mods: 0,
        search_id: Some("mock-search".to_string()),
        currency: currency.to_string(),
        currency_label: currency_label(currency),
        league: payload.league.clone(),
        source_item: Some(item.clone()),
        matched: Vec::new(),
        unmatched: Vec::new(),
        listings,
        is_cached: false,
        failed_fetch_batches: 0,
        omitted_trade_filters: Vec::new(),
        trade_query: None,
        modifier_contributions: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use poe2holder_core::Mod;
    use std::future::Future;
    use std::task::{Context, Poll, Wake, Waker};

    /// Minimal executor for the immediately-ready futures returned by [`MockBackend`].
    fn block_on<F: Future>(future: F) -> F::Output {
        struct NoopWaker;
        impl Wake for NoopWaker {
            fn wake(self: std::sync::Arc<Self>) {}
        }
        let waker = Waker::from(std::sync::Arc::new(NoopWaker));
        let mut context = Context::from_waker(&waker);
        let mut future = Box::pin(future);
        loop {
            if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
                return value;
            }
        }
    }

    #[test]
    fn mock_update_setting_is_reflected_in_app_state() {
        let backend = MockBackend::new();
        assert!(block_on(backend.app_state()).auto_update_enabled);
        block_on(backend.set_auto_update(false)).unwrap();
        assert!(!block_on(backend.app_state()).auto_update_enabled);
        assert!(block_on(backend.check_updates()).is_err());
    }

    #[test]
    fn mock_price_check_returns_summary_for_payload() {
        let backend = MockBackend::new();
        let mut item = ParsedItem::new(Rarity::Rare, "Doom Fang", "Vaal Blade");
        item.explicit_mods.push(Mod {
            text: "+80 to maximum Life".to_string(),
            tier: Some(2),
            roll_range: None,
            values: vec![80.0],
        });
        let payload = PriceCheckPayload {
            item,
            selected_mod_indices: Some(vec![0]),
            modifier_filters: Default::default(),
            base_stats: BaseStatFilters::default(),
            filter_by_base: true,
            smart_search: true,
            league: "Standard".to_string(),
        };
        let summary = block_on(backend.price_check(payload.clone())).unwrap();
        assert_eq!(summary.league, "Standard");
        assert_eq!(summary.median_price, Some(2.5));
        assert_eq!(summary.currency_label, "Divine");
        assert_eq!(summary.results.len(), 3);
        assert_eq!(summary.matched_mods, 1);
        assert_eq!(summary.query_mode, QueryMode::Similar);
        assert_eq!(
            summary.results[0].listing.listing.display_price(),
            "2.3 divine"
        );
        assert_eq!(backend.clipboard_text(), None);
        block_on(backend.copy_to_clipboard("hi".to_string()));
        assert_eq!(backend.clipboard_text().as_deref(), Some("hi"));
        block_on(backend.set_league("Hardcore".to_string())).unwrap();
        assert_eq!(block_on(backend.app_state()).league, "Hardcore");
        assert!(block_on(backend.price_check(PriceCheckPayload {
            league: "  ".to_string(),
            ..payload
        }))
        .is_err());
    }

    #[test]
    fn mock_panel_paste_publishes_payloads_and_catches_up() {
        const ITEM_TEXT: &str = "Rarity: Rare\nDoom Loop\nGold Ring\n--------\nItem Level: 80";
        let backend = MockBackend::with_clipboard(ITEM_TEXT);
        let seen = Rc::new(RefCell::new(None::<PanelShowPayload>));
        let seen_callback = seen.clone();
        backend.subscribe_panel_show(Rc::new(move |payload| {
            *seen_callback.borrow_mut() = Some(payload);
        }));
        block_on(backend.panel_paste("priceCheck".to_string()));
        let payload = seen.borrow().clone().unwrap();
        assert_eq!(payload.kind, "priceCheck");
        assert!(payload.auto_search);
        assert_eq!(payload.item.as_ref().map(|item| item.name.as_str()), Some("Doom Loop"));
        assert!(block_on(backend.panel_current("panel-price".to_string())).is_some());

        let check_seen = Rc::new(RefCell::new(None::<PanelCheckShowPayload>));
        let check_callback = check_seen.clone();
        backend.subscribe_panel_check_show(Rc::new(move |payload| {
            *check_callback.borrow_mut() = Some(payload);
        }));
        block_on(backend.panel_paste("waystone".to_string()));
        assert_eq!(check_seen.borrow().as_ref().unwrap().kind, "waystone");
        assert!(block_on(backend.panel_current("panel-check".to_string())).is_some());

        block_on(backend.panel_hide());
        assert!(block_on(backend.panel_current("panel-check".to_string())).is_none());
    }

    #[test]
    fn mock_craft_recipes_and_cost_use_bundled_defaults() {
        let backend = MockBackend::new();
        let recipes = block_on(backend.craft_recipes());
        assert_eq!(recipes, poe2holder_core::craft::default_recipes());

        let known = block_on(backend.craft_cost(
            "upgrade_normal_to_rare".to_string(),
            "Standard".to_string(),
        ));
        assert!(known.chaos > 0.0);
        assert!(known.unpriced_actions.is_empty());

        let unknown = block_on(backend.craft_cost("nope".to_string(), "Standard".to_string()));
        assert_eq!(unknown.chaos, 0.0);
        assert!(unknown.unpriced_actions.is_empty());
    }

    #[test]
    fn display_price_matches_swift_formatting() {
        let listing = ListingInfo {
            price: Some(ListingPrice {
                r#type: None,
                amount: Some(12.0),
                currency: Some("divine".to_string()),
            }),
            ..Default::default()
        };
        assert_eq!(listing.display_price(), "12 divine");
        let listing = ListingInfo {
            price: Some(ListingPrice {
                r#type: None,
                amount: Some(1.5),
                currency: Some("exalted".to_string()),
            }),
            ..Default::default()
        };
        assert_eq!(listing.display_price(), "1.5 exalted");
        assert_eq!(ListingInfo::default().display_price(), "No price");
    }
}
