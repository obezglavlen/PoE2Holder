//! Real [`Backend`] implementation over Tauri IPC (`window.__TAURI_INTERNALS__.invoke`).
//!
//! `withGlobalTauri` is off, so `window.__TAURI_INTERNALS__.invoke` is the only available
//! entry point (the canonical contract in `docs/IPC_CONTRACT.md`). It is reached through
//! `js_sys::Reflect` + `wasm_bindgen_futures::JsFuture` instead of Dioxus `eval` so no
//! `'unsafe-eval'` CSP relaxation is needed.
//!
//! Only the wasm webview can call Tauri; on non-wasm hosts (host checks/tests) every call
//! resolves to a clear error string and the app falls back to `MockBackend`.

use std::rc::Rc;

use poe2holder_api::{
    AppState, BaseStatFilters, CraftCostEstimate, CraftRecipe, DiscoveryResult, FetchedListing,
    LiveSearchConfig, LiveSearchEntryView, NavigatePayload, OpenSettingsPayload,
    PanelCheckShowPayload, PanelShowPayload, ParsedItem, Poe2ScoutCurrency, Poe2ScoutItem,
    Poe2ScoutPricePoint, PriceCheckPayload, PriceSummary, Rarity, TradeMetadata,
    TradeSearchConfig, TradeSearchResult, TradeTabQuery,
};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::backend::{Backend, BackendFuture};

#[derive(Debug, Clone, Copy, Default)]
pub struct TauriBackend;

impl TauriBackend {
    pub fn new() -> Self {
        Self
    }
}

impl Backend for TauriBackend {
    fn set_controller_bindings(&self, bindings: std::collections::BTreeMap<String, poe2holder_core::controller::ControllerBinding>) -> BackendFuture<Result<(), String>> {
        Box::pin(async move { invoke("set_controller_bindings", json!({ "bindings": bindings })).await })
    }

    fn record_controller_binding(&self, which: String) -> BackendFuture<Result<poe2holder_core::controller::ControllerBinding, String>> {
        Box::pin(async move { invoke("record_controller_binding", json!({ "which": which })).await })
    }
    fn app_state(&self) -> BackendFuture<AppState> {
        Box::pin(async {
            invoke("app_state", json!({}))
                .await
                .unwrap_or_else(|error| AppState {
                    settings_warning: Some(format!(
                        "Could not load application state: {error}. Restart the app and try again."
                    )),
                    ..AppState::default()
                })
        })
    }

    fn read_clipboard_text(&self) -> BackendFuture<Option<String>> {
        Box::pin(async {
            invoke("read_clipboard_text", json!({}))
                .await
                .unwrap_or(None)
        })
    }

    fn copy_to_clipboard(&self, text: String) -> BackendFuture<()> {
        Box::pin(async move {
            let _ = invoke::<()>("copy_to_clipboard", json!({ "text": text })).await;
        })
    }

    fn price_modifier_defaults(
        &self,
        item: ParsedItem,
    ) -> BackendFuture<poe2holder_core::PriceModifiers> {
        Box::pin(async move {
            invoke("price_modifier_defaults", json!({ "item": &item }))
                .await
                .unwrap_or_else(|_| poe2holder_core::PriceModifiers::from_item(&item))
        })
    }

    fn price_check(&self, payload: PriceCheckPayload) -> BackendFuture<Result<PriceSummary, String>> {
        Box::pin(async move { invoke("price_check", json!({ "payload": payload })).await })
    }

    fn set_league(&self, league: String) -> BackendFuture<Result<(), String>> {
        Box::pin(async move { invoke("set_league", json!({ "league": league })).await })
    }

    fn open_trade_url(&self, league: String, search_id: Option<String>) -> BackendFuture<()> {
        Box::pin(async move {
            let args = match search_id {
                Some(search_id) => json!({ "league": league, "searchId": search_id }),
                None => json!({ "league": league }),
            };
            let _ = invoke::<()>("open_trade_url", args).await;
        })
    }

    fn scout_currencies(&self, league: &str) -> BackendFuture<Vec<Poe2ScoutCurrency>> {
        let league = league.to_string();
        Box::pin(async move {
            invoke("scout_currencies", json!({ "league": league }))
                .await
                .unwrap_or_default()
        })
    }

