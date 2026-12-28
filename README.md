# PoE2 Holder

Desktop companion for Path of Exile 2 running under NivoVK/Wine (and the Windows port):
price check, item info, waystone analysis, trade search, live search and craft checklists.

This is the Rust port of the original SwiftUI app: a Tauri 2 shell with a Dioxus 0.7 (WASM) UI
and all domain logic in plain Rust. The original Swift app is preserved on the `swift` branch.

## Screenshots

| Price Check | Trade Search |
| --- | --- |
| ![Price check showing item modifiers and a median price](docs/screenshots/price-check.png) | ![Trade search results with item stats and modifier tiers](docs/screenshots/trade.png) |

| Waystones | Live Search |
| --- | --- |
| ![Waystone analysis with risk warnings and modifiers](docs/screenshots/waystones.png) | ![Live search showing a saved search and an item listing](docs/screenshots/live-search.png) |

## Features

- **Universal item card** — one rarity-tinted card shared by Price Check, Item Info, Item Check,
  Trade results and Live Search entries. Shows DPS/pDPS/eDPS, Crit, APS, damage ranges,
  defences, resistances and waystone Tier/Area, and omits empty sections.
- **Price Check** — inline editable base stats and in-card modifier toggles; compact result rows
  list extra mods with a seller/price footer, one-click whisper copy and the price-history chart.
  Equipment filters account for item quality, and pseudo-modifier totals include relevant item
  modifiers when building trade searches.
- **Trade search** — filtered searches documented in-game style; listing cards carry mod tier
  badges parsed from the trade API, with Copy Whisper and per-listing Trade actions.
- **Live Search** — watches the trade API for new listings; the POESESSID cookie lives in the
  OS secret store (see below).
- **Item Info / Item Check** — read-only clipboard item card, also available in floating panels
  from global hotkeys.
- **Controller shortcuts** — configure button combinations for price check, quick trade, item
  check, waystone check and closing floating panels under Settings → Hotkeys. Shortcuts work
  while PoE2 is focused; the close shortcut also works while a floating panel is focused. Xbox-style
  buttons and controller inputs exposed by SDL3, including supported paddles and touchpad swipes,
  can be recorded. Steam Input and the controller determine which inputs are available.
- **Waystones** — pasted waystone analysis with tier/area/quantity/rarity badges and
  severity-rated risk flags.
- **Craft** — recipe-matched craft checklists with step progress and cost estimate.
- **Automatic updates** — release builds check for signed updates when the app starts. Releases
  must be reachable without GitHub authentication; see the release notes below.

Controller buttons are also sent to the game, so choose combinations that do not interfere with
in-game controls. On macOS, controller shortcuts require Accessibility permission to identify the
focused PoE2 window. Auto-copy sends keyboard input and may change a controller-selected item;
if copying fails, copy the item manually and turn off auto-copy in Settings → Hotkeys.

## Layout

| Path | Crate | Role |
|---|---|---|
| `crates/core` | `poe2holder-core` | Pure domain logic: item parsing, mod matching, pseudo-modifier conversion, trade query encoding, waystone analysis, pricing and crafting rules. No I/O or platform APIs; compiles for native and WASM. |
| `crates/api` | `poe2holder-api` | Shared wire types/API helpers (native + WASM). |
| `crates/app` | `poe2holder-app` | Backend services: trade and Poe2Scout HTTP/WebSocket clients, price estimator, cache, settings store, live-search manager/store, secret storage, logging, platform integration. |
| `crates/ui` | `poe2holder-ui` | Dioxus web UI (WASM): screens, shell, theme, `style.css`. Fonts live in `crates/ui/public/`. |
| `src-tauri` | `poe2holder-tauri` | Thin Tauri 2 shell: windows, tray, global hotkeys, IPC commands/events. |
| `xtask` | — | Build helper wired into `tauri.conf.json`: runs `dx build --release` and copies the frontend bundle into `crates/ui/dist`. |

Dependency direction: `src-tauri -> app -> core`, `ui -> core` + `api`. The UI never calls
backend services directly; everything goes through the Tauri commands documented in
[`docs/IPC_CONTRACT.md`](docs/IPC_CONTRACT.md). UI conventions are in
[`docs/UI_PORTING_SPEC.md`](docs/UI_PORTING_SPEC.md).

