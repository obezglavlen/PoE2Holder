# PoE2 Holder — UI Porting Spec (SwiftUI → Dioxus + CSS)

Reference for porting `Sources/Poe2Holder/UI/*.swift` to the Dioxus crate
(`rust/crates/ui`) inside the Tauri 2 shell (`rust/src-tauri`). The SwiftUI app
is the source of truth for look and behaviour. This is a **port**, not a
redesign: the only deviations allowed are the platform equivalences listed in
§4 and the open items in §7.

Read alongside: `Sources/Poe2Holder/UI/Theme.swift`,
`Sources/Poe2Holder/UI/DesignSystem.swift`, and the partial port already in
`rust/crates/ui/src/theme.rs` + `rust/crates/ui/src/style.css`.

---

## 1. Direction — "Reliquary parity"

- **Reliquary parity, not a redesign.** Every screen keeps the same layout,
  spacing, type sizes and chrome as the SwiftUI original. Don't "modernise",
  don't flatten, don't soften.
- **Core tokens.** Dark near-black abyss `#060504`; bronze/gold accent ramp
  `goldDeep #6B5227` → `accentDim #9A7B45` → `accent #D2B272` →
  `accentBright #F0D9A3` (with `goldFillTop #D9BA79`, `goldFillBottom #A27E42`,
  `ink #171008` for fills); soot/bronze surfaces (`#0C0A08`, `#090705`,
  `#15110C`, `#1F1912`), bronze borders (`#2A2118`, `#4A3A26`, `#6E5735`).
  The full palette mirrors `Theme.swift` 1:1 in `style.css` (`:root` variables)
  and `theme.rs` (`Theme`, `TIER_COLORS`, `ARMOUR`, `ENERGY_SHIELD`).
- **Typography.**
  - **Alegreya serif** (Regular / SemiBold / Bold / Italic; the Swift
    `PoFont.serif(.medium)` falls back to Regular) for brand, item names,
    prices, buttons and tabs.
  - **Alegreya Sans** (Regular / Medium / Bold) for fields, labels and meta.
  - **System fonts** for mod body text (Swift `.callout` = 13px system).
  - **Monospace** for the waystone stash regex and the log viewer.
  - Font files live in `Sources/Poe2Holder/Resources/*.ttf`; copy them into the
    UI bundle under the same family names and keep the fallback stacks
    (`Georgia, "Times New Roman", serif` / `-apple-system, BlinkMacSystemFont,
    "Segoe UI", sans-serif`).