    fn scout_price_history(
        &self,
        item: &ParsedItem,
        league: &str,
        currency: &str,
    ) -> BackendFuture<Result<Vec<Poe2ScoutPricePoint>, String>> {
        let item = item.clone();
        let league = league.to_string();
        let currency = currency.to_string();
        Box::pin(async move {
            // The command takes a Scout item id; resolve it from the league item list first.
            let items: Vec<Poe2ScoutItem> =
                invoke("scout_items", json!({ "league": league })).await?;
            let resolved = resolve_scout_item(&item, &items)
                .ok_or_else(|| "Item is not tracked by Poe2Scout.".to_string())?;
            invoke(
                "scout_price_history",
                json!({
                    "itemId": resolved.item_id,
                    "league": league,
                    "referenceCurrency": currency,
                }),
            )
            .await
        })
    }

    fn craft_recipes(&self) -> BackendFuture<Vec<CraftRecipe>> {
        Box::pin(async { invoke("craft_recipes", json!({})).await.unwrap_or_default() })
    }

    fn craft_cost(&self, recipe_id: String, league: String) -> BackendFuture<CraftCostEstimate> {
        Box::pin(async move {
            invoke(
                "craft_cost",
                json!({ "recipeId": recipe_id, "league": league }),
            )
            .await
            .unwrap_or(CraftCostEstimate {
                chaos: 0.0,
                unpriced_actions: Vec::new(),
            })
        })
    }

    fn set_auto_copy(&self, enabled: bool) -> BackendFuture<Result<(), String>> {
        Box::pin(async move { invoke("set_auto_copy", json!({ "enabled": enabled })).await })
    }

    fn set_auto_update(&self, enabled: bool) -> BackendFuture<Result<(), String>> {
        Box::pin(async move { invoke("set_auto_update", json!({ "enabled": enabled })).await })
    }

    fn check_updates(&self) -> BackendFuture<Result<Option<String>, String>> {
        Box::pin(async { invoke("check_updates", json!({})).await })
    }

    fn install_update(&self, version: String) -> BackendFuture<Result<(), String>> {
        Box::pin(async move { invoke("install_update", json!({ "version": version })).await })
    }

    fn check_accessibility(&self) -> BackendFuture<bool> {
        Box::pin(async { invoke("check_accessibility", json!({})).await.unwrap_or(false) })
    }

    fn open_accessibility_settings(&self) -> BackendFuture<()> {
        Box::pin(async {
            let _ = invoke::<()>("open_accessibility_settings", json!({})).await;
        })
    }

    fn check_input_monitoring(&self) -> BackendFuture<bool> {
        Box::pin(async { invoke("check_input_monitoring", json!({})).await.unwrap_or(false) })
    }

    fn open_input_monitoring_settings(&self) -> BackendFuture<()> {
        Box::pin(async {
            let _ = invoke::<()>("open_input_monitoring_settings", json!({})).await;
        })
    }

    fn open_external(&self, url: String) -> BackendFuture<()> {
        Box::pin(async move {
            let _ = invoke::<()>("open_external", json!({ "url": url })).await;
        })
    }

    fn pick_folder(&self) -> BackendFuture<Option<String>> {
        Box::pin(async { invoke("pick_folder", json!({})).await.unwrap_or(None) })
    }

    fn rescan_games(&self) -> BackendFuture<Vec<DiscoveryResult>> {
        Box::pin(async { invoke("rescan_games", json!({})).await.unwrap_or_default() })
    }

    fn validate_game_path(&self, path: String) -> BackendFuture<Option<DiscoveryResult>> {
        Box::pin(async move {
            invoke("validate_game_path", json!({ "path": path }))
                .await
                .unwrap_or(None)
        })
    }

    fn save_game_discovery(&self, discovery: DiscoveryResult) -> BackendFuture<Result<(), String>> {
        Box::pin(
            async move { invoke("save_game_discovery", json!({ "discovery": discovery })).await },
        )
    }

    fn complete_onboarding(&self, discovery: DiscoveryResult) -> BackendFuture<Result<(), String>> {
        Box::pin(
            async move { invoke("complete_onboarding", json!({ "discovery": discovery })).await },
        )
    }

    fn clear_game_path(&self) -> BackendFuture<Result<(), String>> {
        Box::pin(async { invoke("clear_game_path", json!({})).await })
    }

    fn has_poesessid(&self) -> BackendFuture<bool> {
        Box::pin(async { invoke("has_poesessid", json!({})).await.unwrap_or(false) })
    }

    fn save_poesessid(&self, value: String) -> BackendFuture<Result<(), String>> {
        Box::pin(async move { invoke("save_poesessid", json!({ "value": value })).await })
    }

