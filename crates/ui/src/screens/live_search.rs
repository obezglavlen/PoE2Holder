//! Live Search tab (port of `UI/LiveSearchView.swift`): persistent live entries, snapshot
//! updates, per-kind edit sheets (520px trade / 400px item), import to Trade and Clear confirm.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::prelude::*;
use poe2holder_core::StatEntry;

use crate::backend::{
    BaseStatFilters, BackendHandle, FetchedListing, ItemSearchConfig, ItemTypeGroup,
    LiveSearchConfig, LiveSearchEntryView, TradeFilterGroupDef, TradeFilterInputState,
    TradeSearchConfig, TradeStatRow,
};
use crate::commerce::TradeListingCard;
use crate::controls::{ButtonKind, PoButton, PoModal, PoSelect};
use crate::icons::{Icon, Icons};
use crate::item_card::{ItemCard, ItemCardData};
use crate::item_kit::{
    requires_mod_selection, BaseStatFiltersExt, BaseStatsCard, BaseStatsEditorView,
    HighlightedModText, ModsListView, ModsReadOnlyView, PoEmptyState, PoErrorBanner,
};
use crate::primitives::PoActivity;
use crate::primitives::{PoDiamond, SectionRule};
use crate::screens::trade::{TradeImport, SELECTED_TAB, TRADE_IMPORT};
use crate::trade_query_editor::{
    base_stat_filters_to_rows, editable_base_stat_indices, new_stat_row, range_summary,
    resolve_edited_trade_name, trade_status_options, trade_status_title, EditedTradeNameResult,
    LiveSearchConfigExt, TradeFilterPanel, TradeNamePanel, TradeSearchConfigExt, TradeStatsPanel,
};

static NEXT_SHEET: AtomicU64 = AtomicU64::new(1);

// MARK: - Status mapping

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveSearchStatus {
    /// Preparing (re-running search) or connecting to the live socket.
    Loading(String),
    /// Watching for new listings.
    Live(String),
    /// Idle / failed with a Retry button.
    Failure(String),
}

/// Maps a snapshot entry's status, new-result count and failure message to its status line.
pub fn live_status_display(
    status: &str,
    new_results: usize,
    failed_message: Option<&str>,
) -> LiveSearchStatus {
    if status == "preparing" {
        return LiveSearchStatus::Loading("Preparing live search...".to_string());
    }
    if status == "failed" {
        return LiveSearchStatus::Failure(
            failed_message.unwrap_or("Live search failed").to_string(),
        );
    }
    if let Some(message) = failed_message {
        return LiveSearchStatus::Failure(message.to_string());
    }
    match status {
        "idle" => LiveSearchStatus::Failure("Not watching".to_string()),
        "connecting" => LiveSearchStatus::Loading("Connecting to live search...".to_string()),
        "live" => LiveSearchStatus::Live(if new_results == 0 {
            "Live — watching for new listings".to_string()
        } else {
            format!("Live — {new_results} new listing(s)")
        }),
        _ => LiveSearchStatus::Failure("Not watching".to_string()),
    }
}

// MARK: - Live Search tab