- **Reject:** generic rounded cards (no radius > 3 except the base-stat cards'
  documented 8 and the floating panel's 10), native HTML form controls, any
  icon-library glyphs, brighter/more saturated gold, larger whitespace.
- **The all-caps tracked labels ARE the design system.** `SectionRule` titles
  (serif 11 semiBold, tracking 1.2, uppercase, accent, diamond + fading hairline),
  tab labels (serif 11 semiBold, tracking 1.0, uppercase), item meta
  (sans 9–9.5 bold, tracking 0.6, uppercase), stat ledger labels (sans 9 bold,
  tracking 0.6, uppercase), plaque headline labels (serif 10.5 semiBold,
  tracking 1.4, uppercase), brand `POE2HOLDER` (serif 12 bold, tracking 2.2),
  onboarding brand (serif 26 bold, tracking 3.0). Keep every one of them.

### Token summary (canonical values in `style.css`)

| Group | Tokens |
|---|---|
| Core | `--abyss #060504` · `--background #0C0A08` · `--well #090705` · `--surface #15110C` · `--surface-high #1F1912` · `--border-subtle #2A2118` · `--border #4A3A26` · `--bevel #6E5735` · `--scrim rgba(0,0,0,.65)` |
| Gold | `--gold-deep #6B5227` · `--accent-dim #9A7B45` · `--accent #D2B272` · `--accent-bright #F0D9A3` · `--gold-fill-top #D9BA79` · `--gold-fill-bottom #A27E42` · `--ink #171008` · `--gold-fill-disabled #2A231B` |
| Text | `--text-primary #E6DFCF` · `--text-secondary #B3A891` · `--text-muted #93876F` · `--text-faint #6A5F4E` |
| Rarity / currency | `--normal #C8C8C8` · `--magic #8888FF` · `--rare #E9C64C` · `--unique #C9762F` · `--gem #1BA29B` · `--currency #CDBB93` · `--divine #F5D67B` · `--exalt #E9DD8E` |
| Semantic | `--corrupted #D20000` · `--danger #EA6A52` · `--warning #E0A04A` · `--success #93A56B` |
| Tier (1 = best) | `--tier-0 #E2503C` · `--tier-1 #E2503C` · `--tier-2 #E06E3E` · `--tier-3 #DE8B46` · `--tier-4 #D6A44E` · `--tier-5 #C9B472` |
| Inline exceptions | `--armour #D08A5A` · `--energy-shield #7FB7C9` (item card), `#2A231B` primary-disabled fill, onboarding radial `#16120D → #0C0A08 → #060504` |

---

## 2. Porting order

Port in this order. Each step depends on the ones above it.

1. **Foundations — tokens, fonts, icons** (`UI/Theme.swift`,
   `UI/DesignSystem.swift`)
   Every screen draws from these; a wrong token or primitive propagates to all
   screens. Already started in `crates/ui/src/theme.rs` and `style.css`
   (palette, fonts, button primary/secondary/destructive, well, panel, section
   rule, diamond, spinner, tag). Finish: quiet button, plaque, tabs, field,
   select (portal), checkbox, tier badge, modal, rarity panel, icons.
2. **Shared item kit** (`UI/ItemComponents.swift`)
   Item card (`ItemCardView` / `RarityPanelModifier`), mod rows with highlighted
   numbers, base-stat cards/editor, price plaque + summary + listing rows, trade
   listing cards, error banner, empty state, accessibility guide. Reused by
   Price Check, Item Info, floating panels, Live Search and the Trade results —
   porting it once avoids five private copies.
3. **Shared commerce/query kit** (`UI/TradeQueryEditor.swift`,
   `UI/PriceHistoryView.swift`)
   `TradeNamePanel`, `TradeFilterPanel`, `TradeStatsPanel` + stat rows (shared
   with the Live Search edit sheets; shared label column width 120) and the
   price-history chart. Both are consumed by Trade, Live Search's edit sheets
   and the price summary.
4. **Price Check** (`UI/PriceCheckView.swift`)
   The primary flow; exercises the item kit, base-stat editor, mod toggles,
   price summary, price history and panel launch end to end.
5. **Item Info** (`UI/ItemInfoView.swift`)
   Read-only twin of Price Check on the same kit; cheap once step 2 exists.
6. **Floating panels** (`UI/FloatingPanel.swift`)
   Price Check panel + Item/Waystone Check panel in two borderless always-on-top
   windows, driven by hotkeys/events. Validate the native window shell here —
   it is the highest-risk piece (§4, §7a) — but only after the kits exist.
7. **Waystones** (`UI/WaystonesView.swift`)
   Standalone paste → `WaystoneAnalyzer` → detail view + stash regex; pure UI
   logic, no new backend beyond clipboard commands.
8. **Craft** (`UI/CraftView.swift`)
   Paste → recipe filtering → craft plan/cost; only needs `craft_recipes` and
   `craft_cost`.
9. **Trade** (`UI/TradeView.swift`, reuses `TradeQueryEditor.swift`)
   Largest dynamic form: metadata-driven filter groups, stat picker, results
   and listing actions. Builds directly on the step 3 kit.
10. **Live Search** (`UI/LiveSearchView.swift`, reuses the query kit and
    `TradeListingCard`)
    Most stateful: persistent entries, WebSocket snapshots, per-kind edit
    sheets (520px trade / 400px item), import to Trade, clear confirmation.
11. **Settings** (`UI/SettingsView.swift`)
    Five section tabs (Game, Account, Hotkeys, Cache, Logs), confirmation
    modal, folder picker/validation, POESESSID Keychain, hotkey capture, cache
    and log commands.
12. **Onboarding** (`UI/OnboardingView.swift`)
    Separate first-run 480×520 layout: game discovery, manual path/folder
    picker, validation, Continue; reuses the Settings game-path commands.

---

## 3. Backend command + event surface

The UI **never** touches `poe2holder-app` directly — only Tauri commands and
events (`rust/README.md`). All command names below are the contract; add them
to `src-tauri` (`generate_handler!`) delegating to `app`/`core`.

### Commands

**App state, settings, system**

| Command | Purpose |
|---|---|
| `app_state` | Initial snapshot for UI mount: setup-complete flag, game/log path, league + leagues, auto-copy flag, accessibility trust, the four hotkeys, `hasPoesessid`, history currency. |
| `set_league` | Persist selected league (Trade, Price Check, panels stay in sync). |
| `set_auto_copy` | Persist the auto-copy toggle. |
| `check_accessibility` | Report whether Accessibility permission is granted (drives guides/banners). |
| `open_accessibility_settings` | Open the macOS Accessibility settings pane. |
| `open_external` | Open an https URL in the default browser (the **only** way to open URLs). |
| `read_clipboard_text` | Read clipboard string (the **only** clipboard read). |
| `copy_to_clipboard` | Write clipboard string (the **only** clipboard write). |
| `pick_folder` | Native folder picker for a manual game path. |
| `rescan_games` | Re-run game install discovery (NivoVK locator). |
| `validate_game_path` | Validate a manual game path and derive the log path. |
| `save_game_discovery` | Persist chosen game path/log path from onboarding or Settings. |
| `complete_onboarding` | Mark setup complete and let the UI switch to the main shell. |
| `clear_game_path` | Clear the configured game path. |
| `has_poesessid` | Whether a POESESSID is stored in the Keychain. |
| `save_poesessid` | Store POESESSID in the Keychain; returns the OS status/error for display. |
| `clear_poesessid` | Delete the stored POESESSID. |
| `set_hotkey` | Persist one hotkey (price check / quick trade / item check / waystone check) and re-register. |
| `cache_size_bytes` | Cache size for the Settings Cache section. |
| `clear_cache` | Clear cached trade/price data. |
| `read_log` | Read the app log (cap at the last 200,000 chars, report truncation). |
| `clear_log` | Clear the app log. |

**Pricing, trade, Scout, craft, live search**

| Command | Purpose |
|---|---|
| `price_check` | Run the price estimate for `{item, selectedModIndices, baseStats, league}` → summary (median, cheapest listings, matched mods, query mode, search id). |
| `open_trade_url` | Open the trade website search for `{league, searchId}` via `open_external`. |
| `scout_currencies` | Currency list for the price-history selector. |
| `scout_items` | Scout bulk item price list (used to resolve items). |
| `scout_price_history` | Price history points for `{item, league, currency}`. |
| `set_history_currency` | Persist the selected price-history currency. |
| `trade_metadata` | Trade API metadata: filter groups, stats, item groups. |
| `trade_search` | Execute a trade query → `{searchId, total}`. |
| `trade_fetch` | Fetch listing ids (max 20) → listing results. |
| `listing_trade_url` | Open a single listing's exact search via `open_external`. |
| `live_search_*` | Live search store + sockets: list, add item, add trade, update, remove, clear/stop. Backend owns persistence to `live_searches.json` and WebSockets; pushes `live_search:snapshot`. Requires POESESSID. |
| `craft_recipes` | All craft recipes (filtering by item runs in the UI via core `craft::matching_recipes`). |
| `craft_cost` | Cost estimate for `{item, recipe}` → total cost, unpriced actions. |

**Floating panels**

| Command | Purpose |
|---|---|
| `panel_paste` | Panel Paste button: auto-copy/clipboard read on the backend side, then emit a fresh `panel:show` / `panel:check-show` (without demanding Accessibility permission for plain paste). |
| `panel_hide` | Hide the panel window and reset panel state (also called by the panel close glyph). |

*(Optional helper, see §7c: `panel_current(kind)` returns the latest backed
payload for `panel-price` / `panel-check` so a freshly mounted panel window
can catch up.)*

### Events (backend → UI)

| Event | Payload / use |
|---|---|
| `app:open-settings` | Settings menu / ⌘, → `{ section: "game" }`; UI shows the settings layer on that section (mirrors `AppDelegate.showSettings`). |
| `app:navigate` | Switch main tab, e.g. Live Search added from Trade/Price Check → `{ tab: "liveSearch" }` (`AppModel.selectedTab = .liveSearch`). |
| `panel:show` | Price Check panel (`panel-price`): `{ item, summary, loading, error, enabledModIndices, baseStats, needsAccessibilityPermission, league, leagues, generation }` — mirrors `FloatingPanelManager` state. |
| `panel:check-show` | Item / Waystone check panel (`panel-check`): `{ kind: "item" \| "waystone", item, error, needsAccessibilityPermission, generation }` — mirrors `CheckPanelManager`. |
| `live_search:snapshot` | Updated live-search entries (config, status, listings, error, search generation) for the Live Search tab and notification badge. |
| `accessibility:changed` *(optional)* | Accessibility trust changed (focus regained / permission prompt result) so the UI refreshes the guide banner without polling. |
| `leagues:changed` *(optional)* | League list refreshed from the trade API; kept in sync with `app_state`. |

### Pure logic that runs in the UI (WASM)

These are **not** backend commands — call the `core` crate directly in the UI
(or keep pure helpers in the UI crate):

- `ItemParser` (clipboard text / pasted text → `ParsedItem`)
- `WaystoneAnalyzer` (`is_waystone`, `analyze_item`, `analyze`)
- `ItemNameResolver` (item name/type → trade name/type)
- Query building (`TradeTabQuery` / `TradeSearchConfig::buildQuery`,
  `ItemSearchConfig` → query; stat rows + filter input state → query)
- Scout `resolveItem` (map a `ParsedItem` to a Scout item for price history)
- `BaseStatFilters` (hydration from item, relevant stat indices, label order,
  serialisation to trade filters, rows ↔ filters for live search)
- Format helpers (`formatPrice`, `formatHistoryPrice`, `formatHistoryCaption`,
  axis date labels, rarity ink lookup, `highlightedModText` number splitting,
  trade property rows / mod groups, hotkey display strings)

---

## 4. Critical SwiftUI → web equivalences

### Window chrome and drag regions

- `Poe2HolderApp` uses `.windowStyle(.hiddenTitleBar)` +
  `.windowResizability(.contentMinSize)` + `.defaultSize(440, 700)`, and
  `WindowConfigurator` hides the traffic lights, makes the background draggable
  and paints it `abyss`.
- In Tauri: **borderless** main window (`decorations: false`), transparent
  title bar is automatic once undecorated, min size 440×700. Put
  `data-tauri-drag-region` on the header bar background element (and the
  onboarding title plate). Tauri only drags when the event target itself has
  the attribute, so **never** put it on inputs, buttons, links or scroll
  containers; the custom header's Settings/minimise/close buttons call the
  Tauri window APIs (`minimize()`, `close()`) and keep their hover states and
  ARIA labels ("Minimise window", "Close window").
- App background `abyss`, page background `background`; set `color-scheme: dark`.

### Always-mounted tabs (state preservation + crossfade)

SwiftUI keeps every tab view mounted and swaps visibility with `.opacity` /
`.allowsHitTesting` / `.accessibilityHidden` so each tab's `@State` survives a
Settings visit (and Settings gets the same treatment as a second layer).
Reproduce with CSS, not by unmounting:

```css
/* Shell: header (32) + tab strip (40) + flexible page area. min-height:0 at every
   flex level so the scrollable page shrinks inside the window instead of
   pushing the shell taller. */
.app-shell {
  display: flex;
  flex-direction: column;
  height: 100vh;
  min-height: 0;
  background: var(--background);
  overflow: hidden;
}
.app-shell__header { flex: none; height: 32px; }
.app-shell__body { position: relative; flex: 1 1 auto; min-height: 0; }

/* Cross-fading layers: main tabs vs settings */
.app-layer {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  min-height: 0;
  opacity: 0;
  pointer-events: none;
  transition: opacity 120ms ease-out;
}
.app-layer--active { opacity: 1; pointer-events: auto; }

/* Always-mounted tab pages inside the layers */
.tab-page {
  position: absolute;
  inset: 0;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  opacity: 0;
  pointer-events: none;
  transition: opacity 120ms ease-out;
}
.tab-page--active { opacity: 1; pointer-events: auto; }
```

- All six tab pages stay mounted; only `.tab-page--active` receives pointer
  events. Set `aria-hidden="true"` (or `inert`) on inactive layers and tab
  pages, mirroring `.accessibilityHidden`.
- SwiftUI `.scrollIndicators(.hidden)` → `scrollbar-width: none` (+ `::-webkit-scrollbar { display: none; }`).
- Tab strip is 40px (Settings section strip 36px); never unmount a tab when
  switching.

### Floating panels: two borderless always-on-top windows

- Two Tauri webview windows, labels **`panel-price`** and **`panel-check`**:
  size 380×580, `decorations: false`, `transparent: true`, `always_on_top: true`,
  `shadow: false`, `skip_taskbar: true`, `resizable: true`, initially hidden.
  Resize clamps: 340–420 wide × 240–640 tall (the Swift `.frame(minWidth: 340,
  maxWidth: 420, minHeight: 240, maxHeight: 640)`); default origin right side of
  the primary screen, vertically centred, ~40px margin (Swift centres on the
  right edge of `visibleFrame`).
- Transparent window + root `.floating-panel` paints the shell:

```css
body[data-window="panel"] { background: transparent; }
.floating-panel {
  display: flex;
  flex-direction: column;
  height: 100vh;
  min-height: 0;
  overflow: hidden;
  border-radius: 10px;
  background: var(--background);                 /* AppKit window backdrop: #060504 @ 97% */
  box-shadow: inset 0 0 0 1px rgba(210, 178, 114, 0.25);  /* 1px accent @ 25%, radius 10 */
}
```

- Panel header: 12px horizontal / 10px vertical, background `surfaceHigh`,
  1px bottom `borderSubtle`; body scrolls with 12px padding.
- **Risk:** plain Tauri `always_on_top` is not an `NSPanel` and will steal
  focus / not sit over a fullscreen game. The original is an
  `NSPanel(styleMask: [.nonactivatingPanel, …])`, `isFloatingPanel = true`,
  `collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]`,
  `hidesOnDeactivate = false`, `becomesKeyOnlyIfNeeded = true`. This needs
  `tauri-nspanel` (or an ObjC helper) — see §7(a). Treat it as the top risk and
  scaffold the window shell (labels, size, transparency, rounded root) first.

### Portal-based dropdowns / selects

- `PoSelect` (and the stat picker popover) render through a **portal at the
  document root**, `position: fixed`, placed from the trigger's
  `getBoundingClientRect()`, flipped/clamped to the viewport. Never render an
  absolutely positioned menu inside a scroll container (it clips).
- Sizes from `DesignSystem.swift`: control height 28, option rows 26, list
  height `min(options × 26, 240)`, min width `max(longestChars × 8 + 24, 120)`.
  Close on outside click, Escape, selection; chevron rotates 180° over 120ms.
  See the recipe in §6.

### Icons: SF Symbols → inline SVG

Replace every `Image(systemName:)` with a small inline `<svg>` (stroke-based,
`currentColor`, sized in the component). Dominant set: `doc.on.clipboard`
(Paste/panel paste — 6 uses), `magnifyingglass` (Search), `safari` (Open in
Trade / listing Trade), `dot.radiowaves.left.and.right` (Live Search),
`chevron.up` / `chevron.down` (filters collapse, select chevron),
`doc.on.doc` / `checkmark` (copy confirmation: whisper, regex),
`checkmark.seal.fill` (game path found), `checkmark.circle.fill`,
`exclamationmark.triangle.fill` (errors), `xmark` / `xmark.circle.fill`
(close / panel close), `chevron.left`, `plus`. The reliquary diamond, corner
brackets, Close glyph and 1.5px chevron are already custom shapes —
reproduce with CSS/SVG, not icon fonts. **No currency icons exist** — never
invent them; currency is always text (price + lowercase unit).

### Highlighted mod numbers

`highlightedModText` splits the mod text on `-?\d+(?:\.\d+)?` and colours each
number `accent` with a semibold system font (`.callout` weight semibold).
In Dioxus render **escaped text nodes inside `<span>` elements** in a loop —
one plain span per text slice, one `class="mod-number"` span per match
(`color: var(--accent); font: 600 13px system-ui;`). Do **not** build HTML
strings or use `dangerous_inner_html`/`innerHTML`; mod text comes from the
clipboard.

### Swift Charts → inline SVG catmullRom

`PriceHistoryView` uses an `AreaMark` + `LineMark` with `.catmullRom`
interpolation, accent line 1.6px, area gradient accent 0.28→0.02 top→bottom,
single point shown as a point mark (size 22), 3 automatic grid lines on X and
trailing Y, labels sans 9 `textMuted`, grid `borderSubtle` @ 0.55, chart height
**112** (compact **90**), inside `.po-well` with 8px padding + caption line
(sans 10.5 `textSecondary`). Port as a hand-built inline `<svg viewBox>`:
compute the catmullRom→cubic Bézier control points yourself (no chart
library), plot points in the viewBox, draw grid lines + labels, then the area
path (gradient fill) under the line path. Handle 0/1-point cases and empty
history with the existing empty/loading rows.

### Clipboard, URLs, opening things

Only through Tauri commands: `read_clipboard_text`, `copy_to_clipboard`,
`open_external`, `open_trade_url`, `listing_trade_url`,
`open_accessibility_settings`. Never use `navigator.clipboard`, `window.open`,
`<a target="_blank">` or `NSWorkspace` equivalents in the webview. Copy
confirmation timers keep their original durations (whisper 1.2s, regex 1.5s).

### ViewThatFits → container query / flex-wrap

`PriceSummaryView` wraps the Trade + Live Search actions in
`ViewThatFits(in: .horizontal)` (row when it fits, column otherwise). Use a
`flex-wrap: wrap` action row, or a named container query on the wrapper if the
exact breakpoint matters. Same for any other inline row that must fold in the
440px window.

### LazyVStack → normal overflow container

`LazyVStack` (stat picker list, live-search listings) becomes a normal
`overflow-y: auto` container with plain children. No virtual-list library; the
data sets are small (stat picker height 260, live results capped at 100).

### Generation counters for stale-response dropping

Every async action takes a local generation/token and drops its response if a
newer request or an input change happened while it was in flight — same rule
as `Poe2HolderApp.search` and `FloatingPanelManager.invalidateResults`:
increment on submit, on item/league/mod/base-stat change, and on panel
reset/hide. Check generation **and** the inputs the result belongs to (item,
enabled mod indices, league, base stats) before applying. Applies to price
check, trade search/fetch, metadata load, live-search edits, craft cost,
price-history load, and panel event payloads (`generation` field).

### Motion

- Keep SwiftUI durations: **90ms** for button/hover/field/select-option
  transitions, **120ms** for tab/tab-page crossfade, modal fade and chevron
  rotation; spinner 1.2s linear infinite.
- Respect `@media (prefers-reduced-motion: reduce)`: disable the spinner
  animation and shorten/remove transitions (the Swift `PoActivity` stops
  spinning under Reduce Motion).

### Accessibility

- Native `<button>` for every action; icon-only buttons get `aria-label`
  ("Minimise window", "Close window", "Copy whisper", "Remove stat", etc.).
- Tabs: `role="tablist"` / `role="tab"` with `aria-selected`, arrow-key
  navigation; panels: `aria-labelledby` pointing at the header title.
- Selects: `role="listbox"` / `role="option"` with `aria-selected` and
  keyboard navigation (the Swift control exposed an accessible `Picker`).
- Checkbox sockets (`PoCheckboxView`) are buttons/inputs with
  `role="checkbox" aria-checked`; the whole clickable row toggles it.
- Modal confirmation (360px card) and edit sheets: `role="dialog"
  aria-modal="true"`, focus trapped inside, focus restored to the opener,
  Escape cancels, scrim click cancels the modal. The confirm button uses
  primary (or destructive kind) compact.
- Loading/status text (`Searching trade...`, error banners) gets
  `role="status"` / `aria-live="polite"`.

---

## 5. Layout constraint table

All values in CSS px = SwiftUI pt.

| Element | Constraint |
|---|---|
| Main window | 440×700 default and **minimum** (`min-width: 440px; min-height: 700px`); resizable above |
| App header | height 32; leading padding 12, trailing 4; brand diamond 4×4 + `POE2HOLDER` serif 12 bold tracking 2.2; header buttons min-width 26 × height 32; separator 1×10 |
| Main tab strip | height **40**; 6 equal-width tabs (Price Check, Item Info, Waystones, Trade, Live Search, Craft); serif 11 semiBold, tracking 1.0, uppercase, 1 line, `minimumScaleFactor(0.85)` (see §7d) |
| Settings tab strip | height **36**; 5 tabs (Game, Account, Hotkeys, Cache, Logs) |
| Onboarding window | **480×520**; title plate top padded 12 + 28 horizontal, bottom Continue bar height 60 (button padded 20 horizontal), content padding 16, radial background |
| Floating panel window | **380×580** default; content clamp **340–420 × 240–640**; radius 10; 1px accent @ 25% ring |
| Panel header | horizontal 12, vertical 10; title serif 11 semiBold tracking 1.0 uppercase; Paste compact secondary button |
| Trade edit sheet | width **520** (`LiveSearchEditView`), padding 14, body max-height 480, footer Cancel + Save compact |
| Item edit sheet | width **400** (`LiveSearchItemEditView`), padding 14 |
| Confirmation modal | card width **360**, padding 18, radius 3 (poPanel), scrim black 65%, shadow black 50% radius 16 y 8 |
| Stat picker popover | width **320**, list height **260**, row/section padding 8, trigger 28 |
| Price history chart | height **112** (compact **90**), inside `.po-well` padding 8, axis labels sans 9 |
| Price headline | serif bold **36** (compact **28**), accent, shadow accent 35% r5; unit serif 13 medium accentDim; label serif 10.5 semiBold tracking 1.4 uppercase accentDim |
| Item card title | serif semiBold 19 (compact 18), tracking 0.2, rarities ink; base type serif 13 ink 55%; meta sans 9.5 bold tracking 0.6; stat value serif 15 semiBold, label sans 9 bold tracking 0.6 |
| Field (`PoField`) | height **28**, horizontal padding 8, sans 12.5, well radius 2, numeric centered + tabular digits |
| Text editor | min-height 64 (60 in Waystones/Craft), serif 12.5, horizontal padding 3, placeholder inset 8/7 |
| Button | height **32** / compact **28**; horizontal padding 16 / compact 12; serif 13.5 semiBold; radius 2 |
| Select control | height 28, horizontal padding 8, sans 12.5; option row 26; list max 240; min-width `max(chars×8+24, 120)` |
| Checkbox socket | **16×16** radius 2; inner diamond 6.5 on gold fill |
| Tier badge | min **24×18**, horizontal padding 5, sans 10 bold tracking 0.6, radius 2, well fill + tier-colour 35% ring |
| Spinner (`PoActivity`) | 8×8 diamond outline, 1.5 stroke |
| Base-stat label column | 86 wide; filter label column (`tradeQueryLabelWidth`) 120; trade status select width 124; stat min/max field width 92 |
| Icon button | copy-whisper glyph 24×24; header buttons ≥ 26×32 |
| Panel padding | 12 (Price Check / Item Info / Trade / Live Search / Settings tabs / Craft & Waystones input strip / floating panel body); Trade filter/name/stat panels 10; entry & listing cards 10 |
| Plaque / item card / settings card padding | **14** (PoPlaque, ItemCardView, Settings panels, edit sheets, PoPanel with `padding(14)` wrappers) |
| Screen section spacing | 14 (Price Check, Item Info, Trade, Live Search); panel body 12; Craft content 12 |

### Rounding and token exceptions

- **Base stats cards radius 8** (`BaseStatsEditorView`, `BaseStatsCard`): fill
  `surface`, 1px `border` ring, padding 10 — deliberately different from the
  radius-3 panels; keep it.
- Panels, plaques, item (rarity) card, modal card: radius **3**.
- Wells, fields, selects, buttons, checkboxes, tier badges, dropdown, tag:
  radius **2** (plaque inner hairline and item-card inner hairline radius 1.5).
- Floating panel root: radius **10**; dropdown list slot: radius 2 with a 1px
  `bevel @ 0.6` top edge.
- Onboarding title-plate bottom rule: 2px accentDim line, 4×4 diamonds;
  radial background as in §6.
- Inline inks: item-card Armour `#D08A5A`, Energy Shield `#7FB7C9`; disabled
  primary fill `#2A231B`; waystone flag cards use radius 4 + `surface` fill;
  trade listing "Extra mods" label sans 9.5 semiBold uppercase tracking 0.8.
- Waystone detail info badges: value serif 15 semiBold in badge colour, label
  sans 9 bold tracking 0.6 uppercase `textMuted`; flag rows padding 6, radius 4.

---

## 6. CSS recipes

### Box recipes (verbatim)

`style.css` currently names the panel/well classes `.panel` / `.well`; the
authoritative recipes below use `.po-panel` / `.po-well` (rename or alias when
finishing the foundations step). Each box-shadow list is ordered top layer
first.

```css
/* poPanel() — beveled framed panel, radius 3, surface fill.
   Layers: 1px dark ring outside the rim · 1px rim (--border) ·
   0.75px gold hairline at 3.5px inset · 1px white top highlight ·
   top inner shadow (3px stroke, y+1.5, blur 3). */
.po-panel {
  position: relative;
  border: 1px solid var(--border);
  border-radius: 3px;
  background: var(--surface);
  box-shadow:
    0 0 0 1px rgba(0, 0, 0, 0.70),
    inset 0 1px 0 rgba(255, 255, 255, 0.07),
    inset 0 0 0 3.5px var(--surface),
    inset 0 0 0 4.25px rgba(210, 178, 114, 0.10),
    inset 0 3px 6px -1px rgba(0, 0, 0, 0.55);
}

/* poWell() — inset input well, radius 2, well fill.
   Top inner shadow (2px stroke, y+1, blur 2) + 1px bottom highlight. */
.po-well {
  border: 1px solid var(--border-subtle);
  border-radius: 2px;
  background: var(--well);
  box-shadow:
    inset 0 2px 2px rgba(0, 0, 0, 0.55),
    inset 0 -1px 0 rgba(255, 255, 255, 0.05);
}

/* PoPlaque — double-framed plaque, radius 3, 14px inner padding.
   Gradient surfaceHigh→surface, accentDim @ 0.7 rim, 0.75px accent @ 0.22
   hairline at 4px inset and 8px corner brackets (both omitted when compact). */
.po-plaque {
  position: relative;
  padding: 14px;
  border: 1px solid rgba(154, 123, 69, 0.70);
  border-radius: 3px;
  background: linear-gradient(var(--surface-high), var(--surface));
}
.po-plaque::before {
  content: "";
  position: absolute;
  inset: 4px;
  border: 0.75px solid rgba(210, 178, 114, 0.22);
  border-radius: 1.5px;
  pointer-events: none;
}
.po-plaque::after {
  content: "";
  position: absolute;
  inset: 4px;
  pointer-events: none;
  background:
    linear-gradient(var(--accent-dim), var(--accent-dim)) left top / 8px 1px no-repeat,
    linear-gradient(var(--accent-dim), var(--accent-dim)) left top / 1px 8px no-repeat,
    linear-gradient(var(--accent-dim), var(--accent-dim)) right top / 8px 1px no-repeat,
    linear-gradient(var(--accent-dim), var(--accent-dim)) right top / 1px 8px no-repeat,
    linear-gradient(var(--accent-dim), var(--accent-dim)) left bottom / 8px 1px no-repeat,
    linear-gradient(var(--accent-dim), var(--accent-dim)) left bottom / 1px 8px no-repeat,
    linear-gradient(var(--accent-dim), var(--accent-dim)) right bottom / 8px 1px no-repeat,
    linear-gradient(var(--accent-dim), var(--accent-dim)) right bottom / 1px 8px no-repeat;
}
.po-plaque--compact::before,
.po-plaque--compact::after {
  display: none;
}

/* RarityPanelModifier — poPanel() chrome in the rarity ink with a top wash band
   (ink 0.20 → ink 0.04 → clear over --wash-height, 56px; 40px compact).
   Padding 14 corresponds to ItemCardView's own .padding(14). */
.rarity-panel {
  --rarity-ink: var(--normal);
  --wash-height: 56px;
  position: relative;
  padding: 14px;
  border: 1px solid color-mix(in srgb, var(--rarity-ink) 30%, transparent);
  border-radius: 3px;
  background:
    linear-gradient(to bottom,
      color-mix(in srgb, var(--rarity-ink) 20%, transparent),
      color-mix(in srgb, var(--rarity-ink) 4%, transparent) 50%,
      transparent) left top / 100% var(--wash-height) no-repeat,
    var(--surface);
  box-shadow:
    0 0 0 1px rgba(0, 0, 0, 0.70),
    inset 0 1.5px 0 color-mix(in srgb, var(--rarity-ink) 55%, transparent),
    inset 0 3px 6px -1px rgba(0, 0, 0, 0.55);
}
.rarity-panel::before {
  content: "";
  position: absolute;
  inset: 3.5px;
  border: 0.75px solid rgba(210, 178, 114, 0.10);
  border-radius: 1.5px;
  pointer-events: none;
}
.rarity-panel--compact { --wash-height: 40px; }
```

### `PoButtonStyle` state table

Common: serif 13.5 semiBold; height 32 / compact 28; horizontal padding 16 /
compact 12; radius 2; 1px border; 90ms ease-out transitions on background,
border, colour. Primary adds a 1px inner top highlight `rgba(255,255,255,0.28)`
(horizontal inset 2px). Existing `.po-btn--primary/secondary/destructive`
rules in `style.css` implement the table except quiet.

| Kind | State | Fill | Border (1px) | Text |
|---|---|---|---|---|
| primary | default | `linear-gradient(var(--gold-fill-top), var(--gold-fill-bottom))` | `var(--gold-deep)` | `var(--ink)` |
| primary | hover | same gradient + `rgba(255,255,255,0.08)` overlay | `var(--gold-deep)` | `var(--ink)` |
| primary | pressed | same gradient + `rgba(0,0,0,0.15)` overlay + top inner shadow `rgba(0,0,0,0.22) → transparent`, 10px | `var(--gold-deep)` | `var(--ink)` |
| primary | disabled | `#2A231B` | `var(--border-subtle)` | `var(--text-faint)` |
| secondary | default | `var(--surface-high)` | `rgba(154,123,69,0.55)` | `var(--accent)` |
| secondary | hover | `rgba(210,178,114,0.08)` | `var(--accent)` | `var(--accent-bright)` |
| secondary | pressed | `rgba(210,178,114,0.14)` | `var(--accent)` when hovered, else `rgba(154,123,69,0.55)` | `var(--accent-bright)` when hovered, else `var(--accent)` |
| secondary | disabled | `var(--surface-high)` | `var(--border-subtle)` | `var(--text-faint)` |
| quiet | default | transparent | none | `var(--accent-dim)` |
| quiet | hover | transparent | none; 1px `var(--accent-bright)` underline, 8px inset each side | `var(--accent-bright)` |
| quiet | pressed | transparent | none (no underline) | `var(--accent)` |
| quiet | disabled | transparent | none | `var(--text-faint)` |
| destructive | default | `var(--surface-high)` | `rgba(234,106,82,0.40)` | `var(--danger)` |
| destructive | hover | `rgba(234,106,82,0.10)` | `var(--danger)` | `var(--danger)` |
| destructive | pressed | `rgba(234,106,82,0.16)` | `var(--danger)` | `var(--danger)` |
| destructive | disabled | `var(--surface-high)` | `var(--border-subtle)` | `var(--text-faint)` |

Hover/pressed styles apply only when enabled; `:disabled` uses `cursor:
default`.

### One-liners

```css
/* Field focus: 1px accent rim + accent @ 16% shadow radius 3 (90ms) */
.po-field:focus-within {
  border-color: var(--accent);
  box-shadow: 0 0 3px rgba(210, 178, 114, 0.16);
}

/* Select dropdown (portal at body root, fixed, outside scroll containers) */
.po-select__menu {
  position: fixed;
  z-index: 1000;
  min-width: 120px;
  max-height: 240px;
  overflow-y: auto;
  border: 1px solid var(--border-subtle);
  border-radius: 2px;
  background: var(--surface-high);
  box-shadow: inset 0 1px 0 rgba(110, 87, 53, 0.60);
}
.po-select__option {
  display: flex;
  align-items: center;
  gap: 6px;
  height: 26px;
  padding: 0 8px;
  font: 400 12.5px var(--font-sans);
  color: var(--text-primary);
}
.po-select__option:hover { background: rgba(210, 178, 114, 0.08); }
.po-select__option[aria-selected="true"] { color: var(--accent); }

/* Tab underline: selected = 2px accentDim→accent gradient, 8px inset, glow
   accent @ 35% radius 4, plus a 4px accent diamond centred on it (120ms);
   hover (unselected) = 1px borderSubtle underline, 8px inset. */
.po-tab { position: relative; flex: 1 1 0; min-width: 0; height: 40px; }
.po-tab[aria-selected="true"] { color: var(--accent); }
.po-tab[aria-selected="true"]::after {
  content: "";
  position: absolute;
  left: 8px;
  right: 8px;
  bottom: 0;
  height: 2px;
  background: linear-gradient(to right, var(--accent-dim), var(--accent));
  box-shadow: 0 0 4px rgba(210, 178, 114, 0.35);
}
.po-tab:hover:not([aria-selected="true"])::after {
  content: "";
  position: absolute;
  left: 8px;
  right: 8px;
  bottom: 0;
  height: 1px;
  background: var(--border-subtle);
}

/* Onboarding radial background: centre #16120D at 40px, #0C0A08 at 230px,
   #060504 at 420px (SwiftUI RadialGradient startRadius 40 / endRadius 420). */
.onboarding {
  width: 480px;
  height: 520px;
  background: radial-gradient(circle 420px at center, #16120D 40px, #0C0A08 230px, #060504 420px);
}

/* WebView root: full-height, no margins, abyss/primary defaults; panel
   windows transparent so the rounded .floating-panel shell shows through. */
html, body, #main { height: 100%; min-height: 0; margin: 0; }
body {
  background: var(--abyss);
  color: var(--text-primary);
  font: 13px var(--font-serif);
  -webkit-font-smoothing: antialiased;
  color-scheme: dark;
}
body[data-window="panel"] { background: transparent; }
```

---

## 7. Open decisions / risks

**(a) Non-activating floating panel over a fullscreen game.**
The Swift panel is an `NSPanel` with `.nonactivatingPanel`, `isFloatingPanel`,
`level = .floating`, `collectionBehavior = [.canJoinAllSpaces,
.fullScreenAuxiliary, .stationary]`, `hidesOnDeactivate = false`,
`becomesKeyOnlyIfNeeded = true`. Plain Tauri `always_on_top` will not match:
it activates/steals focus and won't reliably draw over a fullscreen game. Needs
`tauri-nspanel` (or a small ObjC helper) to convert the `panel-price` /
`panel-check` windows into real non-activating panels. **Top risk** — verify
early on a fullscreen game; everything else in the panel can be built against
the window shell first.

**(b) 520px Trade edit sheet vs 440px minimum main window.**
`LiveSearchEditView` is `.frame(width: 520)`, wider than the 440px minimum
window (the 400px item edit sheet fits). Options, **undecided**: cap the sheet
with `max-width: calc(100vw - 24px)` and let its inner fields flex; grow the
main window when the sheet opens (and shrink back); or open the edit sheet in
its own window. Do not silently pick one — confirm before porting the Live
Search edit sheets.

**(c) Panel window event race.**
`panel:show` / `panel:check-show` can be emitted before the panel webview has
mounted and subscribed (especially the first hotkey press). Backend must hold
the **latest** payload per panel (`panel-price`, `panel-check`) and the panel
UI should pull it on mount via `panel_current(kind)` (or an equivalent
"ready → replay" handshake), then apply subsequent events. Same pattern for
`live_search:snapshot` on first mount of the Live Search tab.

**(d) Tight 440px rows.**
The Trade top bar (League select + status select 124 + Clear + Search) and the
six uppercase tab labels (`PRICE CHECK`, `ITEM INFO`, `WAYSTONES`, `TRADE`,
`LIVE SEARCH`, `CRAFT` → ~73px each at 440px) rely on SwiftUI's
`.minimumScaleFactor(0.85)` (tabs) and `.minimumScaleFactor(0.8)` (one
Settings field label). CSS has no `minimumScaleFactor` equivalent: options are
a smaller font size, reduced letter-spacing, or truncation — decide per row
and check both at 440px and at the default size. Prefer the minimum that keeps
the all-caps tracked label intact; note any deviation here when porting.
