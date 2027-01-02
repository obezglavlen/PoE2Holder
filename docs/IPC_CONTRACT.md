# PoE2 Holder — Tauri IPC Contract (canonical)

This is the authoritative command + event surface between the Dioxus UI (`crates/ui`) and the
Tauri shell (`src-tauri`). The shell is a thin layer over `poe2holder-app` / `poe2holder-core`;
the UI never touches backend services directly.

**Do not rename anything here.** A concurrent UI implementation is coded against this file.

## Conventions

- **Command names are snake_case** (exactly as listed; the Rust command function name is the JS
  invokable name). Call them with `window.__TAURI_INTERNALS__.invoke('price_check', { payload })`.
- **Command argument names are camelCase** (Tauri's default argument renaming from snake_case Rust
  parameters): e.g. Rust `search_id` is passed as `{ searchId }`, `selected_mod_indices` as
  `{ selectedModIndices }`. The table below lists the JS argument names.
- **All DTO fields and event payload fields are camelCase** (serde `rename_all = "camelCase"`),
  matching the Swift model property names.
- **`Option<T>` serialises as `null`** when empty. Optional command arguments may be omitted
  instead of `null`. `#[serde(default)]` DTO fields may be omitted when sent from JS.
- Commands marked **async** block on network/disk work off the UI thread; the result is still the
  normal promise returned by `invoke`.
- Errors are returned as `Result<T, String>` with a human-readable message (never containing a
  secret). Commands without `Result` never reject (return `null` / empty list on failure).
- Renderer must **not** use `navigator.clipboard`, `window.open`, `<a target="_blank">`, or call
  `plugin:clipboard-manager|*` / `plugin:global-shortcut|*` directly. Use the commands below.
- There is **no** `get_poesessid` command and **no** generic `fetch(url, session)` command. The
  POESESSID is write/delete only from the renderer and is read only inside the backend
  live-search start/restore path.

## Commands

### App state, settings, system

| Command | JS args | Returns | Notes |
|---|---|---|---|
| `app_state` | — | `AppState` | Snapshot for UI mount. Optional `settingsWarning` reports a settings load or recovery failure. `leagues` comes from the trade league cache or the `Standard`/`Hardcore` fallback (current league first if missing). |
| `set_league` | `{ league }` | `Result<null, string>` | Persists the league. |
| `set_auto_copy` | `{ enabled }` | `Result<null, string>` | Persists the auto-copy toggle. Rejects unsupported or unsuccessful changes. |
| `set_auto_update` | `{ enabled }` | `Result<null, string>` | Persists whether updates are checked and installed automatically at startup. |
| `check_updates` | — | `Result<string \| null, string>` | Checks the configured signed update endpoint; returns a newer version or null. Works independently of the auto-update setting. |
| `install_update` | `{ version }` | `Result<null, string>` | Rechecks that the selected version is still current, verifies its signature, installs it, and restarts. |
| `check_accessibility` | — | `bool` | macOS `AXIsProcessTrusted()`; `true` on Windows. |
| `open_accessibility_settings` | — | `null` | Opens the macOS Accessibility privacy pane (no-op elsewhere). |
| `check_input_monitoring` | — | `bool` | macOS `CGPreflightListenEventAccess()`; `true` on other platforms. |
| `open_input_monitoring_settings` | — | `null` | Opens the macOS Input Monitoring privacy pane (no-op elsewhere). |
| `open_external` | `{ url }` | `null` | Opens an **https** URL in the default browser. Non-`https://` URLs are rejected (logged, not opened). |
| `read_clipboard_text` | — | `string \| null` | Clipboard text, `null` when empty / unavailable. |
| `copy_to_clipboard` | `{ text }` | `null` | Writes text to the clipboard. |
| `pick_folder` | — | `string \| null` | Native folder picker; `null` if cancelled. |
| `rescan_games` | — | `DiscoveryResult[]` | Re-runs game install discovery. |
| `validate_game_path` | `{ path }` | `DiscoveryResult \| null` | Validates a manual path; `null` when not a PoE2 install. |
| `save_game_discovery` | `{ discovery }` | `Result<null, string>` | Persists `gamePath`/`logPath`/`prefixPath` and marks setup complete. |
| `complete_onboarding` | `{ discovery }` | `Result<null, string>` | Same persistence as `save_game_discovery` (marks setup complete). |
| `clear_game_path` | — | `Result<null, string>` | Clears game/log/prefix path and setup-complete flag. |
| `has_poesessid` | — | `bool` | Non-secret `DataStore::has_poesessid` flag (never reads the secret). |
| `save_poesessid` | `{ value }` | `Result<null, string>` | Stores the POESESSID in the OS secret store. Value-free error string. A successful secret-store change stops all live searches and updates the saved flag. A separate settings write failure reports that the account changed but the flag could not be saved. A blank value deletes the entry (and sets `hasPoesessid = false`). |
| `clear_poesessid` | — | `Result<null, string>` | Deletes the POESESSID (takes no arguments). On success/not-found stops all live searches and saves `hasPoesessid = false`. A settings write failure reports the partial update. |
| `set_hotkey` | `{ which, key, modifiers }` | `Result<null, string>` | Registers and saves one hotkey. Rejects unsupported shortcuts, conflicts and registration or save failures, keeping the previous binding. `which` ∈ `"priceCheck" \| "quickTrade" \| "itemCheck" \| "waystoneCheck"`; `key` is a single character (e.g. `"d"`); `modifiers` is the Swift `NSEvent.ModifierFlags` bitmask (option `1_048_576`, control `524_288`, command `262_144`, shift `131_072`). |
| `set_controller_bindings` | `{ bindings }` | `Result<null, string>` | Atomically saves the complete map of action names to nonempty arrays of controller input names. Rejects unknown actions and overlapping combinations, retaining the previous map. |
| `record_controller_binding` | `{ which }` | `Result<string[], string>` | Records a combination from one connected controller for up to 15 seconds and saves it for the specified action. Actions are `priceCheck`, `quickTrade`, `itemCheck`, `waystoneCheck`, and `closePanel`. Rejects conflicts without replacing the previous binding. |
| `cache_size_bytes` | — | `u64` | Total size of cache files on disk. |
| `clear_cache` | — | `null` | Deletes all cached trade/price data (keeps live searches). |
| `read_log` | — | `string` | Last 200 000 characters of `app.log` (empty string when missing). |
| `clear_log` | — | `null` | Clears `app.log` and its rotated backup. |

