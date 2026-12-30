# Building PoE2 Holder

The app is a Tauri 2 shell (`src-tauri`) around a Dioxus 0.7 web UI (`crates/ui`, compiled to
WASM) with the backend in `crates/app` / `crates/core`.

## Prerequisites

Common:

- Rust stable (`rust-toolchain.toml`)
- CMake on `PATH` (builds the bundled SDL3 controller library)
- WASM target: `rustup target add wasm32-unknown-unknown`
- Dioxus CLI: `cargo install dioxus-cli --locked --version 0.7.10`
  (pin the version to the `dioxus` crate in `Cargo.lock`; other 0.7.x `dx` builds log a version
  incompatibility error)
- Tauri CLI 2: `cargo install tauri-cli --locked --version 2.13.1`

Platform:

- **macOS:** Xcode command line tools (`xcode-select --install`). macOS 14+.
- **Windows:** MSVC build tools ("Desktop development with C++" workload from the Visual Studio
  Build Tools), WebView2 runtime (preinstalled on Windows 10/11). Tauri downloads NSIS/WiX on
  demand for the installers.

## Frontend build

The UI is built by Dioxus CLI:

```sh
cd crates/ui
dx build --release --platform web
```

That writes the bundle to `target/dx/poe2holder-ui/release/web/public` (`index.html`, hashed
`assets/*.js` + `assets/*.wasm`, and the fonts from `crates/ui/public/`). Tauri's
`frontendDist` is `crates/ui/dist`, so the workspace helper `xtask` runs that `dx` command and
copies the result into `crates/ui/dist`:

```sh
cargo run --release -p xtask
```

`src-tauri/tauri.conf.json` sets both `beforeDevCommand` and `beforeBuildCommand` to
`cargo run --quiet --release -p xtask`, so `cargo tauri dev` and `cargo tauri build` rebuild the
frontend and refresh `crates/ui/dist` automatically. `dx` must be on `PATH`.

If builds ever fail with `crates/ui/dist` holding a placeholder `index.html` or stale assets,
run `cargo run --release -p xtask` by hand and check the `dx` output above it.

## macOS (local)

From the repository root:

```sh
cargo tauri build --bundles app
```

Outputs (ad-hoc signed via `bundle.macOS.signingIdentity: "-"`, not notarized):

- App: `target/release/bundle/macos/PoE2 Holder.app`

For local testing, copy the `.app` into the repo-root `dist/` folder (gitignored) and, if a DMG
is wanted, build one without Finder automation:

```sh
mkdir -p dist
cp -R "target/release/bundle/macos/PoE2 Holder.app" "dist/PoE2 Holder.app"
hdiutil create -volname "PoE2 Holder" -srcfolder "dist/PoE2 Holder.app" -ov -format UDZO \
  "dist/PoE2 Holder_1.0.2_arm64.dmg"
```

Plain `cargo tauri build` additionally tries Tauri's DMG bundler, which drives Finder through
AppleScript (`bundle_dmg.sh`) and can time out in headless sessions; the `.app` is still produced
in that case. Because the app is not notarized, right-click → Open on first launch, or strip
quarantine from a downloaded copy with `xattr -dr com.apple.quarantine "PoE2 Holder.app"`.

## macOS (CI)

`.github/workflows/build-macos.yml` runs on `macos-latest` for published GitHub releases
(`release: published`) and manual `workflow_dispatch`, and attaches each `.dmg` to the release
(plus uploads it as a workflow artifact). It installs Rust + the
wasm32 target + `dioxus-cli` 0.7.10 + `tauri-cli` 2.13.1, then runs `cargo tauri build --target <triple>
--bundles app` for both `aarch64-apple-darwin` (arm64) and `x86_64-apple-darwin` (x86_64) in a
matrix (Tauri builds the frontend via `beforeBuildCommand`), packages each `.dmg` (from the `.app` via `hdiutil`) into `dist/`, and uploads them as the
`poe2holder-macos-arm64` and `poe2holder-macos-x86_64` artifacts.

