//! Reliquary controls (port of the input / button / tab / select / modal parts of
//! `UI/DesignSystem.swift`).

use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::prelude::*;
use serde::Deserialize;

use crate::icons::{Icon, Icons};
use crate::primitives::SectionRule;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn next_id(prefix: &str) -> String {
    format!("{prefix}-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
}

/// `PoButtonKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonKind {
    #[default]
    Primary,
    Secondary,
    Quiet,
    Destructive,
}

impl ButtonKind {
    fn class(self) -> &'static str {
        match self {
            Self::Primary => "po-btn--primary",
            Self::Secondary => "po-btn--secondary",
            Self::Quiet => "po-btn--quiet",
            Self::Destructive => "po-btn--destructive",
        }
    }
}

/// Reliquary button (`PoButtonStyle`). Native `<button>`; `disabled` suppresses clicks.
#[component]
pub fn PoButton(
    #[props(default)] kind: ButtonKind,
    #[props(default)] compact: bool,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
    #[props(default)] aria_label: Option<String>,
    #[props(default)] onclick: EventHandler<MouseEvent>,
    children: Element,
) -> Element {
    let kind_class = kind.class();
    let compact_class = if compact { "po-btn--compact" } else { "" };
    rsx! {
        button {
            r#type: "button",
            class: "po-btn {kind_class} {compact_class} {class}",
            disabled,
            "aria-label": aria_label,
            onclick: move |e| onclick.call(e),
            {children}
        }
    }
}

/// Single-line text input in the Reliquary well style (`PoField`).
#[component]
pub fn PoField(
    #[props(default)] aria_label: String,
    #[props(default)] value: String,
    #[props(default)] placeholder: String,
    #[props(default)] numeric: bool,
    #[props(default)] class: String,
    oninput: EventHandler<String>,
) -> Element {
    let numeric_class = if numeric { "po-field--numeric" } else { "" };
    rsx! {
        div { class: "po-field po-well {numeric_class} {class}",
            input {
                r#type: "text",
                class: "po-field__input",
                value: "{value}",
                placeholder: "{placeholder}",
                "aria-label": "{aria_label}",
                autocomplete: "off",
                spellcheck: "false",
                oninput: move |e| oninput.call(e.value()),
            }
        }
    }
}

/// Multi-line text input in the Reliquary well style (`PoTextEditor`).
#[component]
pub fn PoTextEditor(
    #[props(default)] value: String,
    #[props(default)] placeholder: String,
    #[props(default = 64.0)] min_height: f64,
    #[props(default)] aria_label: String,
    #[props(default)] class: String,
    oninput: EventHandler<String>,
) -> Element {
    rsx! {
        div { class: "po-editor po-well {class}",
            textarea {
                class: "po-editor__input",
                style: "min-height: {min_height}px;",
                value: "{value}",
                placeholder: "{placeholder}",
                "aria-label": "{aria_label}",
                spellcheck: "false",
                oninput: move |e| oninput.call(e.value()),
            }
        }
    }
}

/// 16×16 checkbox socket visual (`PoCheckboxView`); the clickable row carries the
/// `role="checkbox"` / `aria-checked` state.
#[component]
pub fn PoCheckbox(#[props(default)] checked: bool, #[props(default)] class: String) -> Element {
    let on = if checked { "po-checkbox--on" } else { "" };
    rsx! {
        span { class: "po-checkbox {on} {class}", "aria-hidden": "true" }
    }
}

/// One tab in [`PoTabs`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabDef {
    pub id: String,
    pub title: String,
}

impl TabDef {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
        }
    }
}