### Pricing, trade, Scout, craft, live search

| Command | JS args | Returns | Notes |
|---|---|---|---|
| `price_modifier_defaults` | `{ item }` | Initial `enabledIndices`, `filters`, numeric `rolls` and `ranks` in clipboard order, using cached trade stats. Each rank has a one-based `position` and a selection `weight`. |
| `price_check` | `{ payload }` | `Result<PriceSummary, string>` | `payload` = `PriceCheckPayload`. Runs `PriceEstimator::estimate_with_filters`. `selectedModIndices: null` (or omitted) means all mods. |
| `open_trade_url` | `{ league, searchId? }` | `null` | Opens `https://pathofexile2.com/trade/search/poe2/{league}[/{searchId}]` via the backend. |
| `scout_currencies` | `{ league }` | `Poe2ScoutCurrency[]` | League currency list (core fallback when the fetch fails). |
| `scout_items` | `{ league }` | `Result<Poe2ScoutItem[], string>` | Scout tracked items; rejects when the fetch fails. |
| `scout_price_history` | `{ itemId, league, referenceCurrency }` | `Result<Poe2ScoutPricePoint[], string>` | `logCount = 48`; rejects on fetch/decode error. |
| `set_history_currency` | `{ currency }` | `Result<null, string>` | Persists the reference currency apiId (default `"divine"`). |
| `trade_metadata` | — | `Result<TradeMetadata, string>` | `/data/filters`, `/data/stats`, `/data/items` (cached); rejects with a readable error. |
| `trade_search` | `{ league, query }` | `Result<TradeSearchResult, string>` | `query` is a `TradeTabQuery` (shape below); rejects on network/API error. |
| `trade_fetch` | `{ ids, searchId }` | `Result<FetchedListing[], string>` | Public fetch only (`session = None`); batches of ≤ 10 ids (trade API limit); rejects on error. |
| `listing_trade_url` | `{ config, listing }` | `Result<string, string>` | Builds the exact-search trade URL for one listing (full query + seller, status `any`). Returns the URL; pass it to `open_external` to open it. |
| `live_search_list` | — | `LiveSearchEntryView[]` | Current entries snapshot. |
| `live_search_add_trade` | `{ config }` | `null` | Adds a Trade-config entry, starts watching, emits `live_search:snapshot` and `app:navigate` (`liveSearch`). |
| `live_search_add_item` | `{ item, selectedModIndices, baseStats, league }` | `null` | Adds an Item-config entry, starts watching, emits `live_search:snapshot` and `app:navigate` (`liveSearch`). |
| `live_search_update` | `{ entryId, config }` | `null` | Replaces an entry's config (restarts it), emits snapshot. |
| `live_search_remove` | `{ entryId }` | `null` | Removes an entry, emits snapshot. |
| `live_search_clear` | — | `null` | Stops and removes all entries (deletes persisted configs), emits snapshot. |
| `live_search_restart` | `{ entryId }` | `null` | Stops the socket, re-runs the search and starts watching again. |
| `live_search_import_config` | `{ entryId }` | `Result<TradeTabQuery, string>` | Builds the full `TradeTabQuery` for an entry (for item entries, runs the price-check plan mapping first). The result can be passed straight to `trade_search`. |
| `live_search_listing_trade_url` | `{ entryId, listing }` | `Result<string, string>` | Builds the exact-search trade URL for a live listing (imports the entry config first when it is an item entry). Returns the URL. |
| `craft_recipes` | — | `CraftRecipe[]` | Bundled default recipes merged with cached user recipes (`craft:user_recipes`). |
| `craft_cost` | `{ recipeId, league }` | `CraftCostEstimate` | Prices positive-quantity steps in chaos via Poe2Scout; unknown currencies are listed in `unpricedActions`. Unknown recipe → `{ chaos: 0, unpricedActions: [] }`. |

