# TODO

## Next session — trade & design

- Wire the Trade tab to the live trade API (build a `TradeQuery` from the filters and call `TradeClient`).
- Redesign the UI.
- Live search (results list, whisper copy, price display).
- More (see deferred features below).

## Known gaps in v1

- **Trade tab search is a stub** — `TradeView.executeSearch()` shows "Trade search will be wired to the live API in the next phase" after a short delay; no query is built or sent.
- **Craft helper live currency cost not wired** — `CraftPlanner` can load recipes and estimate cost via Poe2Scout, but `CraftView` uses its own hard-coded recipe list and never displays a cost (`totalCost` is never set).
- **No notarization / App Store** — the app is not notarized or sandboxed for distribution.
- **App icon missing** — no asset catalog or `.icns`; the bundle uses the default icon.
- **Ad-hoc signed** — the prebuilt app is ad-hoc signed (arm64 only), so Gatekeeper will warn on first launch.
- **Logs grow unbounded** — `Logger` appends to `app.log` with no rotation or size limit.
- **Intel/universal not built** — only an arm64 build exists.
- **Live trade API not verified during development** — network was unavailable, so search/fetch/leagues/stats paths were only tested via unit tests (query encoding) and not against the live endpoint.
- **Poe2Scout currency ids best-effort/unverified** — currency id normalization and snapshot parsing have not been checked against live responses.
- **`LogTailer` is not wired** — it exists in Services but nothing starts it; league is selected manually.
- **`CraftPlanner` is not used by the UI** — bundled `recipes.json` and `CraftPlanner` exist but `CraftView` duplicates recipes inline.

## Deferred features

- Live search improvements / POESESSID / OAuth.
- Crafting probability calculator / simulator.
- Price history charts.
- Auto-updater.
- Universal binary (Intel + Apple Silicon).
- Log-based zone/league auto-detection (wire up `LogTailer`).

## Polish backlog

- App icon.
- Menu Bar extra.
- Log viewer UI.
- Better currency display (icons, divine/chaos conversion in results).
- Log rotation.
- Auto-copy on/off toggle in Settings.
