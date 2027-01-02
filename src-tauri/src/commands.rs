//! Tauri commands: thin wrappers over `poe2holder-app` / `poe2holder-core`.
//!
//! Command names are frozen (snake_case, see `docs/IPC_CONTRACT.md`); arguments use Tauri's
//! default camelCase JS naming.

use std::collections::HashSet;

use poe2holder_app::live_search_store::ItemSearchConfig;
use poe2holder_app::logger::{log, Logger};
use poe2holder_app::secrets::POESESSID_ACCOUNT;
use poe2holder_app::trade::TradeClient;
use poe2holder_core::craft::default_recipes;
use poe2holder_core::HotkeySettings;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use uuid::Uuid;

use poe2holder_api::{
    AppState, BaseStatFilters, CraftCostEstimate, CraftRecipe, DiscoveryResult, FetchedListing,
    LiveSearchConfig, LiveSearchEntryView, Poe2ScoutCurrency, Poe2ScoutItem, Poe2ScoutPricePoint,
    PriceCheckPayload, PriceSummary, TradeMetadata, TradeSearchConfig, TradeSearchResult,
    TradeTabQuery,
};

use crate::convert;
use crate::{panel, platform, Backend};

// MARK: - App state, settings, system

#[tauri::command(async)]
pub fn app_state(backend: State<'_, Backend>) -> AppState {
    let data = &backend.data;
    let (controller_devices, controller_error) = {
        let controller = backend.controller.lock().unwrap_or_else(|e| e.into_inner());
        (controller.devices.clone(), controller.error.clone())
    };
    AppState {
        controller_bindings: data.controller_bindings(),
        controller_devices,
        controller_error,
        is_setup_complete: data.is_setup_complete(),
        game_path: data.game_path(),
        log_path: data.log_path(),
        prefix_path: data.prefix_path(),
        league: data.league(),
        leagues: backend.leagues(),
        auto_copy_enabled: data.auto_copy_enabled(),
        auto_copy_supported: cfg!(any(target_os = "macos", target_os = "windows")),
        auto_update_enabled: data.auto_update_enabled(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        updater_available: crate::updater::available(),
        is_windows: cfg!(target_os = "windows"),
        hotkey_errors: backend
            .hotkeys
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .errors
            .clone(),
        accessibility_trusted: platform::is_accessibility_trusted(),
        hotkey: data.hotkey(),
        quick_trade_hotkey: data.quick_trade_hotkey(),
        item_check_hotkey: data.item_check_hotkey(),
        waystone_check_hotkey: data.waystone_check_hotkey(),
        has_poesessid: data.has_poesessid(),
        price_history_currency: data.price_history_currency(),
        settings_warning: data.warning(),
    }
}

#[tauri::command(async)]
pub fn set_controller_bindings(
    bindings: std::collections::BTreeMap<String, poe2holder_core::controller::ControllerBinding>,
    backend: State<'_, Backend>,
) -> Result<(), String> {
    backend.data.set_controller_bindings(bindings)
}

#[tauri::command]
pub async fn record_controller_binding(
    which: String,
    backend: State<'_, Backend>,
) -> Result<poe2holder_core::controller::ControllerBinding, String> {
    if !["priceCheck", "quickTrade", "itemCheck", "waystoneCheck", "closePanel"]
        .contains(&which.as_str())
    {
        return Err("Unknown controller action.".into());
    }
    let controller = std::sync::Arc::clone(&backend.controller);
    let data = std::sync::Arc::clone(&backend.data);
    tauri::async_runtime::spawn_blocking(move || {
        let binding = crate::controller::record(&controller, std::time::Duration::from_secs(15))?;
        let mut bindings = data.controller_bindings();
        bindings.insert(which, binding.clone());
        data.set_controller_bindings(bindings)?;
        Ok(binding)
    })
    .await
    .map_err(|error| format!("Controller recording failed: {error}"))?
}

#[tauri::command(async)]
pub fn set_league(league: String, backend: State<'_, Backend>) -> Result<(), String> {
    backend.data.set_league(&league)
}

#[tauri::command(async)]
pub fn set_auto_copy(enabled: bool, backend: State<'_, Backend>) -> Result<(), String> {
    backend.data.set_auto_copy_enabled(enabled)
}

#[tauri::command(async)]
pub fn set_auto_update(enabled: bool, backend: State<'_, Backend>) -> Result<(), String> {
    backend.data.set_auto_update_enabled(enabled)
}

#[tauri::command]
pub async fn check_updates(app: AppHandle) -> Result<Option<String>, String> {
    crate::updater::check(app).await
}

#[tauri::command]
pub async fn install_update(app: AppHandle, version: String) -> Result<(), String> {
    crate::updater::install(app, version).await
}

#[tauri::command(async)]
pub fn check_accessibility() -> bool {
    platform::is_accessibility_trusted()
}

#[tauri::command(async)]
pub fn open_accessibility_settings() {
    platform::open_accessibility_settings();
}

#[tauri::command(async)]
pub fn check_input_monitoring() -> bool {
    platform::is_input_monitoring_granted()
}

#[tauri::command(async)]
pub fn open_input_monitoring_settings() {
    platform::open_input_monitoring_settings();
}

#[tauri::command(async)]
pub fn open_external(url: String) {
    if let Err(error) = platform::open_external(&url) {
        log(&format!("open_external rejected: {error}"));
    }
}

#[tauri::command(async)]
pub fn read_clipboard_text(app: AppHandle) -> Option<String> {
    app.clipboard()
        .read_text()
        .ok()
        .filter(|text| !text.is_empty())
}

#[tauri::command(async)]
pub fn copy_to_clipboard(app: AppHandle, text: String) {
    if let Err(error) = app.clipboard().write_text(text) {
        log(&format!("Clipboard write failed: {error}"));
    }
}

#[tauri::command(async)]
pub fn pick_folder() -> Option<String> {
    platform::pick_folder()
}

#[tauri::command(async)]
pub fn rescan_games() -> Vec<DiscoveryResult> {
    platform::discover()
}

#[tauri::command(async)]
pub fn validate_game_path(path: String) -> Option<DiscoveryResult> {
    platform::validate_game_path(&path)
}

fn persist_discovery(backend: &Backend, discovery: DiscoveryResult) -> Result<(), String> {
    backend.data.save_game_discovery(
        &discovery.game_path,
        discovery.log_path.as_deref(),
        discovery.prefix_path.as_deref(),
    )
}

#[tauri::command(async)]
pub fn save_game_discovery(
    discovery: DiscoveryResult,
    app: AppHandle,
    backend: State<'_, Backend>,
) -> Result<(), String> {
    persist_discovery(&backend, discovery)?;
    crate::apply_main_window_size(&app, true);
    Ok(())
}

#[tauri::command(async)]
pub fn complete_onboarding(
    discovery: DiscoveryResult,
    app: AppHandle,
    backend: State<'_, Backend>,
) -> Result<(), String> {
    persist_discovery(&backend, discovery)?;
    crate::apply_main_window_size(&app, true);
    Ok(())
}

#[tauri::command(async)]
pub fn clear_game_path(app: AppHandle, backend: State<'_, Backend>) -> Result<(), String> {
    backend.data.clear_game_path()?;
    crate::apply_main_window_size(&app, false);
    Ok(())
}

#[tauri::command(async)]
pub fn has_poesessid(backend: State<'_, Backend>) -> bool {
    backend.data.has_poesessid()
}

#[tauri::command(async)]
pub fn save_poesessid(value: String, backend: State<'_, Backend>) -> Result<(), String> {
    // A blank value deletes the entry in SecretStore::set; the flag must match.
    let cleared = value.trim().is_empty();
    match backend.secrets.set(POESESSID_ACCOUNT, &value) {
        Ok(()) => {
            // Invalidate cached sessions in running live searches (no stale cookie reused).
            backend.live_searches.stop_all();
            backend.data.set_has_poesessid(!cleared).map_err(|error| {
                format!("Account updated, but the saved status could not be updated. {error}")
            })?;
            log(if cleared {
                "POESESSID cleared"
            } else {
                "POESESSID saved"
            });
            Ok(())
        }
        Err(error) => {
            // SecretError never contains the value.
            log(&format!("POESESSID save failed: {error}"));
            Err(error.to_string())
        }
    }
}

#[tauri::command(async)]
pub fn clear_poesessid(backend: State<'_, Backend>) -> Result<(), String> {
    match backend.secrets.delete(POESESSID_ACCOUNT) {
        Ok(()) => {
            // Invalidate cached sessions in running live searches (no stale cookie reused).
            backend.live_searches.stop_all();
            backend.data.set_has_poesessid(false).map_err(|error| {
                format!("Account updated, but the saved status could not be updated. {error}")
            })?;
            log("POESESSID cleared");
            Ok(())
        }
        Err(error) => {
            log(&format!("POESESSID clear failed: {error}"));
            Err(error.to_string())
        }
    }
}

#[tauri::command(async)]
pub fn set_hotkey(
    which: String,
    key: String,
    modifiers: i64,
    app: AppHandle,
    backend: State<'_, Backend>,
) -> Result<(), String> {
    use poe2holder_core::HotkeyAction;
    let action = match which.as_str() {
        "priceCheck" => HotkeyAction::PriceCheck,
        "quickTrade" => HotkeyAction::QuickTrade,
        "itemCheck" => HotkeyAction::ItemCheck,
        "waystoneCheck" => HotkeyAction::WaystoneCheck,
        _ => return Err("Unknown hotkey action.".to_owned()),
    };
    let settings = HotkeySettings { key, modifiers };
    let mut hotkeys = backend.hotkeys.lock().unwrap_or_else(|e| e.into_inner());
    hotkeys.register(&app, action, &settings, || match action {
        HotkeyAction::PriceCheck => backend.data.set_hotkey(&settings),
        HotkeyAction::QuickTrade => backend.data.set_quick_trade_hotkey(&settings),
        HotkeyAction::ItemCheck => backend.data.set_item_check_hotkey(&settings),
        HotkeyAction::WaystoneCheck => backend.data.set_waystone_check_hotkey(&settings),
    })
}

#[tauri::command(async)]
pub fn cache_size_bytes(backend: State<'_, Backend>) -> u64 {
    backend.cache.estimated_size()
}

#[tauri::command(async)]
pub fn clear_cache(backend: State<'_, Backend>) {
    backend.cache.clear_all();
}

#[tauri::command(async)]
pub fn read_log() -> String {
    let text = std::fs::read_to_string(Logger::new().log_file()).unwrap_or_default();
    const MAX_CHARS: usize = 200_000;
    let count = text.chars().count();
    if count > MAX_CHARS {
        text.chars().skip(count - MAX_CHARS).collect()
    } else {
        text
    }
}

#[tauri::command(async)]
pub fn clear_log() {
    Logger::new().clear();
}

// MARK: - Pricing, trade, Scout, craft

#[tauri::command(async)]
pub fn price_modifier_defaults(
    item: poe2holder_core::ParsedItem,
    backend: State<'_, Backend>,
) -> Result<poe2holder_core::PriceModifiers, String> {
    backend
        .estimator
        .price_modifier_defaults(&item)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn price_check(
    payload: PriceCheckPayload,
    backend: State<'_, Backend>,
) -> Result<PriceSummary, String> {
    let selected: Option<HashSet<usize>> = payload
        .selected_mod_indices
        .map(|indices| indices.into_iter().collect());
    let base_stats = convert::base_stat_filters(payload.base_stats);
    let summary = backend
        .estimator
        .estimate_with_filters(
            &payload.item,
            &payload.league,
            selected.as_ref(),
            &base_stats,
            payload.filter_by_base,
            payload.smart_search,
            &payload.modifier_filters,
        )
        .map_err(|error| {
            log(&format!("Search failed: {error}"));
            error.to_string()
        })?;
    let median = summary
        .median_price
        .map(|value| format!("{value:.1}"))
        .unwrap_or_else(|| "n/a".to_string());
    log(&format!(
        "Search results: {} listings, median={median}",
        summary.total_listings
    ));
    Ok(convert::price_summary(&summary))
}

#[tauri::command(async)]
pub fn open_trade_url(league: String, search_id: Option<String>) {
    if let Some(url) = TradeClient::trade_website_url(&league, search_id.as_deref()) {
        if let Err(error) = platform::open_external(&url) {
            log(&format!("open_trade_url failed: {error}"));
        }
    }
}

#[tauri::command(async)]
pub fn scout_currencies(league: String, backend: State<'_, Backend>) -> Vec<Poe2ScoutCurrency> {
    backend
        .scout
        .get_currencies(&league)
        .into_iter()
        .map(convert::scout_currency)
        .collect()
}

#[tauri::command(async)]
pub fn scout_items(
    league: String,
    backend: State<'_, Backend>,
) -> Result<Vec<Poe2ScoutItem>, String> {
    backend
        .scout
        .get_items(&league)
        .map(|items| items.into_iter().map(convert::scout_item).collect())
        .ok_or_else(|| format!("Could not load Scout items for {league}."))
}

#[tauri::command(async)]
pub fn scout_price_history(
    item_id: i64,
    league: String,
    reference_currency: String,
    backend: State<'_, Backend>,
) -> Result<Vec<Poe2ScoutPricePoint>, String> {
    backend
        .scout
        .get_price_history(item_id, &league, &reference_currency, 48)
        .map(|points| points.into_iter().map(convert::scout_price_point).collect())
        .ok_or_else(|| "Could not load price history.".to_string())
}

#[tauri::command(async)]
pub fn set_history_currency(currency: String, backend: State<'_, Backend>) -> Result<(), String> {
    backend.data.set_price_history_currency(&currency)
}

#[tauri::command(async)]
pub fn trade_metadata(backend: State<'_, Backend>) -> Result<TradeMetadata, String> {
    let filter_groups = backend.trade.get_filter_groups().map_err(|error| {
        log(&format!("Trade filters load failed: {error}"));
        error.to_string()
    })?;
    let stats = backend.trade.get_stats().map_err(|error| {
        log(&format!("Trade stats load failed: {error}"));
        error.to_string()
    })?;
    let item_types = backend.trade.get_item_types().map_err(|error| {
        log(&format!("Trade item types load failed: {error}"));
        error.to_string()
    })?;
    Ok(convert::trade_metadata(filter_groups, stats, item_types))
}

#[tauri::command(async)]
pub fn trade_search(
    league: String,
    query: TradeTabQuery,
    backend: State<'_, Backend>,
) -> Result<TradeSearchResult, String> {
    backend
        .trade
        .search(&league, &query)
        .map(|result| convert::trade_search_result(&result))
        .map_err(|error| {
            log(&format!("Trade search failed: {error}"));
            error.to_string()
        })
}

#[tauri::command(async)]
pub fn trade_fetch(
    ids: Vec<String>,
    search_id: String,
    backend: State<'_, Backend>,
) -> Result<Vec<FetchedListing>, String> {
    // Public fetch only (no POESESSID). The API accepts at most 10 ids per call.
    let mut listings = Vec::new();
    for batch in ids.chunks(10) {
        let fetched = backend
            .trade
            .fetch(batch, &search_id, None)
            .map_err(|error| error.to_string())?;
        listings.extend(
            fetched
                .iter()
                .map(|listing| convert::fetched_listing(listing)),
        );
    }
    Ok(listings)
}

#[tauri::command(async)]
pub fn listing_trade_url(
    config: TradeSearchConfig,
    listing: FetchedListing,
    backend: State<'_, Backend>,
) -> Result<String, String> {
    let config = convert::app_trade_search_config(config);
    let listing = convert::app_fetched_listing(listing);
    backend
        .live_searches
        .listing_trade_url_for_config(&config, &listing)
}

fn all_recipes(backend: &Backend) -> Vec<CraftRecipe> {
    let mut recipes = default_recipes();
    if let Some(user) = backend.cache.get::<Vec<CraftRecipe>>("craft:user_recipes") {
        for recipe in user {
            if !recipes.iter().any(|existing| existing.id == recipe.id) {
                recipes.push(recipe);
            }
        }
    }
    recipes
}

#[tauri::command(async)]
pub fn craft_recipes(backend: State<'_, Backend>) -> Vec<CraftRecipe> {
    all_recipes(&backend)
}

#[tauri::command(async)]
pub fn craft_cost(
    recipe_id: String,
    league: String,
    backend: State<'_, Backend>,
) -> CraftCostEstimate {
    let recipe = all_recipes(&backend)
        .into_iter()
        .find(|recipe| recipe.id == recipe_id);
    let Some(recipe) = recipe else {
        return CraftCostEstimate {
            chaos: 0.0,
            unpriced_actions: Vec::new(),
        };
    };
    // (core estimate converted to the wire DTO below)
    let mut chaos = 0.0;
    let mut unpriced_actions = Vec::new();
    for step in recipe.steps.iter().filter(|step| step.quantity > 0) {
        match backend
            .scout
            .chaos_equivalent(step.quantity as f64, &step.action, &league)
        {
            Some(value) => chaos += value,
            None => unpriced_actions.push(step.action.clone()),
        }
    }
    convert::craft_cost_estimate(poe2holder_core::CraftCostEstimate {
        chaos,
        unpriced_actions,
    })
}

// MARK: - Live search

#[tauri::command(async)]
pub fn live_search_list(backend: State<'_, Backend>) -> Vec<LiveSearchEntryView> {
    backend.live_snapshot()
}

#[tauri::command(async)]
pub fn live_search_add_trade(
    config: TradeSearchConfig,
    app: AppHandle,
    backend: State<'_, Backend>,
) {
    backend
        .live_searches
        .add(convert::app_trade_search_config(config));
    crate::emit_live_snapshot(&app);
    let _ = app.emit(
        "app:navigate",
        crate::models::NavigatePayload {
            tab: "liveSearch".to_string(),
        },
    );
}

#[tauri::command(async)]
pub fn live_search_add_item(
    item: poe2holder_core::ParsedItem,
    selected_mod_indices: Vec<usize>,
    base_stats: BaseStatFilters,
    league: String,
    app: AppHandle,
    backend: State<'_, Backend>,
) {
    let config = ItemSearchConfig {
        item,
        selected_mod_indices: selected_mod_indices.into_iter().collect(),
        base_stats: convert::base_stat_filters(base_stats),
        league,
    };
    backend.live_searches.add_item(config, None, None);
    crate::emit_live_snapshot(&app);
    let _ = app.emit(
        "app:navigate",
        crate::models::NavigatePayload {
            tab: "liveSearch".to_string(),
        },
    );
}

#[tauri::command(async)]
pub fn live_search_update(
    entry_id: String,
    config: LiveSearchConfig,
    app: AppHandle,
    backend: State<'_, Backend>,
) {
    if let Ok(id) = Uuid::parse_str(&entry_id) {
        backend
            .live_searches
            .update(id, convert::app_live_search_config(config));
        crate::emit_live_snapshot(&app);
    }
}

#[tauri::command(async)]
pub fn live_search_remove(entry_id: String, app: AppHandle, backend: State<'_, Backend>) {
    if let Ok(id) = Uuid::parse_str(&entry_id) {
        backend.live_searches.remove(id);
        crate::emit_live_snapshot(&app);
    }
}

#[tauri::command(async)]
pub fn live_search_clear(app: AppHandle, backend: State<'_, Backend>) {
    backend.live_searches.clear_all();
    crate::emit_live_snapshot(&app);
}

#[tauri::command(async)]
pub fn live_search_restart(entry_id: String, app: AppHandle, backend: State<'_, Backend>) {
    if let Ok(id) = Uuid::parse_str(&entry_id) {
        if let Some(entry) = backend.live_searches.entry(id) {
            backend.live_searches.restart(&entry);
            crate::emit_live_snapshot(&app);
        }
    }
}

#[tauri::command(async)]
pub fn live_search_import_config(
    entry_id: String,
    backend: State<'_, Backend>,
) -> Result<TradeTabQuery, String> {
    let id = Uuid::parse_str(&entry_id).map_err(|_| "Unknown live search entry.".to_string())?;
    let entry = backend
        .live_searches
        .entry(id)
        .ok_or_else(|| "Unknown live search entry.".to_string())?;
    let config = backend.live_searches.make_trade_import_config(&entry)?;
    let groups = backend
        .trade
        .get_filter_groups()
        .map_err(|error| error.to_string())?;
    let query = config.build_query(&groups, None, None);
    convert::trade_tab_query_from_app(&query)
}

#[tauri::command(async)]
pub fn live_search_listing_trade_url(
    entry_id: String,
    listing: FetchedListing,
    backend: State<'_, Backend>,
) -> Result<String, String> {
    let id = Uuid::parse_str(&entry_id).map_err(|_| "Unknown live search entry.".to_string())?;
    let entry = backend
        .live_searches
        .entry(id)
        .ok_or_else(|| "Unknown live search entry.".to_string())?;
    let listing = convert::app_fetched_listing(listing);
    backend.live_searches.listing_trade_url(&entry, &listing)
}

// MARK: - Floating panels

#[tauri::command(async)]
pub fn panel_paste(kind: String, app: AppHandle) {
    panel::paste_into_panel(&app, &kind);
}

#[tauri::command(async)]
pub fn panel_hide(app: AppHandle) {
    panel::hide_all(&app);
}

/// Optional helper (UI_PORTING_SPEC §7c): latest payload for a panel window on mount.
#[tauri::command(async)]
pub fn panel_current(kind: String, app: AppHandle) -> Option<serde_json::Value> {
    panel::current_payload(&app, &kind)
}