/// Live Search tab: header with Clear + confirmation, and a card per live search entry.
#[component]
pub fn LiveSearchTab(#[props(default)] backend: BackendHandle) -> Element {
    let mut entries = use_signal(Vec::<LiveSearchEntryView>::new);
    let mut showing_clear_confirm = use_signal(|| false);

    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            let backend = backend.clone();
            let callback: Rc<dyn Fn(Vec<LiveSearchEntryView>)> = Rc::new(move |list| {
                let mut entries = entries;
                entries.set(list);
            });
            backend.0.subscribe_live_snapshots(callback);
            spawn(async move {
                let list = backend.0.live_search_list().await;
                entries.set(list);
            });
        });
    }

    let current_entries = entries();
    let count = current_entries.len();
    let backend_clear = backend.clone();
    let on_confirm_clear = move |_| {
        showing_clear_confirm.set(false);
        let backend = backend_clear.clone();
        spawn(async move {
            backend.0.live_search_clear().await;
        });
    };
    let on_cancel_clear = move |_| showing_clear_confirm.set(false);

    let cards: Vec<Element> = current_entries
        .iter()
        .map(|entry| {
            rsx! {
                LiveSearchEntryCard {
                    key: "{entry.id}",
                    entry: entry.clone(),
                    backend: backend.clone(),
                    entries,
                }
            }
        })
        .collect();

    rsx! {
        div { class: "screen live-search",
            div { class: "live-search__header",
                SectionRule { title: format!("Live Searches ({count})") }
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
                    disabled: count == 0,
                    onclick: move |_| showing_clear_confirm.set(true),
                    "Clear"
                }
            }
            if current_entries.is_empty() {
                PoEmptyState {
                    message: "No live searches yet".to_string(),
                    hint: "Run a search in Price Check or the Trade tab and press Live Search.".to_string(),
                    class: "live-search__empty".to_string(),
                }
            } else {
                for card in cards {
                    {card}
                }
            }
        }
        PoModal {
            open: showing_clear_confirm(),
            title: format!("Clear {count} saved live searches?"),
            confirm_label: "Clear".to_string(),
            destructive: true,
            onconfirm: on_confirm_clear,
            oncancel: on_cancel_clear,
        }
    }
}

// MARK: - Entry card

#[allow(clippy::too_many_arguments)]
fn open_live_listing_trade(
    backend: BackendHandle,
    entries: Signal<Vec<LiveSearchEntryView>>,
    entry_id: String,
    entry_config: LiveSearchConfig,
    listing: FetchedListing,
    mut trade_request_token: Signal<u64>,
    mut opening_trade_listing_id: Signal<Option<String>>,
    mut trade_error: Signal<Option<String>>,
) {
    let token = *trade_request_token.peek() + 1;
    trade_request_token.set(token);
    opening_trade_listing_id.set(Some(listing.id.clone()));
    trade_error.set(None);
    spawn(async move {
        let result = backend
            .0
            .live_search_listing_trade_url(entry_id.clone(), listing)
            .await;
        let still_valid = entries
            .peek()
            .iter()
            .any(|entry| entry.id == entry_id && entry.config == entry_config);
        if token != *trade_request_token.peek() || !still_valid {
            return;
        }
        opening_trade_listing_id.set(None);
        match result {
            Ok(url) => {
                backend.0.open_external(url).await;
            }
            Err(message) => trade_error.set(Some(message)),
        }
    });
}