/// Equal-width always-mounted tab strip (`PoTabs`): gold underline + diamond on the
/// selected tab, arrow-key navigation, APG `tablist` / `tab` roles.
#[component]
pub fn PoTabs(
    tabs: Vec<TabDef>,
    selected: String,
    onchange: EventHandler<String>,
    #[props(default = 40.0)] height: f64,
    #[props(default)] aria_label: String,
) -> Element {
    let ids: Vec<String> = tabs.iter().map(|t| t.id.clone()).collect();
    let selected_for_keys = selected.clone();
    let items: Vec<Element> = tabs
        .into_iter()
        .map(|tab| {
            let is_selected = tab.id == selected;
            let tab_id = tab.id.clone();
            let tab_id_attr = format!("po-tab-{}", tab.id);
            let panel_attr = format!("tabpanel-{}", tab.id);
            let click_id = tab.id.clone();
            let title = tab.title;
            let ids_for_keys = ids.clone();
            let selected_for_click = selected_for_keys.clone();
            let onkeydown = move |e: KeyboardEvent| {
                if ids_for_keys.is_empty() {
                    return;
                }
                let idx = ids_for_keys
                    .iter()
                    .position(|id| *id == selected_for_click)
                    .unwrap_or(0) as i32;
                let len = ids_for_keys.len() as i32;
                let next = match e.key() {
                    Key::ArrowRight => Some((idx + 1).rem_euclid(len) as usize),
                    Key::ArrowLeft => Some((idx - 1).rem_euclid(len) as usize),
                    Key::Home => Some(0),
                    Key::End => Some(ids_for_keys.len() - 1),
                    _ => None,
                };
                if let Some(next) = next {
                    e.prevent_default();
                    onchange.call(ids_for_keys[next].clone());
                }
            };
            rsx! {
                button {
                    key: "{tab_id}",
                    id: "{tab_id_attr}",
                    r#type: "button",
                    class: "po-tab",
                    role: "tab",
                    "aria-selected": if is_selected { "true" } else { "false" },
                    "aria-controls": "{panel_attr}",
                    tabindex: if is_selected { "0" } else { "-1" },
                    style: "height: {height}px;",
                    onclick: move |_| onchange.call(click_id.clone()),
                    onkeydown: onkeydown,
                    "{title}"
                }
            }
        })
        .collect();
    rsx! {
        div {
            class: "po-tabs",
            role: "tablist",
            "aria-label": "{aria_label}",
            style: "height: {height}px;",
            for item in items {
                {item}
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MenuRect {
    left: f64,
    top: f64,
    bottom: f64,
    width: f64,
    viewport_height: f64,
    viewport_width: f64,
}

/// Single-select dropdown (`PoSelect`). The menu is `position: fixed` and placed from the
/// trigger's `getBoundingClientRect()` (measured in JS), flipped/clamped to the viewport —
/// it never renders inside an overflow-clipping scroll container.
#[component]
pub fn PoSelect(
    #[props(default)] options: Vec<String>,
    /// Optional display labels parallel to `options` (value != label, e.g. trade status ids).
    #[props(default)] labels: Vec<String>,
    /// Trigger label override (falls back to `labels` / `value`).
    #[props(default)] display: String,
    #[props(default)] value: String,
    #[props(default)] disabled: bool,
    onchange: EventHandler<String>,
    #[props(default)] aria_label: String,
    #[props(default)] class: String,
) -> Element {
    let mut open = use_signal(|| false);
    let mut rect = use_signal(|| None::<MenuRect>);
    let id = use_hook(|| next_id("po-select"));
    let menu_id = format!("{id}-menu");

    let toggle_id = id.clone();
    let toggle = move |_| {
        if disabled {
            return;
        }
        let opening = !open();
        open.set(opening);
        if opening {
            let target = toggle_id.clone();
            spawn(async move {
                let js = format!(
                    r#"const el = document.getElementById("{target}");
if (el) {{
  const r = el.getBoundingClientRect();
  dioxus.send({{ left: r.left, top: r.top, bottom: r.bottom, width: r.width, viewportHeight: window.innerHeight, viewportWidth: window.innerWidth }});
}}"#
                );
                let mut eval = document::eval(&js);
                if let Ok(r) = eval.recv::<MenuRect>().await {
                    rect.set(Some(r));
                }
            });
        }
    };

    let options_for_keys = options.clone();
    let value_for_keys = value.clone();
    let onkeydown = move |e: KeyboardEvent| match e.key() {
        Key::ArrowDown | Key::ArrowUp => {
            if disabled || options_for_keys.is_empty() {
                return;
            }
            e.prevent_default();
            let idx = options_for_keys
                .iter()
                .position(|o| *o == value_for_keys)
                .unwrap_or(0) as i32;
            let delta = if e.key() == Key::ArrowDown { 1 } else { -1 };
            let next = (idx + delta).rem_euclid(options_for_keys.len() as i32) as usize;
            onchange.call(options_for_keys[next].clone());
        }
        Key::Escape => {
            if open() {
                e.prevent_default();
                open.set(false);
            }
        }
        _ => {}
    };

    let label_for = |index: usize, option: &str| -> String {
        labels
            .get(index)
            .cloned()
            .unwrap_or_else(|| option.to_string())
    };
    let trigger_text = if !display.is_empty() {
        display.clone()
    } else if let Some(index) = options.iter().position(|o| *o == value) {
        label_for(index, &value)
    } else {
        value.clone()
    };
    let menu = if open() {
        let longest = options
            .iter()
            .enumerate()
            .map(|(i, o)| label_for(i, o).chars().count())
            .max()
            .unwrap_or(0);
        let min_w = ((longest as f64) * 8.0 + 24.0).max(120.0);
        let list_h = ((options.len() as f64) * 26.0).min(240.0);
        let (left, top, width) = match rect() {
            None => (8.0, 40.0, min_w),
            Some(r) => {
                let width = r.width.max(min_w);
                let left = if r.left + width > r.viewport_width - 4.0 {
                    (r.viewport_width - width - 8.0).max(8.0)
                } else {
                    r.left
                };
                let top = if r.bottom + list_h + 4.0 <= r.viewport_height {
                    r.bottom + 2.0
                } else {
                    (r.top - list_h - 2.0).max(4.0)
                };
                (left, top, width)
            }
        };
        let style = format!("left: {left}px; top: {top}px; width: {width}px;");
        let option_nodes: Vec<Element> = options
            .iter()
            .enumerate()
            .map(|(index, option)| {
                let is_selected = *option == value;
                let opt_key = option.clone();
                let opt_value = option.clone();
                let opt_title = label_for(index, option);
                rsx! {
                    button {
                        key: "{opt_key}",
                        r#type: "button",
                        class: "po-select__option",
                        role: "option",
                        "aria-selected": if is_selected { "true" } else { "false" },
                        onclick: move |_| {
                            if disabled {
                                return;
                            }
                            onchange.call(opt_value.clone());
                            open.set(false);
                        },
                        span {
                            class: "po-select__option-diamond",
                            style: if is_selected { "visibility: visible;" } else { "visibility: hidden;" },
                        }
                        span { class: "po-select__option-label", "{opt_title}" }
                    }
                }
            })
            .collect();
        rsx! {
            div { class: "po-select__backdrop", onclick: move |_| open.set(false) }
            div {
                id: "{menu_id}",
                class: "po-select__menu",
                role: "listbox",
                "aria-label": "{aria_label}",
                style: "{style}",
                for node in option_nodes {
                    {node}
                }
            }
        }
    } else {
        rsx! {}
    };

    let chevron_class = if open() {
        "po-select__chevron po-select__chevron--open"
    } else {
        "po-select__chevron"
    };
    rsx! {
        div { class: "po-select {class}",
            button {
                id: "{id}",
                r#type: "button",
                class: "po-select__trigger po-well",
                role: "combobox",
                "aria-haspopup": "listbox",
                "aria-expanded": if open() { "true" } else { "false" },
                "aria-controls": "{menu_id}",
                "aria-label": "{aria_label}",
                disabled,
                onclick: toggle,
                onkeydown: onkeydown,
                span { class: "po-select__value", "{trigger_text}" }
                Icon { name: Icons::ChevronDown, size: 10, class: chevron_class.to_string() }
            }
            {menu}
        }
    }
}

/// Confirmation modal (`poModal`): 360px poPanel card over a 65% scrim.
/// Escape, scrim click and Cancel call `oncancel`; focus is trapped in the card and restored
/// to the opener on close. The caller closes the modal from `onconfirm` / `oncancel`.
#[component]
pub fn PoModal(
    open: bool,
    title: String,
    #[props(default)] message: String,
    #[props(default = "Confirm".to_string())] confirm_label: String,
    #[props(default)] destructive: bool,
    onconfirm: EventHandler<()>,
    oncancel: EventHandler<()>,
) -> Element {
    if !open {
        return rsx! {};
    }
    rsx! {
        ModalDialog { title, message, confirm_label, destructive, onconfirm, oncancel }
    }
}

#[component]
fn ModalDialog(
    title: String,
    message: String,
    confirm_label: String,
    destructive: bool,
    onconfirm: EventHandler<()>,
    oncancel: EventHandler<()>,
) -> Element {
    let id = use_hook(|| next_id("po-modal"));
    let title_id = format!("{id}-title");
    let effect_id = id.clone();

    use_effect(move || {
        let target = effect_id.clone();
        spawn(async move {
            // Focus trap + focus restore live on the dialog element, so they clean up when
            // Dioxus removes the card from the DOM.
            let js = format!(
                r#"const dlg = document.getElementById("{target}");
const prev = document.activeElement;
if (dlg) {{
  const sel = 'button:not([disabled]), [href], input, select, textarea, [tabindex]:not([tabindex="-1"])';
  const first = dlg.querySelector(sel) || dlg;
  try {{ first.focus(); }} catch (e) {{}}
  dlg.addEventListener('keydown', (e) => {{
    if (e.key === 'Escape') {{ e.preventDefault(); e.stopPropagation(); dioxus.send('cancel'); return; }}
    if (e.key !== 'Tab') return;
    const f = Array.from(dlg.querySelectorAll(sel));
    if (!f.length) {{ e.preventDefault(); return; }}
    const a = f[0], z = f[f.length - 1];
    if (e.shiftKey && (document.activeElement === a || !dlg.contains(document.activeElement))) {{ e.preventDefault(); z.focus(); }}
    else if (!e.shiftKey && document.activeElement === z) {{ e.preventDefault(); a.focus(); }}
  }});
  const obs = new MutationObserver(() => {{
    if (!dlg.isConnected) {{
      obs.disconnect();
      if (prev && prev.focus) {{ try {{ prev.focus(); }} catch (e) {{}} }}
    }}
  }});
  obs.observe(document.body, {{ childList: true, subtree: true }});
}}
for (;;) {{
  try {{
    const m = await dioxus.recv();
    if (m === 'cancel') {{ dioxus.send('closed'); break; }}
  }} catch (e) {{ break; }}
}}"#
            );
            let mut eval = document::eval(&js);
            loop {
                match eval.recv::<String>().await {
                    Ok(msg) if msg == "cancel" => {
                        oncancel.call(());
                        break;
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        });
    });

    rsx! {
        div { class: "po-modal", onclick: move |_| oncancel.call(()),
            div {
                id: "{id}",
                class: "po-modal__card po-panel",
                role: "dialog",
                "aria-modal": "true",
                "aria-labelledby": "{title_id}",
                tabindex: "-1",
                onclick: move |e| e.stop_propagation(),
                SectionRule { title: title, title_id: Some(title_id.clone()) }
                if !message.is_empty() {
                    p { class: "po-modal__message", "{message}" }
                }
                div { class: "po-modal__actions",
                    PoButton {
                        kind: ButtonKind::Secondary,
                        compact: true,
                        onclick: move |_| oncancel.call(()),
                        "Cancel"
                    }
                    PoButton {
                        kind: if destructive { ButtonKind::Destructive } else { ButtonKind::Primary },
                        compact: true,
                        onclick: move |_| onconfirm.call(()),
                        "{confirm_label}"
                    }
                }
            }
        }
    }
}

/// Web-safe delay used for copy-confirmation timers (no extra timer dependency).
/// Outside the webview this resolves immediately.
pub(crate) async fn sleep_ms(ms: u64) {
    let js = format!("await new Promise((resolve) => setTimeout(() => resolve(null), {ms}));");
    let eval = document::eval(&js);
    let _ = eval.await;
}