    fn clear_poesessid(&self) -> BackendFuture<Result<(), String>> {
        // Contract lists `{ value }` but the shell command takes no args; send none.
        Box::pin(async move { invoke("clear_poesessid", json!({})).await })
    }

    fn set_hotkey(
        &self,
        which: String,
        key: String,
        modifiers: i64,
    ) -> BackendFuture<Result<(), String>> {
        Box::pin(async move {
            invoke(
                "set_hotkey",
                json!({ "which": which, "key": key, "modifiers": modifiers }),
            )
            .await
        })
    }

    fn cache_size_bytes(&self) -> BackendFuture<u64> {
        Box::pin(async { invoke("cache_size_bytes", json!({})).await.unwrap_or(0) })
    }

    fn clear_cache(&self) -> BackendFuture<()> {
        Box::pin(async {
            let _ = invoke::<()>("clear_cache", json!({})).await;
        })
    }

    fn read_log(&self) -> BackendFuture<String> {
        Box::pin(async { invoke("read_log", json!({})).await.unwrap_or_default() })
    }

    fn clear_log(&self) -> BackendFuture<()> {
        Box::pin(async {
            let _ = invoke::<()>("clear_log", json!({})).await;
        })
    }

    fn trade_metadata(&self) -> BackendFuture<Result<TradeMetadata, String>> {
        Box::pin(async { invoke("trade_metadata", json!({})).await })
    }

    fn trade_search(
        &self,
        league: String,
        query: TradeTabQuery,
    ) -> BackendFuture<Result<TradeSearchResult, String>> {
        Box::pin(async move {
            invoke("trade_search", json!({ "league": league, "query": query })).await
        })
    }

    fn trade_fetch(
        &self,
        ids: Vec<String>,
        search_id: String,
    ) -> BackendFuture<Result<Vec<FetchedListing>, String>> {
        Box::pin(async move {
            invoke(
                "trade_fetch",
                json!({ "ids": ids, "searchId": search_id }),
            )
            .await
        })
    }

    fn listing_trade_url(
        &self,
        config: TradeSearchConfig,
        listing: FetchedListing,
    ) -> BackendFuture<Result<String, String>> {
        Box::pin(async move {
            invoke(
                "listing_trade_url",
                json!({ "config": config, "listing": listing }),
            )
            .await
        })
    }

    fn live_search_list(&self) -> BackendFuture<Vec<LiveSearchEntryView>> {
        Box::pin(async {
            invoke("live_search_list", json!({}))
                .await
                .unwrap_or_default()
        })
    }

    fn live_search_add_trade(&self, config: TradeSearchConfig) -> BackendFuture<()> {
        Box::pin(async move {
            let _ = invoke::<()>("live_search_add_trade", json!({ "config": config })).await;
        })
    }

    fn live_search_add_item(
        &self,
        item: ParsedItem,
        selected_mod_indices: Vec<usize>,
        base_stats: BaseStatFilters,
        league: String,
    ) -> BackendFuture<()> {
        Box::pin(async move {
            let _ = invoke::<()>(
                "live_search_add_item",
                json!({
                    "item": item,
                    "selectedModIndices": selected_mod_indices,
                    "baseStats": base_stats,
                    "league": league,
                }),
            )
            .await;
        })
    }

    fn live_search_update(&self, entry_id: String, config: LiveSearchConfig) -> BackendFuture<()> {
        Box::pin(async move {
            let _ = invoke::<()>(
                "live_search_update",
                json!({ "entryId": entry_id, "config": config }),
            )
            .await;
        })
    }

    fn live_search_remove(&self, entry_id: String) -> BackendFuture<()> {
        Box::pin(async move {
            let _ = invoke::<()>("live_search_remove", json!({ "entryId": entry_id })).await;
        })
    }

    fn live_search_clear(&self) -> BackendFuture<()> {
        Box::pin(async {
            let _ = invoke::<()>("live_search_clear", json!({})).await;
        })
    }

    fn live_search_restart(&self, entry_id: String) -> BackendFuture<()> {
        Box::pin(async move {
            let _ = invoke::<()>("live_search_restart", json!({ "entryId": entry_id })).await;
        })
    }

    fn live_search_import_config(
        &self,
        entry_id: String,
    ) -> BackendFuture<Result<TradeTabQuery, String>> {
        Box::pin(async move {
            invoke("live_search_import_config", json!({ "entryId": entry_id })).await
        })
    }

    fn live_search_listing_trade_url(
        &self,
        entry_id: String,
        listing: FetchedListing,
    ) -> BackendFuture<Result<String, String>> {
        Box::pin(async move {
            invoke(
                "live_search_listing_trade_url",
                json!({ "entryId": entry_id, "listing": listing }),
            )
            .await
        })
    }