#[component]
fn LiveSearchEntryCard(
    entry: LiveSearchEntryView,
    backend: BackendHandle,
    entries: Signal<Vec<LiveSearchEntryView>>,
) -> Element {
    let mut showing_edit = use_signal(|| false);
    let mut is_importing = use_signal(|| false);
    let mut import_error = use_signal(|| None::<String>);
    let opening_trade_listing_id = use_signal(|| None::<String>);
    let trade_error = use_signal(|| None::<String>);
    let trade_request_token = use_signal(|| 0u64);

    let can_edit = match &entry.config {
        LiveSearchConfig::Trade(_) => true,
        LiveSearchConfig::Item(config) => {
            requires_mod_selection(&config.item) && !config.item.all_mods().is_empty()
        }
    };

    let entry_id = entry.id.clone();
    let backend_remove = backend.clone();
    let on_remove = move |_| {
        let backend = backend_remove.clone();
        let entry_id = entry_id.clone();
        spawn(async move {
            backend.0.live_search_remove(entry_id).await;
        });
    };

    let entry_for_import = entry.clone();
    let backend_import = backend.clone();
    let on_import = move |_| match entry_for_import.config.clone() {
        LiveSearchConfig::Trade(config) => {
            let mut import = TRADE_IMPORT.signal();
            import.set(Some(TradeImport::Config(config)));
            let mut tab = SELECTED_TAB.signal();
            tab.set("trade".to_string());
        }
        LiveSearchConfig::Item(_) => {
            if *is_importing.peek() {
                return;
            }
            is_importing.set(true);
            import_error.set(None);
            let entry_id = entry_for_import.id.clone();
            let backend = backend_import.clone();
            spawn(async move {
                let result = backend.0.live_search_import_config(entry_id.clone()).await;
                let current = entries
                    .peek()
                    .iter()
                    .find(|entry| entry.id == entry_id)
                    .cloned();
                let Some(current) = current else {
                    return;
                };
                is_importing.set(false);
                match result {
                    Ok(query) => {
                        let mut import = TRADE_IMPORT.signal();
                        import.set(Some(TradeImport::Query {
                            league: current.config.league().to_string(),
                            query,
                        }));
                        let mut tab = SELECTED_TAB.signal();
                        tab.set("trade".to_string());
                    }
                    Err(message) => import_error.set(Some(message)),
                }
            });
        }
    };

    let entry_for_restart = entry.id.clone();
    let backend_restart = backend.clone();
    let on_retry = move |_| {
        let backend = backend_restart.clone();
        let entry_id = entry_for_restart.clone();
        spawn(async move {
            backend.0.live_search_restart(entry_id).await;
        });
    };

    let backend_copy = backend.clone();
    let on_copy_whisper = EventHandler::new(move |text: String| {
        let backend = backend_copy.clone();
        spawn(async move {
            backend.0.copy_to_clipboard(text).await;
        });
    });

    let status_display = live_status_display(
        &entry.status,
        entry.new_results.len(),
        entry.failed_message.as_deref(),
    );
    let status_content: Element = match status_display {
        LiveSearchStatus::Loading(text) => rsx! {
            div { class: "live-search__status-row live-search__status-row--muted", role: "status", "aria-live": "polite",
                PoActivity {}
                span { "{text}" }
            }
        },
        LiveSearchStatus::Live(text) => rsx! {
            div { class: "live-search__status-row live-search__status-row--success", role: "status", "aria-live": "polite",
                span { class: "live-search__status-dot" }
                span { "{text}" }
            }
        },
        LiveSearchStatus::Failure(message) => rsx! {
            div { class: "live-search__failure", role: "status", "aria-live": "polite",
                span { class: "live-search__failure-text", "{message}" }
                PoButton {
                    kind: ButtonKind::Secondary,
                    compact: true,
                    onclick: on_retry,
                    "Retry"
                }
            }
        },
    };

    let modifier_block: Element = match &entry.config {
        LiveSearchConfig::Trade(config) => {
            let rows = config.modifier_rows();
            let count = rows.len();
            let header = rsx! {
                div { class: "live-search__modifier-header",
                    SectionRule { title: "Modifiers" }
                    span { class: "live-search__modifier-count", "{count}" }
                }
            };
            if rows.is_empty() {
                rsx! {
                    div { class: "live-search__modifiers",
                        {header}
                        span { class: "live-search__muted", "No modifier filters" }
                    }
                }
            } else {
                let row_nodes: Vec<Element> = rows
                    .iter()
                    .map(|row| {
                        let Some(stat) = row.stat.as_ref() else {
                            return rsx! {};
                        };
                        let range = range_summary(&row.min, &row.max);
                        let range = (range != "any").then_some(range);
                        rsx! {
                            div { key: "{row.id}", class: "live-mod-row",
                                PoDiamond {
                                    size: 5.0,
                                    filled: false,
                                    stroke: 2.0,
                                    class: "live-mod-row__bullet".to_string(),
                                    color: "var(--text-faint)".to_string(),
                                }
                                div { class: "live-mod-row__text",
                                    HighlightedModText { text: stat.text.clone() }
                                }
                                if let Some(range) = range {
                                    span { class: "live-mod-row__range", "{range}" }
                                }
                            }
                        }
                    })
                    .collect();
                rsx! {
                    div { class: "live-search__modifiers",
                        {header}
                        div { class: "po-well live-search__modifier-well",
                            for node in row_nodes {
                                {node}
                            }
                        }
                    }
                }
            }
        }
        LiveSearchConfig::Item(config) => {
            if !requires_mod_selection(&config.item) {
                rsx! {
                    div { class: "live-search__modifiers",
                        div { class: "live-search__modifier-header",
                            SectionRule { title: "Modifiers" }
                        }
                        span { class: "live-search__muted", "Exact match — modifiers are not filtered" }
                    }
                }
            } else if config
                .item
                .typed_mods()
                .iter()
                .enumerate()
                .any(|(index, _)| config.selected_mod_indices.contains(&index))
            {
                let mut selected: Vec<usize> =
                    config.selected_mod_indices.iter().copied().collect();
                selected.sort_unstable();
                rsx! {
                    ModsReadOnlyView {
                        item: config.item.clone(),
                        selected_indices: Some(selected),
                    }
                }
            } else {
                rsx! {
                    div { class: "live-search__modifiers",
                        div { class: "live-search__modifier-header",
                            SectionRule { title: "Modifiers" }
                        }
                        span { class: "live-search__muted", "No modifier filters" }
                    }
                }
            }
        }
    };

    let base_rows = entry.config.base_stat_rows();
    let base_stats: Element = if base_rows.is_empty() {
        rsx! {}
    } else {
        let rows: Vec<(String, String)> = base_rows
            .into_iter()
            .map(|row| (row.label, row.range))
            .collect();
        rsx! { BaseStatsCard { rows } }
    };

    let live_results: Element = if entry.new_results.is_empty() {
        rsx! {}
    } else {
        let live_count = entry.new_results.len();
        let busy = opening_trade_listing_id().is_some();
        let cards: Vec<Element> = entry
            .new_results
            .iter()
            .enumerate()
            .map(|(index, result)| {
                let key = format!("{index}-{}", result.listing.id);
                let listing = result.listing.clone();
                let backend_open = backend.clone();
                let entry_id = entry.id.clone();
                let entry_config = entry.config.clone();
                let listing_for_click = listing.clone();
                let on_open = EventHandler::new(move |_: ()| {
                    open_live_listing_trade(
                        backend_open.clone(),
                        entries,
                        entry_id.clone(),
                        entry_config.clone(),
                        listing_for_click.clone(),
                        trade_request_token,
                        opening_trade_listing_id,
                        trade_error,
                    );
                });
                rsx! {
                    TradeListingCard {
                        key: "{key}",
                        listing,
                        on_open_trade: Some(on_open),
                        trade_busy: busy,
                        on_copy_whisper: Some(on_copy_whisper),
                    }
                }
            })
            .collect();
        rsx! {
            SectionRule { title: format!("New Listings ({live_count})") }
            div { class: "live-search__listings",
                for card in cards {
                    {card}
                }
            }
        }
    };

    let edit_sheet: Element = if showing_edit() {
        match &entry.config {
            LiveSearchConfig::Trade(config) => rsx! {
                LiveSearchEditView {
                    entry: entry.clone(),
                    config: config.clone(),
                    backend: backend.clone(),
                    on_close: move |_| showing_edit.set(false),
                }
            },
            LiveSearchConfig::Item(config) => rsx! {
                LiveSearchItemEditView {
                    entry: entry.clone(),
                    config: config.clone(),
                    backend: backend.clone(),
                    on_close: move |_| showing_edit.set(false),
                }
            },
        }
    } else {
        rsx! {}
    };

    let mut card_data = ItemCardData::from_parsed(&entry.config.display_item());
    card_data.mods.clear();
    rsx! {
        div { class: "po-panel live-search__card",
            ItemCard {
                data: card_data,
                compact: true,
            }
            div { class: "live-search__actions",
                if can_edit {
                    PoButton {
                        kind: ButtonKind::Secondary,
                        compact: true,
                        onclick: move |_| showing_edit.set(true),
                        "Edit"
                    }
                }
                PoButton {
                    kind: ButtonKind::Secondary,
                    compact: true,
                    disabled: is_importing(),
                    onclick: on_import,
                    if is_importing() { "Importing..." } else { "Import to Trade" }
                }
                span { class: "live-search__spacer" }
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
                    aria_label: Some("Remove live search".to_string()),
                    onclick: on_remove,
                    Icon { name: Icons::Xmark, size: 10 }
                }
            }
            if let Some(message) = import_error() {
                span { class: "live-search__error", "{message}" }
            }
            div { class: "live-search__status-line",
                div { class: "live-search__status", {status_content} }
                span { class: "live-search__league", "{entry.config.league()}" }
            }
            if let Some(message) = trade_error() {
                span { class: "live-search__error", "{message}" }
            }
            {modifier_block}
            {base_stats}
            {live_results}
        }
        {edit_sheet}
    }
}

