//! Item Info tab (port of `UI/ItemInfoView.swift`): read-only breakdown of a pasted item.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use poe2holder_core::{ItemParser, ParsedItem};

use crate::backend::{AppState, BackendHandle};
use crate::controls::{ButtonKind, PoButton};
use crate::icons::{Icon, Icons};
use crate::item_kit::{ItemDetailsCard, PoEmptyState, PoErrorBanner};

const CLIPBOARD_EMPTY: &str = "Clipboard is empty. Copy an item in-game first.";
const CLIPBOARD_INVALID: &str = "Clipboard does not contain a valid PoE2 item.";

/// Parse clipboard text. `Err(Some(message))` when the failure should be shown to the user,
/// `Err(None)` when it is a silent auto-paste on mount.
fn clipboard_outcome(
    text: Option<String>,
    show_errors: bool,
) -> Result<ParsedItem, Option<String>> {
    let text = text.unwrap_or_default();
    if text.trim().is_empty() {
        return Err(show_errors.then(|| CLIPBOARD_EMPTY.to_string()));
    }
    match ItemParser::parse(&text) {
        Some(item) => Ok(item),
        None => Err(show_errors.then(|| CLIPBOARD_INVALID.to_string())),
    }
}

fn apply_clipboard(
    text: Option<String>,
    show_errors: bool,
    mut parsed_item: Signal<Option<ParsedItem>>,
    mut error_message: Signal<Option<String>>,
) {
    match clipboard_outcome(text, show_errors) {
        Ok(item) => {
            parsed_item.set(Some(item));
            error_message.set(None);
        }
        Err(message) => {
            parsed_item.set(None);
            error_message.set(message);
        }
    }
}

/// Item Info tab: Clear / Paste actions and the read-only item card. Auto-pastes quietly on
/// mount; never hits the network.
#[component]
pub fn ItemInfoTab(#[props(default)] backend: BackendHandle) -> Element {
    let mut app_state = use_signal(AppState::default);
    let parsed_item = use_signal(|| None::<ParsedItem>);
    let error_message = use_signal(|| None::<String>);

    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            let backend = backend.clone();
            spawn(async move {
                let state = backend.0.app_state().await;
                app_state.set(state);
                let text = backend.0.read_clipboard_text().await;
                apply_clipboard(text, false, parsed_item, error_message);
            });
        });
    }

    let backend_paste = backend.clone();
    let on_paste = move |_| {
        let backend = backend_paste.clone();
        spawn(async move {
            let text = backend.0.read_clipboard_text().await;
            apply_clipboard(text, true, parsed_item, error_message);
        });
    };
    let on_clear = move |_| {
        let mut parsed_item = parsed_item;
        let mut error_message = error_message;
        parsed_item.set(None);
        error_message.set(None);
    };

    let item = parsed_item();
    let error = error_message();
    let can_clear = item.is_none() && error.is_none();

    let body: Element = match item {
        Some(item) => rsx! { ItemDetailsCard { item } },
        None => {
            let banner: Element = match error {
                Some(message) => rsx! { PoErrorBanner { message } },
                None => rsx! {},
            };
            rsx! {
                {banner}
                PoEmptyState {
                    message: "Copy an item in Path of Exile 2, then press Paste".to_string(),
                    hint: format!(
                        "Or press {} over an item in-game",
                        if app_state().is_windows { app_state().item_check_hotkey.display_for_windows() } else { app_state().item_check_hotkey.display_string() }
                    ),
                    class: "item-info__empty".to_string(),
                }
            }
        }
    };

    rsx! {
        div { class: "screen item-info",
            div { class: "item-info__header",
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
                    disabled: can_clear,
                    onclick: on_clear,
                    "Clear"
                }
                PoButton {
                    kind: ButtonKind::Secondary,
                    onclick: on_paste,
                    Icon { name: Icons::DocOnClipboard, size: 13 }
                    "Paste"
                }
            }
            {body}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ITEM_TEXT: &str = r#"Rarity: Rare
Doom Loop
Gold Ring
--------
Item Level: 80"#;

    #[test]
    fn clipboard_errors_match_exact_strings() {
        assert_eq!(
            clipboard_outcome(None, true),
            Err(Some(
                "Clipboard is empty. Copy an item in-game first.".to_string()
            ))
        );
        assert_eq!(
            clipboard_outcome(Some("   ".to_string()), true),
            Err(Some(
                "Clipboard is empty. Copy an item in-game first.".to_string()
            ))
        );
        assert_eq!(
            clipboard_outcome(Some("not an item".to_string()), true),
            Err(Some(
                "Clipboard does not contain a valid PoE2 item.".to_string()
            ))
        );
        // Silent mount paste never shows errors.
        assert_eq!(clipboard_outcome(None, false), Err(None));
        assert_eq!(
            clipboard_outcome(Some("not an item".to_string()), false),
            Err(None)
        );
    }

    #[test]
    fn clipboard_item_text_parses() {
        let item = clipboard_outcome(Some(ITEM_TEXT.to_string()), true).unwrap();
        assert_eq!(item.name, "Doom Loop");
        assert_eq!(item.base_type, "Gold Ring");
        assert_eq!(item.item_level, Some(80));
    }
}