Release builds use ad-hoc signing when no Apple signing settings are configured. To use an
optional **Developer ID Application** certificate, export the identity as a password-protected
`.p12`, base64 encode it (`base64 -i certificate.p12` on macOS), and configure all of these
GitHub Actions settings:

- Secrets `APPLE_CERTIFICATE` (the base64-encoded `.p12`) and `APPLE_CERTIFICATE_PASSWORD`.
- Variables `APPLE_SIGNING_IDENTITY` (the full certificate name, beginning with
  `Developer ID Application:`) and `APPLE_TEAM_ID` (the 10-character Apple team ID).

Keep the private key secure and use the same Apple team and bundle identifier for future releases.
The workflow rejects incomplete configuration, verifies every app's signature, and verifies the
team when Developer ID is configured. The Tauri updater signing key is separate and remains necessary. Release bundles are
not notarized by this configuration, so downloaded apps may still require right-click → Open.

macOS Accessibility grants depend on the app's code identity. Existing ad-hoc signed releases
cannot carry their grant over to the first Developer ID signed release: after installing it, remove
any stale PoE2 Holder entry in System Settings → Privacy & Security → Accessibility, then grant
permission again. Later updates signed by the same team should retain the grant. Ad-hoc releases
and local builds can require permission again on each update.

## Windows (local)

From a PowerShell prompt at the repository root, after installing the prerequisites above:

```powershell
pwsh scripts/build-windows.ps1
```

The script runs `cargo tauri build --bundles nsis`, which builds the frontend via
`beforeBuildCommand` and produces the NSIS `.exe` under `target\release\bundle\nsis\`.
It then copies the installer into `dist\`.

Running `cargo tauri build --bundles nsis` directly from the repo root does the same build; the
script only adds the `dist\` copy.

## Windows (CI)

`.github/workflows/build-macos.yml` also runs on `windows-latest` for published GitHub releases
(`release: published`) and manual `workflow_dispatch`, and attaches the `.exe` to the release
(plus uploads it as a workflow artifact). It installs Rust + the wasm32 target,
`dioxus-cli` 0.7.10 and `tauri-cli` 2.13.1, runs `scripts/build-windows.ps1`, and uploads
`dist/*.exe` as the `poe2holder-windows` artifact.

The Windows build has not been executed in this workspace; the workflow is the supported way to
produce and verify the Windows installer.

Release jobs restore versioned CLI binaries separately from Cargo dependencies. The
`warm-build-cli-cache.yml` workflow populates the default-branch cache on workflow changes and
weekly, so release tags can reuse it. On a cache miss, x64 Windows downloads the pinned official
CLI archives and verifies their SHA-256 hashes; other runners compile the pinned tools.

## Automatic updates

By default, release builds check the latest GitHub release at startup, download a newer signed
update, install it and restart the app. Settings → Game can disable automatic updates and check
for and install an update manually. A failed startup check or install is logged and does not
prevent startup. Development and local builds without an updater public key cannot check for updates.
The configured GitHub Releases endpoint must be reachable without authentication by installed
apps. Changing the endpoint requires shipping a new app build; previously installed versions need
a manual update to use it.

Before publishing an update-enabled release, generate a Tauri updater signing key with
`cargo tauri signer generate` and keep the private key and its password in a secure backup.
Configure the repository Actions variable `UPDATER_PUBLIC_KEY` with the full public key text,
and the Actions secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`
with the private key text and its password. Use the same key for every release: existing
installations trust the public key compiled into their original build. Never commit the private key.

The release tag must match the version in `src-tauri/tauri.conf.json` (with an optional `v`
prefix). The release workflow signs both macOS archives and the Windows installer and publishes
`latest.json` only after all platform assets are uploaded. Existing versions without this updater
must be updated manually once. Manual workflow runs also require the signing configuration.
The workflow writes the public key into the release-only Tauri configuration before building so
Tauri can verify the updater signatures it creates.