### Floating panels

| Command | JS args | Returns | Notes |
|---|---|---|---|
| `panel_paste` | `{ kind }` | `null` | Panel Paste button. Reads and parses the **current clipboard** (no auto-copy, never needs Accessibility). `kind` ∈ `"priceCheck"` (emits `panel:show` with `autoSearch: true`) or `"item"` / `"waystone"` (emits `panel:check-show`). Empty/invalid clipboard → emits the panel payload with `error` set and `item: null`. |
| `panel_hide` | — | `null` | Hides both panel windows and resets the backed panel payloads. |
| `panel_current` | `{ kind }` | `PanelShowPayload \| PanelCheckShowPayload \| null` | *(Optional helper, UI_PORTING_SPEC §7c.)* Latest payload the backend emitted for a panel, so a freshly mounted panel window can catch up. `kind`: `"priceCheck"` / `"panel-price"` → last `panel:show` payload; `"item"` / `"waystone"` / `"panel-check"` → last `panel:check-show` payload. Cleared by `panel_hide`. |

## Events (backend → frontend)

All events are emitted with `app.emit(...)` (delivered to every window; subscribe with
`window.__TAURI_INTERNALS__.invoke('plugin:event|listen', ...)` / the Tauri JS `listen` API).

| Event | Payload | When |
|---|---|---|
| `app:open-settings` | `{ "section": string }` (`section` is `"game"`) | Tray → Settings… |
| `app:navigate` | `{ "tab": string }` (`"liveSearch"`) | Emitted after `live_search_add_trade` / `live_search_add_item` so the UI switches to the Live Search tab. |
| `panel:show` | `PanelShowPayload` | Price Check panel hotkey (ctrl+alt+d), Quick Trade panel hotkey (ctrl+alt+s), `panel_paste("priceCheck")`, or an Accessibility/parse failure from one of those. |
| `panel:check-show` | `PanelCheckShowPayload` | Item check (ctrl+alt+c) / Waystone check (ctrl+alt+w) hotkey, or `panel_paste("item" \| "waystone")`. |
| `live_search:snapshot` | `LiveSearchEntryView[]` | Whenever live-search entries/statuses/new results change (pushed after mutations and polled ~300 ms). Also call `live_search_list` on Live Search tab mount. |

