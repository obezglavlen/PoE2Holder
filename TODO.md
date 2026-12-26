# TODO

## Next session — trade & design

- [x] Wire the Trade tab to the live trade API (build a `TradeQuery` from the filters and call `TradeClient`).
- Redesign the UI.
- Live search (results list, whisper copy, price display).
- More (see deferred features below).

## Known gaps in v1

- [x] **Trade tab search is a stub** — `TradeView.executeSearch()` shows "Trade search will be wired to the live API in the next phase" after a short delay; no query is built or sent.
- **Craft helper live currency cost not wired** — `CraftPlanner` can load recipes and estimate cost via Poe2Scout, but `CraftView` uses its own hard-coded recipe list and never displays a cost (`totalCost` is never set).
- **No notarization / App Store** — the app is not notarized or sandboxed for distribution.
- **App icon missing** — no asset catalog or `.icns`; the bundle uses the default icon.
- **Ad-hoc signed** — the prebuilt app is ad-hoc signed (arm64 only), so Gatekeeper will warn on first launch.
- **Logs grow unbounded** — `Logger` appends to `app.log` with no rotation or size limit.
- **Intel/universal not built** — only an arm64 build exists.
- [x] **Live trade API not verified during development** — network was unavailable, so search/fetch/leagues/stats paths were only tested via unit tests (query encoding) and not against the live endpoint.
- [x] **Poe2Scout currency ids best-effort/unverified** — currency id normalization and snapshot parsing have not been checked against live responses.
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

## Review findings (session 1)

### Must fix (price/UX blockers)

- [x] **Waystone & magic price checks search a bad `type`** — `estimateModSearch` sends `type: item.baseType`, but waystones use `"Waystone (Tier 15)"` and magic items use the full magic name, neither of which matches the trade API's type line. Why it matters: waystone and magic searches always return 0 listings. Fix: waystones → `type: "Waystone"` + `map_filters.map_tier`; magic → omit type, rely on category+mods; set rarity for magic/rare.
- [x] **Concurrent searches can return the wrong item's results** — `TradeClient.request` coalesces by method+url only, and every search POSTs the same URL, so overlapping searches share one response and `PriceEstimator` caches the wrong price under the other item's key for 5 minutes. Why it matters: wrong prices shown. Fix: include the request body in the coalesce key (or don't coalesce POSTs) and add an in-flight guard in AppDelegate.
- [x] **A single sold/unavailable listing drops the whole fetch batch** — the trade fetch endpoint returns `null` entries for sold listings; strict `[FetchedListing]` decode throws and the batch is discarded. Why it matters: one sold listing loses all prices. Fix: decode `[FetchedListing?]` and compactMap nils; add a fixture test with a null.
- [x] **Price check can hang for minutes when Poe2Scout is down** — up to 20 listings × 2 conversion calls × 15s timeout, plus the unused `divineEquivalent` still triggers a snapshot fetch. Why it matters: UI stalls for minutes. Fix: fetch the snapshot once per search (cache failures briefly), drop the unused divine call, skip conversion when rates are unavailable.
- [x] **Onboarding "Continue" closes the only window** — `confirmSetup` then calls `keyWindow?.close()`, and `applicationShouldTerminateAfterLastWindowClosed` returns false, so the app vanishes but keeps running; `appModel.logPath` is never set. Why it matters: app becomes unreachable. Fix: remove the close(), set logPath too.
- [x] **Trade tab search is a stub; Craft cost never computed** — already tracked in Known gaps, but they are the two biggest half-wired features (README notes them accurately). Why it matters: two visible tabs do not do their job. Fix: wire them or hide the tabs. (Trade tab wired; Craft cost still open)

### Should fix (price accuracy)

[x] - **Implicit/rune mods can match explicit stat IDs** — numeric-template match prefers the first stat in API order unless `type == explicit`, so implicits sharing text with explicits get the wrong filter. Why it matters: wrong price. Fix: prefer `stat.type == type.rawValue` for all types.
[x] - **Relaxed search re-enables low-confidence matches; all-disabled filters send an empty AND group** — a <0.5 confidence match deliberately dropped becomes a counted filter in relaxed mode; if all match low-confidence, `stats: [{and, []}]` prices the base type. Why it matters: nonsense prices. Fix: keep disabled filters disabled in relaxed mode; guard `activeCount > 0`.
[x] - **Gem price checks ignore gem level/quality/corruption** — a level-20 gem gets priced against level-1 gems. Why it matters: wildly wrong gem prices. Fix: send `misc_filters.gem_level` (and quality/corrupted) for gems.
[x] - **"Clear Cache" doesn't clear the live cache; size always shows 0 B** — Settings creates a fresh `CacheStore`, while the real actor (AppDelegate) and `PriceEstimator.summaryCache` keep serving stale data. Why it matters: stale prices and a dead button. Fix: share one `CacheStore`, clear the estimator's cache too.
- [x] **Stale search results can overwrite a newer item's panel** — unstructured Task per search; an earlier item's late result overwrites the current item's panel. Why it matters: wrong item's price shown. Fix: cancel/ignore results whose `sourceItem != currentItem`; clear `isLoading` on paste.
[x] - **Auto-copy can send keystrokes to the wrong app and double-waits ~4.5s** — `resolveTarget` returns any frontmost app and `didChange` is never used. Why it matters: pastes into the wrong window and feels slow. Fix: target only the game process, reuse `didChange` to skip the second wait, add an in-flight guard.
[x] - **Waystone stash regex double-escapes "+"** — so it won't match in-game. Why it matters: stash auto-copy silently fails. Fix: drop the extra `replacingOccurrences`; keep `escapedPattern`.
[x] - **"Open in Trade" URL likely 404s** — uses `pathofexile2.com/trade/search/...`; PoE2 trade is `pathofexile.com/trade2/search/poe2/...`. Why it matters: link is broken. Fix: correct the base URL, verify in a browser.
[x] - **Mod matching recompiles a regex for every stat on every mod** — Why it matters: wasted CPU on each price check. Fix: precompute a normalized-text index in `loadStats` for O(1) lookup.
[x] - **Floating panel may hide when the game takes focus** — `NSPanel` defaults `hidesOnDeactivate=true`. Why it matters: overlay disappears exactly when needed. Fix: set `hidesOnDeactivate=false` (and `becomesKeyOnlyIfNeeded=true`).
- [x] **Missing tests for trade query building + fetch decoding with nulls** — Why it matters: the two bugs above shipped undetected. Fix: add unit/fixture tests. (null fixture + live API tests added)

### Nice to have

- **Delete ~550–600 lines of dead code** — `LogTailer` actor, `CraftPlanner` actor, unused `Poe2ScoutClient`/`TradeClient` methods, `RateLimitInfo`/`parseRateLimits`, unused `AppModel`/`DataStore`/`Theme` fields, unused `PriceSummary` fields, dead view state. Why it matters: less surface to maintain and mislead.
- **Stale UI state on failed paste** — waystones/craft/info don't clear old results on parse failure. Why it matters: old results look like they belong to the new item.
- **PriceEstimator cache key omits base type/ilvl; summary cache never prunes** — Why it matters: collisions across items and unbounded memory growth.
- **Unknown section headers become fake mods; negative mod values can produce an invalid (min>max) range** — Why it matters: bad filters and empty results.
