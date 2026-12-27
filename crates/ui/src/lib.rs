//! Dioxus UI for PoE2 Holder.
//!
//! Theme tokens live in [`theme`] (port of `Sources/Poe2Holder/UI/Theme.swift`);
//! component styling lives in `style.css` (port of `DesignSystem.swift`).
//! See `docs/UI_PORTING_SPEC.md` for the porting order and fidelity rules.

use dioxus::prelude::*;

pub mod backend;
pub mod commerce;
pub mod controls;
pub mod icons;
pub mod item_card;
pub mod item_kit;
pub mod primitives;
pub mod screens;
pub mod shell;
pub mod tauri_backend;
pub mod theme;
pub mod trade_query_editor;

pub use backend::{Backend, BackendHandle, MockBackend};
pub use tauri_backend::TauriBackend;
pub use commerce::*;
pub use controls::*;
pub use icons::*;
pub use item_card::*;
pub use item_kit::*;
pub use primitives::*;
pub use screens::*;
pub use shell::*;
pub use trade_query_editor::*;

const STYLE: &str = include_str!("style.css");

/// Root: routes by Tauri window label to the main window or a floating panel.
#[component]
pub fn App() -> Element {
    let backend = use_hook(BackendHandle::default);
    let route = use_hook(|| route_for_label(&current_window_label()));
    rsx! {
        // Static, compile-time stylesheet (never item/clipboard/API content).
        style { dangerous_inner_html: STYLE }
        {match route {
            WindowRoute::PanelPrice => panel_price(backend),
            WindowRoute::PanelCheck => panel_check(backend),
            WindowRoute::Main => rsx! { MainWindow { backend } },
        }}
    }
}