// MARK: - Sheet shell (in-window modal; scrim does not dismiss)

#[component]
fn PoSheet(
    class: String,
    title: String,
    subtitle: String,
    on_close: EventHandler<()>,
    children: Element,
) -> Element {
    let id = use_hook(|| format!("po-sheet-{}", NEXT_SHEET.fetch_add(1, Ordering::Relaxed)));
    let title_id = format!("{id}-title");
    let target = id.clone();
    use_effect(move || {
        let target = target.clone();
        spawn(async move {
            let js = format!(
                r#"const dlg = document.getElementById("{target}");
const prev = document.activeElement;
if (dlg) {{
  const sel = 'button:not([disabled]), [href], input, select, textarea, [tabindex]:not([tabindex="-1"])';
  const first = dlg.querySelector(sel) || dlg;
  try {{ first.focus(); }} catch (e) {{}}
  dlg.addEventListener('keydown', (e) => {{
    if (e.key === 'Escape') {{ e.preventDefault(); e.stopPropagation(); dioxus.send('cancel'); return; }}
    if (e.key !== 'Tab') return;
    const f = Array.from(dlg.querySelectorAll(sel));
    if (!f.length) {{ e.preventDefault(); return; }}
    const a = f[0], z = f[f.length - 1];
    if (e.shiftKey && (document.activeElement === a || !dlg.contains(document.activeElement))) {{ e.preventDefault(); z.focus(); }}
    else if (!e.shiftKey && document.activeElement === z) {{ e.preventDefault(); a.focus(); }}
  }});
  const obs = new MutationObserver(() => {{
    if (!dlg.isConnected) {{
      obs.disconnect();
      if (prev && prev.focus) {{ try {{ prev.focus(); }} catch (e) {{}} }}
    }}
  }});
  obs.observe(document.body, {{ childList: true, subtree: true }});
}}
for (;;) {{
  try {{
    const m = await dioxus.recv();
    if (m === 'cancel') {{ dioxus.send('closed'); break; }}
  }} catch (e) {{ break; }}
}}"#
            );
            let mut eval = document::eval(&js);
            loop {
                match eval.recv::<String>().await {
                    Ok(msg) if msg == "cancel" => {
                        on_close.call(());
                        break;
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        });
    });
    rsx! {
        div { class: "po-sheet-backdrop",
            div {
                id: "{id}",
                class: "po-sheet {class}",
                role: "dialog",
                "aria-modal": "true",
                "aria-labelledby": "{title_id}",
                tabindex: "-1",
                div { class: "po-sheet__header",
                    span { id: "{title_id}", class: "po-sheet__title", "{title}" }
                    span { class: "po-sheet__subtitle", "{subtitle}" }
                }
                {children}
            }
        }
    }
}

// MARK: - Edit trade search (520pt sheet)

#[allow(clippy::too_many_arguments)]
fn fetch_edit_metadata(
    backend: BackendHandle,
    mut filter_groups: Signal<Vec<TradeFilterGroupDef>>,
    mut stats: Signal<Vec<StatEntry>>,
    mut item_groups: Signal<Vec<ItemTypeGroup>>,
    mut has_loaded: Signal<bool>,
    mut is_loading: Signal<bool>,
    mut metadata_error: Signal<Option<String>>,
) {
    if *is_loading.peek() {
        return;
    }
    is_loading.set(true);
    metadata_error.set(None);
    spawn(async move {
        let result = backend.0.trade_metadata().await;
        is_loading.set(false);
        match result {
            Ok(metadata) => {
                filter_groups.set(metadata.filter_groups);
                stats.set(metadata.stats);
                item_groups.set(metadata.item_types);
                has_loaded.set(true);
            }
            Err(message) => metadata_error.set(Some(message)),
        }
    });
}

/// Full Trade-tab-style query editor for a Trade Live Search entry (`LiveSearchEditView`).
#[component]
fn LiveSearchEditView(
    entry: LiveSearchEntryView,
    config: TradeSearchConfig,
    backend: BackendHandle,
    on_close: EventHandler<()>,
) -> Element {
    let mut status = use_signal(|| config.status.clone());
    let mut item_name = use_signal(|| config.name_input.clone());
    let mut filter_states = use_signal(|| config.filter_states.clone());
    let mut stat_rows = use_signal(|| {
        if config.stat_rows.is_empty() {
            vec![new_stat_row()]
        } else {
            config.stat_rows.clone()
        }
    });
    let mut stat_mode = use_signal(|| config.stat_mode.clone());
    let mut stat_count_min = use_signal(|| config.stat_count_min.clone());

    let filter_groups = use_signal(Vec::<TradeFilterGroupDef>::new);
    let stats = use_signal(Vec::<StatEntry>::new);
    let item_groups = use_signal(Vec::<ItemTypeGroup>::new);
    let has_loaded_metadata = use_signal(|| false);
    let is_loading_metadata = use_signal(|| false);
    let metadata_error = use_signal(|| None::<String>);
    let mut validation_error = use_signal(|| None::<String>);

    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            fetch_edit_metadata(
                backend.clone(),
                filter_groups,
                stats,
                item_groups,
                has_loaded_metadata,
                is_loading_metadata,
                metadata_error,
            );
        });
    }

    let backend_retry = backend.clone();
    let on_retry = move |_| {
        fetch_edit_metadata(
            backend_retry.clone(),
            filter_groups,
            stats,
            item_groups,
            has_loaded_metadata,
            is_loading_metadata,
            metadata_error,
        );
    };

    let on_name_input = move |value: String| {
        item_name.set(value);
        validation_error.set(None);
    };
    let on_filter_state = move |(key, new_state): (String, TradeFilterInputState)| {
        let mut map = filter_states.peek().clone();
        map.insert(key, new_state);
        filter_states.set(map);
    };
    let on_rows_change = move |rows: Vec<TradeStatRow>| stat_rows.set(rows);
    let on_mode_change = move |mode: String| stat_mode.set(mode);
    let on_count_min_change = move |value: String| stat_count_min.set(value);
    let on_status = move |next: String| status.set(next);

    let entry_id = entry.id.clone();
    let original = config.clone();
    let backend_save = backend.clone();
    let on_save = move |_| {
        let resolved = {
            let input = item_name.peek().clone();
            let groups = item_groups.peek();
            match resolve_edited_trade_name(&original, &input, &groups) {
                EditedTradeNameResult::Failure(message) => {
                    validation_error.set(Some(message));
                    return;
                }
                EditedTradeNameResult::Success(value) => value,
            }
        };
        validation_error.set(None);
        let mut updated = original.clone();
        updated.status = status.peek().clone();
        updated.name = resolved.name;
        updated.r#type = resolved.r#type;
        updated.name_input = resolved.name_input;
        updated.rarity = resolved.rarity;
        updated.filter_states = filter_states.peek().clone();
        updated.stat_rows = stat_rows
            .peek()
            .iter()
            .filter(|row| row.stat.is_some())
            .cloned()
            .collect();
        updated.stat_mode = stat_mode.peek().clone();
        updated.stat_count_min = stat_count_min.peek().clone();
        let backend = backend_save.clone();
        let entry_id = entry_id.clone();
        spawn(async move {
            backend
                .0
                .live_search_update(entry_id, LiveSearchConfig::Trade(updated))
                .await;
        });
        on_close.call(());
    };

    let groups = filter_groups();
    let status_value = status();
    let status_options = trade_status_options(&groups);
    let status_labels: Vec<String> = status_options
        .iter()
        .map(|id| trade_status_title(id, &groups))
        .collect();
    let status_display = trade_status_title(&status_value, &groups);
    let filter_states_value = filter_states();
    let filter_nodes: Vec<Element> = groups
        .iter()
        .filter(|group| group.id != "status_filters")
        .map(|group| {
            let group = group.clone();
            rsx! {
                TradeFilterPanel {
                    key: "{group.id}",
                    group,
                    filter_states: filter_states_value.clone(),
                    on_state_change: on_filter_state,
                }
            }
        })
        .collect();

    let metadata_block: Element = if is_loading_metadata() {
        rsx! {
            div { class: "trade__metadata-loading", role: "status", "aria-live": "polite",
                PoActivity {}
                span { "Loading trade filters..." }
            }
        }
    } else if let Some(message) = metadata_error() {
        rsx! {
            div { class: "trade__metadata-error",
                PoErrorBanner { message }
                PoButton {
                    kind: ButtonKind::Secondary,
                    compact: true,
                    onclick: on_retry,
                    "Retry"
                }
            }
        }
    } else {
        rsx! {}
    };

    let loaded_block: Element = if has_loaded_metadata() {
        rsx! {
            div { class: "po-sheet__topbar",
                div { class: "trade__status",
                    PoSelect {
                        options: status_options,
                        labels: status_labels,
                        display: status_display,
                        value: status_value,
                        aria_label: "Listing status".to_string(),
                        onchange: on_status,
                    }
                }
                span { class: "trade__spacer" }
            }
            TradeNamePanel { item_name: item_name(), on_input: on_name_input }
            for node in filter_nodes {
                {node}
            }
            TradeStatsPanel {
                stats: stats(),
                stat_rows: stat_rows(),
                stat_mode: stat_mode(),
                stat_count_min: stat_count_min(),
                on_rows_change,
                on_mode_change,
                on_count_min_change,
            }
        }
    } else {
        rsx! {}
    };

    rsx! {
        PoSheet {
            class: "po-sheet--trade".to_string(),
            title: "Edit Live Search".to_string(),
            subtitle: entry.config.display_title(),
            on_close,
            div { class: "po-sheet__body po-sheet__body--trade",
                {metadata_block}
                {loaded_block}
            }
            if let Some(message) = validation_error() {
                span { class: "po-sheet__error", "{message}" }
            }
            div { class: "po-sheet__footer",
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
                    onclick: move |_| on_close.call(()),
                    "Cancel"
                }
                PoButton {
                    kind: ButtonKind::Primary,
                    compact: true,
                    disabled: !has_loaded_metadata(),
                    onclick: on_save,
                    "Save"
                }
            }
        }
    }
}