`panel:show` / `panel:check-show` replace the panel's whole state (no partial updates). When
`item` is non-null and `error` is null the panel renders the item; `needsAccessibilityPermission:
true` means the panel shows the Accessibility guide instead. For `panel:show`, the panel runs
`price_check` itself when `autoSearch` is `true` (price-check hotkey / paste); `autoSearch` is
`false` for Quick Trade (just shows the item so the user can pick mods) and whenever `item` is
`null` (guide or error payloads). `panel_paste` treats any `kind` other than `"item"` /
`"waystone"` as the Price Check panel.

## DTOs

All wire DTOs below are defined **once** in `crates/api` (`poe2holder-api`), a pure-serde,
wasm-safe crate depended on by both `crates/ui` and `src-tauri`. The shell's
`src-tauri/src/convert.rs` maps them to/from `poe2holder-app` types; the UI deserialises them
directly. Core types whose JSON already matches this contract (`ParsedItem`, `Rarity`,
`HotkeySettings`, `Mod`, `ModType`, `StatEntry`, `CraftRecipe`, `CraftStep`) are reused from
`poe2holder-core`.

### `AppState`

```json
{
  "isSetupComplete": false,
  "gamePath": null,
  "logPath": null,
  "prefixPath": null,
  "league": "Standard",
  "leagues": ["Standard", "Hardcore"],
  "autoCopyEnabled": true,
  "autoCopySupported": true,
  "autoUpdateEnabled": true,
  "appVersion": "1.0.2",
  "updaterAvailable": true,
  "isWindows": false,
  "hotkeyErrors": {},
  "controllerBindings": {},
  "controllerDevices": [],
  "controllerError": null,
  "accessibilityTrusted": false,
  "hotkey": { "key": "d", "modifiers": 1572864 },
  "quickTradeHotkey": { "key": "s", "modifiers": 1572864 },
  "itemCheckHotkey": { "key": "c", "modifiers": 1572864 },
  "waystoneCheckHotkey": { "key": "w", "modifiers": 1572864 },
  "hasPoesessid": false,
  "priceHistoryCurrency": "divine",
  "settingsWarning": null
}
```

- `hotkeyErrors` maps action labels to startup registration errors.
- `autoUpdateEnabled` defaults to true for existing settings; `updaterAvailable` is false when the
  platform or build does not support signed updates. `appVersion` is the installed app version.
- `hotkey` objects are `HotkeySettings` from `poe2holder-core`: `{ key: string, modifiers: i64 }`.
  Defaults: price check `d`, quick trade `s`, item check `c`, waystone check `w`, each with
  modifiers `1_048_576 | 524_288` (option + control; on Windows treat the same bitmask as
  alt + control).
- `leagues` is sourced from the cached trade league list, falling back to `Standard`,
  `Hardcore`; the current league is always present (inserted first if missing).

### `DiscoveryResult` (crates/api; mirrors `poe2holder_app::platform::game_discovery::DiscoveryResult`)

```json
{
  "gamePath": "/path/to/Path of Exile 2",
  "logPath": "/path/to/logs/Client.txt",
  "prefixPath": "/path/to/prefix",
  "configPath": "/path/to/prefix/drive_c/users/crossover/Documents/My Games/Path of Exile 2/poe2_production_Config.ini",
  "executable": "PathOfExile2.exe",
  "displayName": "PoE2 (PathOfExile2.exe) — prefix"
}
```

- `gamePath: string`
- `logPath: string | null`
- `prefixPath: string | null`
- `configPath: string | null` — Wine prefix game config; drives the onboarding "Config found" badge.
- `executable: string` — executable file name (e.g. `PathOfExile2.exe`).
- `displayName: string` — human-readable card title.

`logPath`, `prefixPath`, `configPath`, `executable` and `displayName` are `#[serde(default)]`:
older JSON with only `gamePath`/`logPath`/`prefixPath` still deserialises (`configPath = null`,
`executable = ""`, `displayName = ""`).

### `PriceCheckPayload`

```json
{
  "item": { /* ParsedItem */ },
  "selectedModIndices": [0, 1, 2],
  "modifierFilters": { "minimums": { "0": 50, "1": null }, "totalAttributes": 60 },
  "baseStats": { "dps": { "min": 100, "max": 140 }, "ar": { "min": 500 } },
  "filterByBase": true,
  "smartSearch": true,
  "league": "Standard"
}
```