## Building

Prerequisites include CMake (used to build the bundled SDL3 controller library), in addition to the tools below. Full details are in [`docs/BUILDING.md`](docs/BUILDING.md):

```sh
rustup target add wasm32-unknown-unknown
cargo install dioxus-cli --locked --version 0.7.10   # must match the `dioxus` crate in Cargo.lock
cargo install tauri-cli --locked --version 2.13.1
```

The frontend is built with `dx build --release --platform web` in `crates/ui`, which writes to
`target/dx/poe2holder-ui/release/web/public`. `cargo run --release -p xtask` wraps that and
copies the output to `crates/ui/dist`, which is what Tauri bundles (`frontendDist`).
`tauri.conf.json` runs that helper via `beforeDevCommand` / `beforeBuildCommand`, so
`cargo tauri build` and `cargo tauri dev` refresh the frontend automatically.

### macOS

```sh
cargo tauri build --bundles app
```

The ad-hoc signed (not notarized) app lands at `target/release/bundle/macos/PoE2 Holder.app`
(ARM64 on Apple Silicon); copy it into `dist/` to distribute, and see `docs/BUILDING.md` for
building a `.dmg` with `hdiutil` (Tauri's own DMG step drives Finder and can time out headless).
CI: `.github/workflows/build-macos.yml` builds arm64 and x86_64 DMGs on each published GitHub
Release, attaches them to the release (`PoE2.Holder_<version>_arm64.dmg`,
`PoE2.Holder_<version>_x86_64.dmg`) and uploads them as workflow artifacts. On first launch,
right-click → Open (or `xattr -dr com.apple.quarantine` on a copy downloaded from elsewhere)
because the app is not notarized.

### Windows

Local build (PowerShell, from the repo root, after the prerequisites above):

```powershell
pwsh scripts/build-windows.ps1
```

CI: `.github/workflows/build-macos.yml` builds the NSIS installer on `windows-latest` for each
published GitHub Release, attaches it to the release (`PoE2_Holder_<version>_x64-setup.exe`) and
uploads it as the `poe2holder-windows` artifact. The Windows build is produced by CI; it has not
been run locally here.

## Releases and updates

The release workflow publishes signed macOS and Windows update packages and `latest.json` after
all platform builds succeed. Settings → Game displays the installed version, controls automatic
updates, and can check for and install updates manually. Automatic updates check at startup and
install a newer signed version before restarting. Builds without the configured updater public key
cannot check for updates. See [`docs/BUILDING.md`](docs/BUILDING.md) for signing and release
configuration.

## Secret storage

Live search needs a POESESSID session cookie from a logged-in pathofexile2.com session
(Settings → Account). The cookie is kept in the OS secret store, read only when a live search
starts, and never written to settings or logs.

- **macOS:** login Keychain generic password, service `com.poe2holder.app`, account `poesessid`.
- **Windows:** Windows Credential Manager generic credential, target name
  `com.poe2holder.app/poesessid`, user name `poesessid` (stored with
  `CRED_PERSIST_LOCAL_MACHINE`). Clearing it in Settings → Account deletes the credential;
  clearing it from the Windows Credential Manager UI has the same effect.

## Data format

App data lives in the per-user app support directory: `~/Library/Application Support/Poe2Holder`
on macOS, `%APPDATA%\Poe2Holder` on Windows.

- **Settings:** `settings.json` (the Swift app used `UserDefaults`). Old Swift settings are not
  migrated.
- **Live searches:** `live_searches.json`, a Rust-native versioned JSON
  (`{"version": 2, "configs": [{"trade": {...}}, {"item": {...}}]}`). The loader also accepts
  the Swift `Codable` enum wrapper (`_0`) for existing entries, but the old Swift data format is
  otherwise not migrated: caches and the rest of the Swift-Codable state start fresh in Rust.
- **Cache / logs:** `cache/` and `app.log` next to the files above; caches are not migrated.

## Windows notes

The Windows build uses the MSVC toolchain, ships with WebView2 and creates an NSIS `.exe`
installer. During setup, browse to the folder containing the PoE2 executable. Copy the item
in-game before pressing a global hotkey. Windows uses manual folder selection and clipboard
capture.