    fn subscribe_live_snapshots(&self, callback: Rc<dyn Fn(Vec<LiveSearchEntryView>)>) {
        listen_event("live_search:snapshot", callback);
    }

    fn panel_paste(&self, kind: String) -> BackendFuture<()> {
        Box::pin(async move {
            let _ = invoke::<()>("panel_paste", json!({ "kind": kind })).await;
        })
    }

    fn panel_hide(&self) -> BackendFuture<()> {
        Box::pin(async {
            let _ = invoke::<()>("panel_hide", json!({})).await;
        })
    }

    fn panel_current(&self, kind: String) -> BackendFuture<Option<serde_json::Value>> {
        Box::pin(async move {
            invoke("panel_current", json!({ "kind": kind }))
                .await
                .unwrap_or(None)
        })
    }

    fn subscribe_navigate(&self, callback: Rc<dyn Fn(String)>) {
        listen_event::<NavigatePayload>(
            "app:navigate",
            Rc::new(move |payload| callback(payload.tab)),
        );
    }

    fn subscribe_open_settings(&self, callback: Rc<dyn Fn(String)>) {
        listen_event::<OpenSettingsPayload>(
            "app:open-settings",
            Rc::new(move |payload| callback(payload.section)),
        );
    }

    fn subscribe_panel_show(&self, callback: Rc<dyn Fn(PanelShowPayload)>) {
        listen_event("panel:show", callback);
    }

    fn subscribe_panel_check_show(&self, callback: Rc<dyn Fn(PanelCheckShowPayload)>) {
        listen_event("panel:check-show", callback);
    }
}

/// Subscribes to a Tauri event (`plugin:event|listen`) and deserialises each payload into `T`.
/// The closure is kept for the app lifetime (windows are never reloaded).
fn listen_event<T: DeserializeOwned + 'static>(event: &str, callback: Rc<dyn Fn(T)>) {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::prelude::Closure;
        use wasm_bindgen::{JsCast, JsValue};
        let global = js_sys::global();
        let Ok(internals) =
            js_sys::Reflect::get(&global, &JsValue::from_str("__TAURI_INTERNALS__"))
        else {
            return;
        };
        let invoke_fn = js_sys::Reflect::get(&internals, &JsValue::from_str("invoke"))
            .ok()
            .and_then(|value| value.dyn_into::<js_sys::Function>().ok());
        let transform =
            js_sys::Reflect::get(&internals, &JsValue::from_str("transformCallback"))
                .ok()
                .and_then(|value| value.dyn_into::<js_sys::Function>().ok());
        let (Some(invoke_fn), Some(transform)) = (invoke_fn, transform) else {
            return;
        };
        // Tauri event payloads are `{ event, id, payload }`.
        let handler = Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
            let payload =
                js_sys::Reflect::get(&event, &JsValue::from_str("payload")).unwrap_or(event);
            if let Ok(parsed) = serde_wasm_bindgen::from_value::<T>(payload) {
                callback(parsed);
            }
        });
        let Ok(handler_id) = transform.call2(&internals, handler.as_ref(), &JsValue::FALSE)
        else {
            return;
        };
        let args = js_sys::Object::new();
        let _ = js_sys::Reflect::set(
            &args,
            &JsValue::from_str("event"),
            &JsValue::from_str(event),
        );
        let target = js_sys::Object::new();
        let _ = js_sys::Reflect::set(
            &target,
            &JsValue::from_str("kind"),
            &JsValue::from_str("Any"),
        );
        let _ = js_sys::Reflect::set(&args, &JsValue::from_str("target"), &target);
        let _ = js_sys::Reflect::set(&args, &JsValue::from_str("handler"), &handler_id);
        // The subscribers stay mounted for the app lifetime, so the closure is kept on purpose.
        handler.forget();
        let _ = invoke_fn.call2(&internals, &JsValue::from_str("plugin:event|listen"), &args);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (event, callback);
    }
}