- `item: ParsedItem` (camelCase; `rarity` is one of `"Normal" | "Magic" | "Rare" | "Unique" |
  "Currency" | "Gem" | "Waystone" | "unknown"`; mods are `{ text, tier?, values }`; properties
  `{ name, values: [[text, ...]], displayMode?, type? }`).
- `selectedModIndices: number[] | null` — indices into `item.allMods()` (implicit, explicit,
  crafted, fractured, enchant, rune, desecrated, corrupted order). `null`/omitted = all mods.
- `modifierFilters` is optional. `minimums` maps selected indices to numeric minimums or `null`
  for presence only. Without an override, the copied roll is the minimum. Optional
  `totalAttributes` and `totalElementalResistance` replace the corresponding component rolls.
- `baseStats: BaseStatFilters` — `{ dps?, pdps?, edps?, ar?, ev?, es?, crit?, aps?, ward?,
  block?, spirit? }`, each a `{ min?: number, max?: number }` range; omitted = unset.
- `filterByBase: boolean` — include the base item type in the trade query; omitted defaults to true. Waystones use their category and tier instead.
- `smartSearch: boolean` — manual equipment selections use AND for up to 3 enabled mods
  and COUNT for larger selections. Automatic selections, unique rolls, tablets and Waystones
  use AND. Omitted defaults to true.
- `league: string`

### `PriceSummary` (returned by `price_check`)

```json
{
  "id": "uuid",
  "queryMode": "similar",
  "results": [ /* PricedResult[] */ ],
  "minPrice": 1.0,
  "maxPrice": 5.0,
  "medianPrice": 2.0,
  "meanPrice": 2.2,
  "totalListings": 12,
  "matchedMods": 4,
  "unmatchedMods": 1,
  "searchId": "abc123",
  "currency": "divine",
  "currencyLabel": "Divine",
  "league": "Standard",
  "sourceItem": { /* ParsedItem | null */ },
  "matched": [ /* ModMatch[] */ ],
  "unmatched": [ /* Mod[] */ ],
  "listings": [ /* FetchedListing[] */ ],
  "isCached": false,
  "failedFetchBatches": 0,
  "omittedTradeFilters": []
}
```

- `queryMode`: `"exact" | "similar" | "relaxed"`.
- `failedFetchBatches` counts failed listing requests in a partial estimate. Partial estimates bypass the cache.
- `omittedTradeFilters` lists filters removed to fit the trade site's query limit.
- `tradeQuery` optionally contains the successful `TradeTabQuery` used to create a live search.
- `modifierContributions` maps clipboard indices to `{ withMedian, withoutMedian, withCount, withoutCount }`.
  The two groups each need at least three valid distinct listings in the summary currency.
  Missing keys indicate insufficient data. The estimated share is `(1 - withoutMedian / withMedian) * 100`.
  One shared comparison search may supply additional listings. Its results stay outside the price summary.
- `currencyLabel`: human-readable label for `currency` (`"Divine"`, `"Chaos"`, ...).
- `PricedResult`: `{ id: string, listing: FetchedListing, chaosValue: number | null,
  whisper: string | null }`.
- `ModMatch`: `{ mod: Mod, result: { statId: string, confidence: number, text: string },
  type: "explicit" | "implicit" | "crafted" | "fractured" | "enchant" | "rune" | "desecrated" }`.
- `Mod` includes `text`, `tier`, `values`, and an optional `rollRange` pair `[min, max]` from advanced clipboard text.

### `FetchedListing`

```json
{
  "id": "listing-id",
  "item": {
    "name": null, "typeLine": null, "baseType": null, "itemLevel": null, "icon": null,
    "identified": null, "corrupted": null, "frameType": null,
    "properties": null, "requirements": null,
    "explicitMods": null, "implicitMods": null, "enchantMods": null, "craftedMods": null,
    "fracturedMods": null, "runeMods": null, "desecratedMods": null, "mutatedMods": null,
    "modTiers": null,
    "modHashes": null,
    "sockets": null, "stackSize": null, "maxStackSize": null
  },
  "listing": {
    "indexed": null,
    "price": { "type": null, "amount": 2.0, "currency": "divine" },
    "whisper": null,
    "account": { "name": null, "lastCharacterName": null }
  }
}
```

