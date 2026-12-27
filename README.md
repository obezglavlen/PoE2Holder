# PoE2 Holder

Desktop companion for Path of Exile 2 running under NivoVK/Wine (and the Windows port):
price check, item info, waystone analysis, trade search, live search and craft checklists.

This is the Rust port of the original SwiftUI app: a Tauri 2 shell with a Dioxus 0.7 (WASM) UI
and all domain logic in plain Rust. The original Swift app is preserved on the `swift` branch.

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

Prerequisites (full details in [`docs/BUILDING.md`](docs/BUILDING.md)):

```sh
rustup target add wasm32-unknown-unknown
cargo install dioxus-cli --locked --version 0.7.10   # must match the `dioxus` crate in Cargo.lock
cargo install tauri-cli --locked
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
CI: `.github/workflows/build-macos.yml` builds arm64 and x86_64 bundles and uploads
`dist/*.app` + `dist/*.dmg` as artifacts. On first launch, right-click → Open (or
`xattr -dr com.apple.quarantine` on a copy downloaded from elsewhere) because the app is not
notarized.

### Windows

Local build (PowerShell, from the repo root, after the prerequisites above):

```powershell
pwsh scripts/build-windows.ps1
```

CI: `.github/workflows/build-windows.yml` builds on `windows-latest` and uploads the
installer(s) (`dist\*.exe`, `dist\*.msi`) as workflow artifacts. A Windows build has not been
run in this repository yet; the workflow is the way to produce it.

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

The Windows build uses the MSVC toolchain, ships with WebView2 and creates NSIS and/or MSI
installers. The Windows platform layer (`src-tauri/src/platform/windows.rs`), Credential Manager
storage and Windows install discovery compile for Windows but have not been run on real Windows
hardware here.
