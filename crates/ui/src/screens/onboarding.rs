//! First-run onboarding (port of `UI/OnboardingView.swift`): fixed 480×520 window with the
//! title plate, automatic game discovery, manual path validation and the Continue footer.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;

use crate::backend::{BackendHandle, DiscoveryResult};
use crate::controls::{ButtonKind, PoButton, PoField};
use crate::primitives::{OrnamentRule, PoActivity, PoDiamond, SectionRule};

const INVALID_GAME_PATH: &str =
    "Invalid game path. Make sure it contains PathOfExile2.exe or similar.";
const COULD_NOT_VALIDATE: &str = "Could not validate the selected path.";
const INVALID_SELECTION: &str = "Invalid selection.";

/// `OnboardingView.scanForGames`: preselect the installation when discovery finds exactly one.
fn auto_select_result(results: &[DiscoveryResult]) -> Option<String> {
    match results {
        [only] => Some(only.game_path.clone()),
        _ => None,
    }
}

fn has_log_file(result: &DiscoveryResult) -> bool {
    result
        .log_path
        .as_deref()
        .is_some_and(|path| path.contains("Client.txt"))
}

fn path_basename(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
}

const ONBOARDING_STYLE: &str = r#"
.onboarding {
  display: flex;
  flex-direction: column;
  width: 480px;
  height: 520px;
  overflow: hidden;
  background: radial-gradient(circle 420px at center, #16120D 40px, #0C0A08 230px, #060504 420px);
}
.onboarding__title {
  flex: none;
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: 12px 28px 0;
}
.onboarding__title .ornament-rule {
  align-self: stretch;
}
.onboarding__brand {
  color: var(--accent);
  font-family: var(--font-serif);
  font-size: 26px;
  font-weight: 700;
  letter-spacing: 3px;
  line-height: 1.15;
}
.onboarding__subtitle {
  margin-top: 2px;
  color: var(--text-secondary);
  font-family: var(--font-serif);
  font-size: 12px;
  font-style: italic;
}
.onboarding__scroll {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  scrollbar-width: none;
}
.onboarding__scroll::-webkit-scrollbar {
  display: none;
}
.onboarding__content {
  display: flex;
  flex-direction: column;
  gap: 20px;
  padding: 16px;
}
.onboarding__scanning {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 16px;
  padding: 40px 0;
}
.onboarding__spinner {
  width: 9.6px;
  height: 9.6px;
  border-width: 1.8px;
}
.onboarding__scanning-title {
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 12px;
}
.onboarding__scanning-hint {
  color: var(--text-muted);
  font-family: var(--font-sans);
  font-size: 11px;
}
.onboarding__results {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.onboarding__card {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 6px;
  box-sizing: border-box;
  width: 100%;
  padding: 12px;
  border: 1px solid var(--border);
  border-radius: 3px;
  background: var(--surface);
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: default;
  transition:
    background-color 90ms ease-out,
    border-color 90ms ease-out;
}
.onboarding__card--selected {
  border-color: var(--accent);
  background: var(--surface-high);
}
.onboarding__card--selected::before {
  content: "";
  position: absolute;
  left: 0;
  top: 3px;
  bottom: 3px;
  width: 2px;
  background: var(--accent);
}
.onboarding__card-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
}
.onboarding__card-titles {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}
.onboarding__card-title {
  color: var(--text-primary);
  font-family: var(--font-sans);
  font-size: 12.5px;
  font-weight: 500;
}
.onboarding__card-prefix {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text-muted);
  font-family: var(--font-sans);
  font-size: 11px;
}
.onboarding__badges {
  display: flex;
  align-items: center;
  gap: 12px;
}
.onboarding__badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--text-secondary);
  font-family: var(--font-sans);
  font-size: 10px;
}
.onboarding__badge-diamond {
  color: var(--success);
}
.onboarding__no-results {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.onboarding__no-results-title {
  color: var(--text-secondary);
  font-family: var(--font-serif);
  font-size: 13px;
  font-weight: 600;
}
.onboarding__no-results-body {
  color: var(--text-muted);
  font-family: var(--font-sans);
  font-size: 11px;
  line-height: 1.4;
}
.onboarding__manual {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.onboarding__manual-row {
  display: flex;
  align-items: center;
  gap: 8px;
}
.onboarding__manual-field {
  flex: 1 1 0;
  min-width: 0;
}
.onboarding__error {
  padding: 0 16px;
  color: var(--corrupted);
  font-family: var(--font-sans);
  font-size: 11px;
  line-height: 1.35;
}
.onboarding__footer {
  flex: none;
  display: flex;
  align-items: center;
  box-sizing: border-box;
  height: 60px;
  padding: 0 20px;
  border-top: 1px solid var(--border-subtle);
  background: linear-gradient(var(--surface-high), var(--surface));
}
.onboarding__continue {
  flex: 1 1 auto;
  width: 100%;
}
.onboarding__card:focus-visible {
  outline: 1px solid var(--accent);
  outline-offset: 1px;
}
"#;

/// First-run onboarding screen. Scans for installations on mount, lets the user pick a
/// discovered install or validate a manual path, then persists the choice and switches the
/// shell via `on_complete`.
#[component]
pub fn OnboardingView(
    #[props(default)] backend: BackendHandle,
    #[props(default)] on_complete: EventHandler<()>,
) -> Element {
    let mut selected_path = use_signal(|| None::<String>);
    let mut discovered_results = use_signal(Vec::<DiscoveryResult>::new);
    let mut is_scanning = use_signal(|| true);
    let mut manual_path = use_signal(String::new);
    let mut validation_error = use_signal(|| None::<String>);
    let mut generation = use_signal(|| 0u64);

    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            let expected = generation() + 1;
            generation.set(expected);
            let backend = backend.clone();
            spawn(async move {
                let results = backend.0.rescan_games().await;
                if expected != generation() {
                    return;
                }
                let auto_selected = auto_select_result(&results);
                discovered_results.set(results);
                is_scanning.set(false);
                if let Some(path) = auto_selected {
                    selected_path.set(Some(path));
                }
            });
        });
    }

    let backend_validate = backend.clone();
    let on_validate = move |_| {
        let path = manual_path();
        let expected = generation() + 1;
        generation.set(expected);
        is_scanning.set(false);
        let backend = backend_validate.clone();
        spawn(async move {
            let result = backend.0.validate_game_path(path).await;
            if expected != generation() {
                return;
            }
            match result {
                Some(discovery) => {
                    selected_path.set(Some(discovery.game_path.clone()));
                    discovered_results.set(vec![discovery]);
                    validation_error.set(None);
                }
                None => {
                    validation_error.set(Some(INVALID_GAME_PATH.to_string()));
                    selected_path.set(None);
                }
            }
        });
    };

    let backend_browse = backend.clone();
    let on_browse = move |_| {
        let backend = backend_browse.clone();
        spawn(async move {
            let Some(folder) = backend.0.pick_folder().await else {
                return;
            };
            let expected = generation() + 1;
            generation.set(expected);
            is_scanning.set(false);
            manual_path.set(folder.clone());
            let result = backend.0.validate_game_path(folder).await;
            if expected != generation() {
                return;
            }
            match result {
                Some(discovery) => {
                    selected_path.set(Some(discovery.game_path.clone()));
                    discovered_results.set(vec![discovery]);
                    validation_error.set(None);
                }
                None => validation_error.set(Some(INVALID_GAME_PATH.to_string())),
            }
        });
    };

    let backend_continue = backend.clone();
    let on_continue = move |_| {
        let Some(path) = selected_path() else {
            return;
        };
        let expected = generation() + 1;
        generation.set(expected);
        let backend = backend_continue.clone();
        spawn(async move {
            let result = backend.0.validate_game_path(path).await;
            if expected != generation() {
                return;
            }
            let Some(discovery) = result else {
                validation_error.set(Some(INVALID_SELECTION.to_string()));
                return;
            };
            match backend.0.complete_onboarding(discovery).await {
                Ok(()) => on_complete.call(()),
                Err(error) => validation_error.set(Some(error)),
            }
        });
    };

    let scanning = is_scanning();
    let results = discovered_results();
    let has_results = !results.is_empty();
    let selected = selected_path();
    let can_continue = selected.is_some();

    let discovered_cards: Vec<Element> = results
        .iter()
        .map(|result| {
            let is_selected = selected.as_deref() == Some(result.game_path.as_str());
            let card_class = if is_selected {
                "onboarding__card onboarding__card--selected"
            } else {
                "onboarding__card"
            };
            let title = path_basename(&result.game_path).to_string();
            let subtitle = match result.prefix_path.as_deref() {
                Some(prefix) => format!("Prefix: {prefix}"),
                None => result.game_path.clone(),
            };
            let diamond_color = if is_selected {
                "var(--accent)"
            } else {
                "var(--text-muted)"
            };
            let mut badges: Vec<&'static str> = vec!["Game found"];
            if has_log_file(result) {
                badges.push("Log found");
            }
            // The wire `DiscoveryResult` has no `configPath`, so a Config badge cannot be
            // derived (reported as an api mismatch).
            let badge_nodes: Vec<Element> = badges
                .into_iter()
                .map(|label| {
                    rsx! {
                        span { class: "onboarding__badge",
                            PoDiamond {
                                size: 4.0,
                                class: "onboarding__badge-diamond".to_string(),
                            }
                            span { "{label}" }
                        }
                    }
                })
                .collect();
            let path = result.game_path.clone();
            let backend_pick = backend.clone();
            let onclick = move |_| {
                selected_path.set(Some(path.clone()));
                validation_error.set(None);
                let expected = generation() + 1;
                generation.set(expected);
                let backend = backend_pick.clone();
                let path = path.clone();
                spawn(async move {
                    let valid = backend.0.validate_game_path(path).await;
                    if expected != generation() {
                        return;
                    }
                    if valid.is_none() {
                        validation_error.set(Some(COULD_NOT_VALIDATE.to_string()));
                    }
                });
            };
            rsx! {
                button {
                    key: "{result.game_path}",
                    r#type: "button",
                    class: "{card_class}",
                    "aria-pressed": if is_selected { "true" } else { "false" },
                    onclick,
                    div { class: "onboarding__card-head",
                        div { class: "onboarding__card-titles",
                            span { class: "onboarding__card-title", "{title}" }
                            span { class: "onboarding__card-prefix", "{subtitle}" }
                        }
                        PoDiamond { size: 4.0, color: diamond_color.to_string() }
                    }
                    div { class: "onboarding__badges",
                        for node in badge_nodes {
                            {node}
                        }
                    }
                }
            }
        })
        .collect();

    let scan_block: Element = if scanning {
        rsx! {
            div { class: "onboarding__scanning", role: "status", "aria-live": "polite",
                PoActivity { class: "onboarding__spinner".to_string() }
                span { class: "onboarding__scanning-title", "Looking for Path of Exile 2..." }
                span {
                    class: "onboarding__scanning-hint",
                    "Searching NivoVK prefixes and Steam libraries"
                }
            }
        }
    } else if has_results {
        rsx! {
            div { class: "onboarding__results",
                SectionRule { title: "Discovered Installations" }
                for card in discovered_cards {
                    {card}
                }
            }
        }
    } else {
        rsx! {
            div { class: "onboarding__no-results",
                span { class: "onboarding__no-results-title", "No installations found automatically" }
                span {
                    class: "onboarding__no-results-body",
                    "Make sure Path of Exile 2 is installed in your NivoVK prefix or enter the path manually below."
                }
            }
        }
    };

    let validation: Element = match validation_error() {
        Some(message) => rsx! {
            div { class: "onboarding__error", role: "status", "aria-live": "polite", "{message}" }
        },
        None => rsx! {},
    };

    rsx! {
        style { dangerous_inner_html: ONBOARDING_STYLE }
        div { class: "onboarding",
            div { class: "onboarding__title", "data-tauri-drag-region": "true",
                OrnamentRule {}
                span { class: "onboarding__brand", "POE2HOLDER" }
                span { class: "onboarding__subtitle", "Path of Exile 2 companion" }
                OrnamentRule {}
            }

            div { class: "onboarding__scroll",
                div { class: "onboarding__content",
                    {scan_block}

                    div { class: "onboarding__manual",
                        SectionRule { title: "Manual Path" }
                        div { class: "onboarding__manual-row",
                            PoField {
                                aria_label: "Manual Path",
                                value: manual_path(),
                                placeholder: "e.g. ~/Library/Application Support/NivoVK/prefix/drive_c/.../Path of Exile 2",
                                class: "onboarding__manual-field",
                                oninput: move |value| manual_path.set(value),
                            }
                            PoButton {
                                kind: ButtonKind::Secondary,
                                onclick: on_browse,
                                "Browse..."
                            }
                        }
                        div { class: "onboarding__manual-row",
                            PoButton {
                                kind: ButtonKind::Secondary,
                                onclick: on_validate,
                                "Validate"
                            }
                        }
                    }

                    {validation}
                }
            }

            div { class: "onboarding__footer",
                PoButton {
                    kind: ButtonKind::Primary,
                    class: "onboarding__continue".to_string(),
                    disabled: !can_continue,
                    onclick: on_continue,
                    "Continue"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn discovery(game_path: &str) -> DiscoveryResult {
        DiscoveryResult {
            game_path: game_path.to_string(),
            log_path: Some(format!("{game_path}/logs/Client.txt")),
            prefix_path: Some("/prefix".to_string()),
            config_path: None,
            executable: String::new(),
            display_name: String::new(),
        }
    }

    #[test]
    fn single_result_is_auto_selected() {
        assert_eq!(auto_select_result(&[]), None);
        assert_eq!(
            auto_select_result(&[discovery("/games/PoE2")]).as_deref(),
            Some("/games/PoE2")
        );
        assert_eq!(
            auto_select_result(&[discovery("/a"), discovery("/b")]),
            None
        );
    }

    #[test]
    fn log_badge_requires_client_txt() {
        let with_log = discovery("/games/PoE2");
        assert!(has_log_file(&with_log));
        let mut without_log = discovery("/games/PoE2");
        without_log.log_path = None;
        assert!(!has_log_file(&without_log));
        let mut other_log = discovery("/games/PoE2");
        other_log.log_path = Some("/games/PoE2/logs/Other.txt".to_string());
        assert!(!has_log_file(&other_log));
    }

    #[test]
    fn path_basename_for_cards() {
        assert_eq!(path_basename("/Games/Path of Exile 2/"), "Path of Exile 2");
        assert_eq!(path_basename("Path of Exile 2"), "Path of Exile 2");
    }
}