// MARK: - Edit item search (400pt sheet)

/// Edit a Price Check live search's selected modifiers and base-stat ranges
/// (`LiveSearchItemEditView`).
#[component]
fn LiveSearchItemEditView(
    entry: LiveSearchEntryView,
    config: ItemSearchConfig,
    backend: BackendHandle,
    on_close: EventHandler<()>,
) -> Element {
    let initial_rows = base_stat_filters_to_rows(&config.base_stats);
    let mut selected = use_signal(|| config.selected_mod_indices.clone());
    let mut base_stat_filters = use_signal(|| initial_rows.clone());
    let base_indices = use_signal(|| editable_base_stat_indices(&config.item, &initial_rows));
    let all_mod_count = config.item.all_mods().len();

    let on_toggle = move |index: usize| {
        let mut next = selected.peek().clone();
        if !next.remove(&index) {
            next.insert(index);
        }
        selected.set(next);
    };
    let on_set_all = move |enabled: bool| {
        selected.set(if enabled {
            (0..all_mod_count).collect()
        } else {
            HashSet::new()
        });
    };
    let on_base_change = move |(index, min, max): (usize, String, String)| {
        let mut rows = base_stat_filters.peek().clone();
        if let Some(row) = rows.get_mut(index) {
            row.min = min;
            row.max = max;
        }
        base_stat_filters.set(rows);
    };

    let entry_id = entry.id.clone();
    let original = config.clone();
    let backend_save = backend.clone();
    let on_save = move |_| {
        let chosen = selected.peek().clone();
        if chosen.is_empty() {
            return;
        }
        let mut updated = original.clone();
        updated.selected_mod_indices = chosen;
        updated.base_stats = BaseStatFilters::from_rows(&base_stat_filters.peek());
        let backend = backend_save.clone();
        let entry_id = entry_id.clone();
        spawn(async move {
            backend
                .0
                .live_search_update(entry_id, LiveSearchConfig::Item(updated))
                .await;
        });
        on_close.call(());
    };

    let selection_empty = selected().is_empty();
    rsx! {
        PoSheet {
            class: "po-sheet--item".to_string(),
            title: "Edit Live Search".to_string(),
            subtitle: entry.config.display_title(),
            on_close,
            div { class: "po-sheet__body po-sheet__body--item",
                ModsListView {
                    item: config.item.clone(),
                    enabled_indices: selected(),
                    on_toggle,
                    on_set_all,
                }
                if selection_empty {
                    span { class: "po-sheet__error", "Select at least one modifier to search." }
                }
                BaseStatsEditorView {
                    filters: base_stat_filters(),
                    indices: base_indices(),
                    item: Some(config.item.clone()),
                    on_change: on_base_change,
                }
            }
            div { class: "po-sheet__footer",
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
                    onclick: move |_| on_close.call(()),
                    "Cancel"
                }
                PoButton {
                    kind: ButtonKind::Primary,
                    compact: true,
                    disabled: selection_empty,
                    onclick: on_save,
                    "Save"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_status_mapping_matches_swift_strings() {
        assert_eq!(
            live_status_display("preparing", 0, None),
            LiveSearchStatus::Loading("Preparing live search...".to_string())
        );
        assert_eq!(
            live_status_display("connecting", 0, None),
            LiveSearchStatus::Loading("Connecting to live search...".to_string())
        );
        assert_eq!(
            live_status_display("live", 0, None),
            LiveSearchStatus::Live("Live — watching for new listings".to_string())
        );
        assert_eq!(
            live_status_display("live", 1, None),
            LiveSearchStatus::Live("Live — 1 new listing(s)".to_string())
        );
        assert_eq!(
            live_status_display("live", 7, None),
            LiveSearchStatus::Live("Live — 7 new listing(s)".to_string())
        );
        assert_eq!(
            live_status_display("idle", 0, None),
            LiveSearchStatus::Failure("Not watching".to_string())
        );
        assert_eq!(
            live_status_display("failed", 0, Some("Socket closed")),
            LiveSearchStatus::Failure("Socket closed".to_string())
        );
        assert_eq!(
            live_status_display("failed", 0, None),
            LiveSearchStatus::Failure("Live search failed".to_string())
        );
        // Preparing wins over a stale failure message (Swift checks isLoading first).
        assert_eq!(
            live_status_display("preparing", 0, Some("old error")),
            LiveSearchStatus::Loading("Preparing live search...".to_string())
        );
        // An error message on a non-failed status is still shown as a failure row.
        assert_eq!(
            live_status_display("live", 3, Some("late error")),
            LiveSearchStatus::Failure("late error".to_string())
        );
    }
}