- Every `FetchedItem` / `ListingInfo` field is optional (nullable, defaults when absent on
  input). `properties`/`requirements` are `ItemProperty[]` = `{ name, values: string[][],
  displayMode?, type? }`. `sockets` are `ItemSocket[]` = `{ group?, sColour? }`.
- `FetchedItem.itemLevel` and `FetchedItem.frameType` are JSON numbers (deserialised as `i64`).
- `FetchedItem.modTiers` is a map keyed by API mod key (`"implicitMods"`, `"explicitMods"`,
  `"craftedMods"`, ...); each value is an array aligned with that key's mod descriptions,
  holding `Option<i32>` tiers (`null` when the listing carries no tier, e.g. legacy string
  mods or untiered mods).
- `FetchedItem.modHashes` mirrors `modTiers` but holds each mod's trade sort hash
  (`stat.<domain>.<id>`, `null` when absent or not a `stat.*` hash); it is the sort key used for
  modifier sorting on the Trade tab.
- `FetchedListing` is accepted as a command argument for `listing_trade_url` and
  `live_search_listing_trade_url`; only `listing.account.name` (seller) and listing identity are
  used for the URL.

### `TradeMetadata`

```json
{
  "filterGroups": [ /* TradeFilterGroupDef[] */ ],
  "stats": [ /* StatEntry[] */ ],
  "itemTypes": [ /* ItemTypeGroup[] */ ]
}
```

- `TradeFilterGroupDef`: `{ id, title?, hidden?, filters: TradeFilterDef[] }`;
  `TradeFilterDef`: `{ id, text?, fullSpan?, minMax?, input?: { placeholder? },
  option?: { options: [{ id?, text? }] } }`.
- `StatEntry`: `{ id, text, type: string | null }`.
- `ItemTypeGroup`: `{ id, label, entries: [{ type?, text?, name? }] }`.

### `TradeSearchResult`

```json
{ "id": "search-id", "total": 42, "result": ["listing-id", "..."] }
```

### `TradeTabQuery`

Used as the `trade_search` argument and returned by `live_search_import_config`:

```json
{
  "query": {
    "status": { "option": "online" },
    "name": null,
    "type": null,
    "stats": [
      {
        "type": "and",
        "filters": [
          { "id": "explicit.stat_1", "value": { "min": 10, "max": null }, "disabled": false }
        ]
      }
    ],
    "filters": {
      "type_filters": { "filters": { "rarity": { "option": "rare" } } },
      "equipment_filters": { "filters": { "dps": { "min": 100, "max": 140 } } },
      "trade_filters": { "filters": { "price": { "min": 1, "max": 10, "option": "divine" } } }
    }
  },
  "sort": { "price": "asc" }
}
```

- `query.status` is `{ option: string }` (required; `"online" | "any" | "offline"`).
- `query.name`, `query.type`, `query.stats`, `query.filters` are omitted when unset; nested
  filter values (`option`, `min`, `max`, `input`) and stat range bounds are omitted when unset.
  `stats[].type` is `"and" | "or" | "count"`; `stats[].value` (count mode only) is
  `{ min: number, max?: number }`.
- `filters` is a map `groupId -> { filters: { filterId: { option?, min?, max?, input? } } }`.
- `sort` is a single-key map: `{ key: "asc" | "desc" }` where `key` is `price`, a base-stat
  key (`dps`, `pdps`, `edps`, `ar`, `ev`, `es`, `crit`, `aps`, `ward`, `block`, `spirit`), or a
  modifier hash such as `stat.explicit.stat_3299347043`. The default request is
  `{ "price": "asc" }`.

### `LiveSearchEntryView` (also the `live_search:snapshot` payload element)

```json
{
  "id": "uuid",
  "config": { "trade": { /* TradeSearchConfig */ } },
  "status": "live",
  "newResults": [ /* PricedResult[] */ ],
  "failedMessage": null
}
```

or `config` = `{ "item": { /* ItemSearchConfig */ } }`.

