# Repository Guidelines

## Project Structure & Module Organization

PoE2 Holder is a Rust workspace combining a Tauri 2 shell with a Dioxus 0.7 WASM UI.

- `crates/core` — pure, I/O-free domain logic (item parsing, mod matching, pricing, waystones, crafting); native/WASM compatible.
- `crates/api` — shared wire types and API helpers.
- `crates/app` — backend services, network clients, cache, settings, live search, platform integration, and secret storage.
- `crates/ui` — Dioxus screens, shared components, theme, CSS, and fonts in `public/`.
- `src-tauri` — desktop shell: windows, tray, hotkeys, IPC commands, permissions.
- `xtask` — frontend build wrapper; `docs/`, `scripts/`, and `.github/workflows/` hold contracts, build docs, packaging, and release CI.

Tests live in `crates/core/tests/` or inline `#[cfg(test)]` modules. Dependencies flow `src-tauri -> app -> core` and `ui -> core` + `api`. UI-to-backend calls must follow `docs/IPC_CONTRACT.md`.

## Build, Test, and Development Commands

Prerequisites: stable Rust, `wasm32-unknown-unknown`, Dioxus CLI `0.7.10`, and Tauri CLI.

- `cargo run --release -p xtask` — build frontend and copy it to `crates/ui/dist/`.
- `cargo tauri dev` — run the desktop app (rebuilds frontend automatically).
- `cargo tauri build --bundles app` — build the macOS app bundle.
- `pwsh scripts/build-windows.ps1` — build the Windows NSIS installer.
- `cargo test --workspace` — run all tests.
- `cargo fmt --all -- --check` — verify formatting; `cargo clippy --workspace --all-targets` — lint.

Never edit generated `crates/ui/dist/`, `target/`, or root `dist/`.

## Coding Style & Naming Conventions

Use Rust 2021 with default `rustfmt`: 4-space indentation, `snake_case` modules/functions, `PascalCase` types, `SCREAMING_SNAKE_CASE` constants. Keep domain rules pure in `core`. Preserve camelCase DTO fields and snake_case IPC command names from `docs/IPC_CONTRACT.md`. For UI work, follow `docs/UI_PORTING_SPEC.md` and tokens in `crates/ui/src/style.css`.

## Testing Guidelines

Add focused unit tests beside changed logic and integration tests in `crates/core/tests/`. Use descriptive `snake_case` names, such as `parses_corrupted_waystone`. Run affected crate tests while developing and `cargo test --workspace` before submitting. Include regression tests for parser, filter, persistence, and IPC changes.

## Commit & Pull Request Guidelines

Use concise imperative commit subjects, optionally prefixed with `fix:`, `CI:`, `Docs:`, or `Release X.Y.Z:`. PRs should describe behavior changes, list verification commands, link issues, and include before/after screenshots for visible UI changes.

## Security & Configuration Tips

Store POESESSID only in the OS secret store through existing backend paths; never log it, write it to settings, or expose it via a renderer command. Preserve cross-platform behavior for data and secret-storage paths.
