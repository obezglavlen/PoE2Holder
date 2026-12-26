# Poe2Holder

Native macOS companion for Path of Exile 2 when running under NivoVK/Wine: price check, item info, waystone analysis, trade filter builder and craft checklists.

## Features

- **Price Check** — floating panel (hotkey) and main-window tab. Paste an item or let the app copy it from the game, toggle which mods to search, edit base-stat filters, and get a price summary. Mods are matched to trade stat IDs and converted to pseudo-modifiers (e.g. total elemental resistance) where possible. Leagues are fetched from the trade API and selectable from a picker.
- **Item Info** — read-only breakdown of a pasted item: base stats, mods, properties, requirements, gem/waystone details. No text editor; paste from the clipboard only.
- **Waystone Checker** — risk and juice rating, tier/area level, quantity/rarity/pack size, monster mods, warnings for dangerous/lethal mods, all modifiers listed with explanations, and a stash search regex you can copy.
- **Trade tab** — trade filter builder (general, equipment, requirements, mods, price/listed filters). **Not yet wired to the live API** — pressing Search shows a placeholder message.
- **Craft helper** — curated crafting recipes filtered by item type, with step checklists and progress tracking. **Live currency cost is not yet wired** — cost estimation exists in `CraftPlanner` but the view uses its own built-in recipe list and does not display a cost.
- **NivoVK auto-discovery** — finds PoE2 inside NivoVK prefixes (env vars, default prefix, NivoVK config, Steam libraries) and validates a manually chosen folder.
- **Global hotkeys** — three configurable system-wide hotkeys (price check, quick trade panel, re-paste and check).
- **Auto-copy** — sends the in-game advanced-copy combo to the game and waits for the clipboard to change. Requires Accessibility permission; without it the app falls back to reading the clipboard as-is.

## Requirements

- macOS 14.0+
- Apple Silicon (current prebuilt build is arm64 only)
- Xcode 16+ and [XcodeGen](https://github.com/yonaskolb/XcodeGen) (`brew install xcodegen`) to build
- Path of Exile 2 installed via [NivoVK](https://github.com/nivogli/nivovk)

## Build

```bash
xcodegen generate
xcodebuild -project Poe2Holder.xcodeproj -scheme Poe2Holder -configuration Debug build
```

Or open the generated `Poe2Holder.xcodeproj` in Xcode and press ⌘B. `Poe2Holder.xcodeproj/` is generated and not committed; `project.yml` is the source of truth.

A prebuilt zip is available in `dist/Poe2Holder-1.0-macOS-arm64.zip` (untracked, ad-hoc signed).

## Usage

1. Launch Poe2Holder. On first run, onboarding scans your NivoVK prefix for PoE2 (and Steam libraries), or you can enter/browse a path manually and validate it.
2. Grant **Accessibility** permission (System Settings → Privacy & Security → Accessibility) so auto-copy can send keys to the game. Without it, hotkeys show a permission guide and manual copy + Paste still works.
3. Play Path of Exile 2 through NivoVK. Hover an item and press a hotkey:
   - **Price Check** — default `⌥⌃D`: sends Control+Option+Command+C to the game, reads the clipboard, opens the floating panel and searches all mods.
   - **Quick Trade Search** — default `⌥⌃S`: sends the copy combo and opens the floating panel without searching, so you can pick mods first.
   - **Re-paste and Check** — default `⌥⌃R`: re-reads the clipboard and searches with the mods currently toggled in the panel.
4. The copy combo the app **sends** to the game is fixed: Control+Option+Command+C. The three hotkeys above are configurable in Settings → Hotkeys.
5. Pick your league from the picker in the Price Check tab or the floating panel (leagues are fetched from the trade API; falls back to Standard/Hardcore).
6. You can also paste items into the main window tabs (Price Check, Item Info, Waystones, Craft) with the Paste button.

## Configuration

Settings (⌘,) has three sections:

- **Game** — discovered/configured game path and log path, Rescan, Browse, Clear, and the league text field.
- **Hotkeys** — editors for the three global hotkeys (modifier toggles + key), plus an Accessibility status row with "Open Accessibility Settings" and "Re-check". Auto-copy is used whenever Accessibility is granted; there is no separate on/off toggle.
- **Cache** — cache directory, estimated size, and Clear All Cache. TTLs are automatic (trade data 24h, price checks 5m, currency rates 15m, empty results 2m).

Logs are written to `~/Library/Application Support/Poe2Holder/logs/app.log`. Cache lives in `~/Library/Application Support/Poe2Holder/cache/`.

## Architecture

```
Sources/Poe2Holder/
  Poe2HolderApp.swift       — app entry, AppDelegate, hotkey handling, auto-copy flow
  AppModel.swift            — shared app state, tabs, hotkey settings, league list
  Info.plist
  Resources/
    recipes.json            — bundled crafting recipes
  Core/
    ItemParser.swift        — clipboard text → ParsedItem (properties, mods, derived stats)
    StatTemplates.swift     — stat text templates for mod segmentation
    ModMatcher.swift        — item mods → trade stat IDs
    PseudoConverter.swift   — matched mods → pseudo-modifier totals
    WaystoneAnalyzer.swift  — risk/juice/regex/warnings
    CraftPlanner.swift      — recipes, matching, cost estimation
  Services/
    CacheStore.swift        — JSON file cache with TTL
    DataStore.swift         — UserDefaults persistence (game path, league, hotkeys)
    Logger.swift            — append-only app.log writer
    NivoVKLocator.swift     — find PoE2 in NivoVK prefix / Steam libraries
    LogTailer.swift         — Client.txt tailing (not wired into UI yet)
    TradeClient.swift       — PoE2 trade API (search/fetch/data/leagues/stats)
    Poe2ScoutClient.swift   — currency exchange rates
    PriceEstimator.swift    — item → trade query → price summary
    AutoCopy.swift          — Accessibility check + sends Ctrl+Opt+Cmd+C to the game
  UI/
    ContentView.swift       — tab navigation + Accessibility banner
    Theme.swift             — dark fantasy palette
    ItemComponents.swift    — shared item card, mods list, base stats editor, league picker
    PriceCheckView.swift    — main-window price check
    FloatingPanel.swift     — floating NSPanel + price check panel content
    ItemInfoView.swift      — read-only item breakdown
    WaystonesView.swift     — waystone analysis
    TradeView.swift         — trade filter builder (search is a stub)
    CraftView.swift         — recipe list + step checklists
    OnboardingView.swift    — first-run discovery
    SettingsView.swift      — Game / Hotkeys / Cache settings
    HotkeyManager.swift     — Carbon global hotkeys
Sources/Poe2HolderTests/
  ItemParserTests.swift
  ModMatcherTests.swift
  PseudoConverterTests.swift
  TradeClientEncodingTests.swift
```

## Trade API

Uses GGG's unofficial public trade API (`https://www.pathofexile.com/api/trade2`) for search/fetch/data/leagues/stats. No API key required. Currency rates come from Poe2Scout (`https://api.poe2scout.com`).

## Status / Known issues

See [TODO.md](TODO.md) for the next-session plan, known gaps in v1, deferred features and polish backlog.

## License

MIT