- `id: string` (UUID string; pass back as `entryId`).
- `config: LiveSearchConfig` — externally tagged enum object:
  - `{ "trade": TradeSearchConfig }` where `TradeSearchConfig` = `{ league, status, name?,
    type?, nameInput, filterStates: { "group.filter": { option?, min, max, input } }, statRows:
    [{ id: uuid, stat: StatEntry | null, min, max }], statMode, statCountMin, rarity }`
    (`min`/`max`/`input` in filter states and stat rows are strings, `""` when blank).
  - `{ "item": ItemSearchConfig }` where `ItemSearchConfig` = `{ item: ParsedItem,
    selectedModIndices: number[], baseStats: BaseStatFilters, league }`
    (`selectedModIndices` is a set of indices serialised as an array).
- `status`: `"idle" | "preparing" | "connecting" | "live" | "failed"`.
  `"preparing"` = the entry is re-running its search to obtain a search id (`is_loading`).
- `newResults: PricedResult[]` (live listings found so far, newest last, capped at 100 by the backend).
- `failedMessage: string | null` — preparation error or live-search failure message; `null`
  unless `status` is `"failed"`.

### Sentinel / Scout / Craft DTOs

- `Poe2ScoutCurrency`: `{ "ApiId": string, "Text": string }` (crates/api DTO mirroring the app
  type; field names are the Scout API names).
- `Poe2ScoutItem`: `{ "ItemId": number, "CategoryApiId": string | null, "Text": string | null,
  "Name": string | null, "Type": string | null, "ApiId": string | null, "CurrentPrice":
  number | null, "IconUrl": string | null }` (crates/api DTO mirroring the app type).
- `Poe2ScoutPricePoint`: `{ "price": number, "time": number, "quantity": number | null }`
  (`time` = Unix epoch seconds; crates/api DTO mirroring the app type).
- `CraftRecipe` (reused core type, re-exported from `crates/api`): `{ id, name, description,
  targetItemTypes: string[], targetRarity: string | null, steps: CraftStep[], notes:
  string | null }`; `CraftStep`: `{ order: number, action: string, target: string | null,
  quantity: number, note: string | null }`.
- `CraftCostEstimate` (crates/api): `{ "chaos": number, "unpricedActions": string[] }`.

### Event payloads

- `app:open-settings`: `{ "section": "game" }`
- `app:navigate`: `{ "tab": "liveSearch" }`
- `panel:show` (`PanelShowPayload`):

```json
{
  "kind": "priceCheck",
  "item": { /* ParsedItem | null */ },
  "error": null,
  "needsAccessibilityPermission": false,
  "autoSearch": true,
  "league": "Standard",
  "leagues": ["Standard", "Hardcore"]
}
```

- `panel:check-show` (`PanelCheckShowPayload`):

```json
{
  "kind": "item",
  "item": { /* ParsedItem | null */ },
  "error": null,
  "needsAccessibilityPermission": false
}
```

`kind` for `panel:check-show` is `"item"` or `"waystone"`.

## Hotkeys and platform notes

- Global hotkeys (defaults, registered from persisted settings):
  - price check: ctrl+alt+d → auto-copy or clipboard read → `panel:show` (`autoSearch: true`)
  - quick trade: ctrl+alt+s → auto-copy or clipboard read → `panel:show` (`autoSearch: false`)
  - item check: ctrl+alt+c → `panel:check-show` (`kind: "item"`)
  - waystone check: ctrl+alt+w → `panel:check-show` (`kind: "waystone"`)
- When auto-copy is enabled and Accessibility permission is missing, the hotkey emits the panel
  payload with `needsAccessibilityPermission: true`, `item: null`, `error: null` (and opens the
  Accessibility prompt/settings).
- **Windows** supports auto-copy with Ctrl+Alt+C, or reads the existing clipboard when auto-copy
  is disabled. The game and Poe2Holder must run at compatible privilege levels.
  Manual selection accepts folders containing `PathOfExileSteam.exe`, `PathOfExile2.exe` or `PathOfExile2_x64.exe` and
  derives `logs/Client.txt`. Automatic discovery still returns an empty list.
- **macOS panels** are converted to non-activating `NSPanel`s via `tauri-nspanel`
  (`nonactivating`, floating level, joins all spaces, full-screen auxiliary, stationary) so they
  float over the fullscreen game without stealing focus.