/// Resolve a parsed item to a Poe2Scout tracked item (uniques and currency only).
fn resolve_scout_item<'a>(item: &ParsedItem, items: &'a [Poe2ScoutItem]) -> Option<&'a Poe2ScoutItem> {
    fn lower(value: Option<&str>) -> String {
        value.unwrap_or("").trim().to_lowercase()
    }
    match item.rarity {
        Rarity::Currency => {
            let names: Vec<String> = [Some(item.name.as_str()), Some(item.base_type.as_str())]
                .into_iter()
                .map(lower)
                .filter(|name| !name.is_empty())
                .collect();
            if names.is_empty() {
                return None;
            }
            if let Some(exact) = items.iter().find(|candidate| {
                let text = lower(candidate.text.as_deref());
                !text.is_empty() && names.contains(&text)
            }) {
                return Some(exact);
            }
            items.iter().find(|candidate| {
                let fields: Vec<String> = [
                    candidate.text.as_deref(),
                    candidate.name.as_deref(),
                    candidate.r#type.as_deref(),
                    candidate.api_id.as_deref(),
                ]
                .into_iter()
                .map(lower)
                .filter(|field| !field.is_empty())
                .collect();
                names.iter().any(|name| {
                    let stripped_name = name.strip_suffix(" orb").unwrap_or(name);
                    fields.iter().any(|field| {
                        let stripped_field = field.strip_suffix(" orb").unwrap_or(field);
                        name == field
                            || stripped_name == field
                            || name == stripped_field
                            || stripped_name == stripped_field
                    })
                })
            })
        }
        Rarity::Unique => {
            let name = lower(Some(&item.name));
            let base = lower(Some(&item.base_type));
            if name.is_empty() {
                return None;
            }
            if !base.is_empty() {
                if let Some(exact) = items
                    .iter()
                    .find(|item| lower(item.name.as_deref()) == name && lower(item.r#type.as_deref()) == base)
                {
                    return Some(exact);
                }
            }
            if let Some(by_name) = items.iter().find(|item| lower(item.name.as_deref()) == name) {
                return Some(by_name);
            }
            let full_text = if base.is_empty() {
                name
            } else {
                format!("{name} {base}")
            };
            items
                .iter()
                .find(|item| lower(item.text.as_deref()) == full_text)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scout_item(item_id: i64, name: &str, r#type: &str, text: &str) -> Poe2ScoutItem {
        Poe2ScoutItem {
            item_id,
            category_api_id: None,
            text: Some(text.to_string()),
            name: Some(name.to_string()),
            r#type: Some(r#type.to_string()),
            api_id: None,
            current_price: None,
            icon_url: None,
        }
    }

    #[test]
    fn resolves_unique_and_currency_scout_items() {
        let items = vec![
            scout_item(1, "Divine Orb", "Currency", "Divine Orb"),
            scout_item(2, "Astramentis", "Stellar Amulet", "Astramentis Stellar Amulet"),
        ];
        let unique = ParsedItem::new(Rarity::Unique, "Astramentis", "Stellar Amulet");
        assert_eq!(resolve_scout_item(&unique, &items).unwrap().item_id, 2);

        let mut currency = ParsedItem::new(Rarity::Currency, "Divine Orb", "Divine Orb");
        currency.name.clear();
        assert_eq!(resolve_scout_item(&currency, &items).unwrap().item_id, 1);

        let rare = ParsedItem::new(Rarity::Rare, "Doom Fang", "Vaal Blade");
        assert!(resolve_scout_item(&rare, &items).is_none());
    }
}

#[cfg(target_arch = "wasm32")]
async fn invoke<T: DeserializeOwned>(command: &str, args: Value) -> Result<T, String> {
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;

    fn js_error(error: JsValue) -> String {
        error
            .as_string()
            .unwrap_or_else(|| format!("{error:?}"))
    }

    let global = js_sys::global();
    let internals = js_sys::Reflect::get(&global, &JsValue::from_str("__TAURI_INTERNALS__"))
        .map_err(|_| "Tauri IPC is unavailable.".to_string())?;
    let invoke_fn = js_sys::Reflect::get(&internals, &JsValue::from_str("invoke"))
        .ok()
        .and_then(|value| value.dyn_into::<js_sys::Function>().ok())
        .ok_or_else(|| "Tauri IPC is unavailable.".to_string())?;
    use serde::Serialize;
    let js_args = args
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|error| error.to_string())?;
    let promise = invoke_fn
        .call2(&internals, &JsValue::from_str(command), &js_args)
        .map_err(js_error)?
        .dyn_into::<js_sys::Promise>()
        .map_err(|_| "Tauri IPC did not return a promise.".to_string())?;
    let value = JsFuture::from(promise).await.map_err(js_error)?;
    serde_wasm_bindgen::from_value(value).map_err(|error| error.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
async fn invoke<T: DeserializeOwned>(command: &str, _args: Value) -> Result<T, String> {
    Err(format!(
        "Tauri IPC command `{command}` is only available inside the Tauri webview."
    ))
}
