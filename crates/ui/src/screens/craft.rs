//! Craft tab (port of `UI/CraftView.swift`): paste → recipe filtering → plan checklist + cost.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use poe2holder_core::craft::matching_recipes;
use poe2holder_core::{CraftPlan, CraftRecipe, CraftStep, ItemParser, ParsedItem};

use crate::backend::BackendHandle;
use crate::controls::{ButtonKind, PoButton};
use crate::icons::{Icon, Icons};
use crate::item_kit::{format_price, rarity_color, PoEmptyState, PoErrorBanner};
use crate::primitives::SectionRule;
use crate::screens::SETTINGS_LEAGUE;

/// Recipes shown for the current input: every recipe when nothing is parsed, otherwise the
/// core matcher against the parsed item.
fn craft_recipes_for(recipes: &[CraftRecipe], item: Option<&ParsedItem>) -> Vec<CraftRecipe> {
    match item {
        Some(item) => matching_recipes(recipes, item),
        None => recipes.to_vec(),
    }
}

fn toggle_step(plan: &mut CraftPlan, order: i32) {
    if !plan.progress.remove(&order) {
        plan.progress.insert(order);
    }
}

/// Generation guard for `craft_cost`: apply only when neither the recipe nor the generation
/// changed while the estimate was in flight.
fn cost_still_valid(
    generation: u64,
    current_generation: u64,
    selected: Option<&CraftRecipe>,
    recipe_id: &str,
) -> bool {
    generation == current_generation
        && selected.map(|recipe| recipe.id.as_str()) == Some(recipe_id)
}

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

#[derive(Clone, Copy)]
struct CraftState {
    parsed_item: Signal<Option<ParsedItem>>,
    error_message: Signal<Option<String>>,
    all_recipes: Signal<Vec<CraftRecipe>>,
    selected_recipe: Signal<Option<CraftRecipe>>,
    craft_plan: Signal<Option<CraftPlan>>,
    total_cost: Signal<Option<f64>>,
    unpriced_actions: Signal<Vec<String>>,
    cost_generation: Signal<u64>,
    league: Signal<String>,
}

impl CraftState {
    /// Clear recipe detail + cost and invalidate any in-flight cost calculation.
    fn reset_selection(self) {
        let mut selected_recipe = self.selected_recipe;
        let mut craft_plan = self.craft_plan;
        let mut total_cost = self.total_cost;
        let mut unpriced_actions = self.unpriced_actions;
        let mut cost_generation = self.cost_generation;
        let generation = *cost_generation.peek() + 1;
        cost_generation.set(generation);
        selected_recipe.set(None);
        craft_plan.set(None);
        total_cost.set(None);
        unpriced_actions.set(Vec::new());
    }

    fn clear(self) {
        let mut parsed_item = self.parsed_item;
        let mut error_message = self.error_message;
        parsed_item.set(None);
        error_message.set(None);
        self.reset_selection();
    }

    fn paste(self, backend: &BackendHandle, show_errors: bool) {
        let backend = backend.clone();
        spawn(async move {
            let text = backend.0.read_clipboard_text().await;
            match clipboard_outcome(text, show_errors) {
                Ok(item) => {
                    let mut parsed_item = self.parsed_item;
                    let mut error_message = self.error_message;
                    parsed_item.set(Some(item));
                    error_message.set(None);
                    self.reset_selection();
                }
                Err(Some(message)) => {
                    let mut error_message = self.error_message;
                    error_message.set(Some(message));
                }
                Err(None) => {}
            }
        });
    }

    fn select_recipe(self, recipe: CraftRecipe, backend: &BackendHandle) {
        let mut selected = self.selected_recipe;
        selected.set(Some(recipe.clone()));
        let mut plan = self.craft_plan;
        plan.set(Some(CraftPlan {
            recipe: recipe.clone(),
            progress: HashSet::new(),
            total_chaos_cost: None,
            note: None,
        }));
        self.refresh_cost(backend, recipe.id);
    }

    fn refresh_cost(self, backend: &BackendHandle, recipe_id: String) {
        let backend = backend.clone();
        let selected_recipe = self.selected_recipe;
        let mut total_cost = self.total_cost;
        let mut unpriced_actions = self.unpriced_actions;
        let mut cost_generation = self.cost_generation;
        let league_signal = self.league;
        let generation = *cost_generation.peek() + 1;
        cost_generation.set(generation);
        total_cost.set(None);
        unpriced_actions.set(Vec::new());
        let league = league_signal.peek().clone();

        spawn(async move {
            let estimate = backend.0.craft_cost(recipe_id.clone(), league).await;
            if !cost_still_valid(
                generation,
                cost_generation(),
                selected_recipe().as_ref(),
                &recipe_id,
            ) {
                return;
            }
            total_cost.set(Some(estimate.chaos));
            unpriced_actions.set(estimate.unpriced_actions);
        });
    }

    fn toggle_step(self, order: i32) {
        let mut craft_plan = self.craft_plan;
        let Some(mut plan) = craft_plan() else {
            return;
        };
        toggle_step(&mut plan, order);
        craft_plan.set(Some(plan));
    }
}

fn step_preview(step: &CraftStep) -> Element {
    let action = step.display_action();
    let note = step.note.clone();
    rsx! {
        div { key: "{step.id()}", class: "craft__step-preview",
            span { class: "craft__step-order", "{step.order}." }
            span { class: "craft__step-action", "{action}" }
            span { class: "craft__step-qty", "×{step.quantity}" }
            if let Some(note) = note {
                span { class: "craft__step-note", "— {note}" }
            }
        }
    }
}

fn item_header(item: &ParsedItem) -> Element {
    let ink = rarity_color(item.rarity);
    let name = item.name.clone();
    let base_type = item.base_type.clone();
    let show_base_type = base_type != name;
    rsx! {
        div { class: "craft__item-header",
            span { class: "craft__item-name", style: "color: {ink};", "{name}" }
            if show_base_type {
                span { class: "craft__item-base", "{base_type}" }
            }
            if let Some(ilvl) = item.item_level {
                span { class: "craft__item-ilvl", "iLvl: {ilvl}" }
            }
        }
    }
}

#[component]
fn RecipeListView(recipes: Vec<CraftRecipe>, on_select: EventHandler<CraftRecipe>) -> Element {
    let cards: Vec<Element> = recipes
        .iter()
        .map(|recipe| {
            let steps: Vec<Element> = recipe.steps.iter().map(step_preview).collect();
            let recipe_for_click = recipe.clone();
            let name = recipe.name.clone();
            let description = recipe.description.clone();
            let notes = recipe.notes.clone();
            rsx! {
                div { key: "{recipe.id}", class: "po-panel craft__card",
                    div { class: "craft__card-head",
                        div { class: "craft__card-names",
                            span { class: "craft__card-name", "{name}" }
                            span { class: "craft__card-desc", "{description}" }
                        }
                    }
                    for step in steps {
                        {step}
                    }
                    if let Some(notes) = notes {
                        span { class: "craft__notes", "{notes}" }
                    }
                    PoButton {
                        kind: ButtonKind::Secondary,
                        class: "craft__use".to_string(),
                        onclick: move |_| on_select.call(recipe_for_click.clone()),
                        Icon { name: Icons::Checkmark, size: 13 }
                        "Use This Recipe"
                    }
                }
            }
        })
        .collect();
    rsx! {
        div { class: "craft__list",
            SectionRule { title: "Matching Recipes".to_string() }
            for card in cards {
                {card}
            }
        }
    }
}

#[component]
fn RecipeDetailView(
    recipe: CraftRecipe,
    plan: CraftPlan,
    total_cost: Option<f64>,
    unpriced_actions: Vec<String>,
    on_back: EventHandler<()>,
    on_toggle_step: EventHandler<i32>,
) -> Element {
    let name = recipe.name.clone();
    let description = recipe.description.clone();
    let notes = recipe.notes.clone();
    let cost_text = total_cost
        .filter(|cost| *cost > 0.0)
        .map(|cost| format!("{} chaos", format_price(cost)));
    let unpriced_note = if unpriced_actions.is_empty() {
        None
    } else {
        Some(format!(
            "Partial estimate — unpriced: {}",
            unpriced_actions.join(", ")
        ))
    };
    let complete = plan.is_complete();

    let steps: Vec<Element> = recipe
        .steps
        .iter()
        .map(|step| {
            let order = step.order;
            let done = plan.progress.contains(&order);
            let action = step.display_action();
            let note = step.note.clone();
            let toggle_class = if done {
                "craft-step__toggle craft-step__toggle--done"
            } else {
                "craft-step__toggle"
            };
            let action_class = if done {
                "craft-step__action craft-step__action--done"
            } else {
                "craft-step__action"
            };
            let aria_label = format!("Step {order}: {action}");
            rsx! {
                div { key: "{order}", class: "craft-step",
                    button {
                        r#type: "button",
                        class: "{toggle_class}",
                        role: "checkbox",
                        "aria-checked": if done { "true" } else { "false" },
                        "aria-label": "{aria_label}",
                        onclick: move |_| on_toggle_step.call(order),
                        Icon {
                            name: if done { Icons::CheckmarkCircleFill } else { Icons::Circle },
                            size: 20,
                        }
                    }
                    div { class: "craft-step__body",
                        span { class: "{action_class}", "{action}" }
                        div { class: "craft-step__meta",
                            span { class: "craft-step__qty", "×{step.quantity}" }
                            if let Some(note) = note {
                                span { class: "craft-step__note", "— {note}" }
                            }
                        }
                    }
                }
            }
        })
        .collect();

    rsx! {
        div { class: "craft__detail",
            PoButton {
                kind: ButtonKind::Quiet,
                class: "craft__back".to_string(),
                onclick: move |_| on_back.call(()),
                Icon { name: Icons::ChevronLeft, size: 13 }
                "Back to Recipes"
            }
            span { class: "craft__detail-name", "{name}" }
            span { class: "craft__detail-desc", "{description}" }
            if let Some(cost_text) = cost_text {
                div { class: "craft__cost",
                    span { class: "craft__cost-label", "Estimated Cost:" }
                    span { class: "craft__cost-value", "{cost_text}" }
                }
            }
            if let Some(unpriced_note) = unpriced_note {
                span { class: "craft__unpriced", "{unpriced_note}" }
            }
            SectionRule { title: "Steps".to_string() }
            for step in steps {
                {step}
            }
            if complete {
                div { class: "craft__complete",
                    span { class: "craft__complete-icon",
                        Icon { name: Icons::CheckmarkSealFill, size: 34 }
                    }
                    span { class: "craft__complete-text", "Craft Complete!" }
                }
            }
            if let Some(notes) = notes {
                span { class: "craft__notes", "{notes}" }
            }
        }
    }
}

/// Craft tab: fixed action header above the scroll. Loads recipes once, filters live and prices
/// the selected recipe asynchronously.
#[component]
pub fn CraftTab(#[props(default)] backend: BackendHandle) -> Element {
    let parsed_item = use_signal(|| None::<ParsedItem>);
    let error_message = use_signal(|| None::<String>);
    let all_recipes = use_signal(Vec::<CraftRecipe>::new);
    let selected_recipe = use_signal(|| None::<CraftRecipe>);
    let craft_plan = use_signal(|| None::<CraftPlan>);
    let total_cost = use_signal(|| None::<f64>);
    let unpriced_actions = use_signal(Vec::<String>::new);
    let cost_generation = use_signal(|| 0u64);
    let league = use_signal(|| SETTINGS_LEAGUE().unwrap_or_else(|| "Standard".to_string()));

    let state = CraftState {
        parsed_item,
        error_message,
        all_recipes,
        selected_recipe,
        craft_plan,
        total_cost,
        unpriced_actions,
        cost_generation,
        league,
    };

    {
        let initialized = use_hook(|| Rc::new(Cell::new(false)));
        let backend = backend.clone();
        use_effect(move || {
            if initialized.replace(true) {
                return;
            }
            let backend = backend.clone();
            spawn(async move {
                let recipes = backend.0.craft_recipes().await;
                let mut all_recipes = state.all_recipes;
                all_recipes.set(recipes);
                state.paste(&backend, false);
            });
        });
    }

    let cost_backend = backend.clone();
    use_effect(move || {
        if let Some(next) = SETTINGS_LEAGUE() {
            if next != *state.league.peek() {
                let mut league_signal = state.league;
                league_signal.set(next);
                if let Some(recipe) = state.selected_recipe.peek().as_ref() {
                    state.refresh_cost(&cost_backend, recipe.id.clone());
                }
            }
        }
    });

    let item = parsed_item();
    let error = error_message();
    let recipes = craft_recipes_for(&all_recipes(), item.as_ref());
    let plan = craft_plan();
    let selected = selected_recipe();

    let on_clear = move |_| state.clear();
    let backend_paste = backend.clone();
    let on_paste = move |_| state.paste(&backend_paste, true);
    let on_back = move |_| state.reset_selection();
    let on_toggle_step = move |order: i32| state.toggle_step(order);

    let backend_list = backend.clone();
    let on_select_list = move |recipe: CraftRecipe| state.select_recipe(recipe, &backend_list);
    let backend_browse = backend.clone();
    let on_select_browse = move |recipe: CraftRecipe| state.select_recipe(recipe, &backend_browse);

    let content: Element = if let (Some(plan), Some(recipe)) = (plan, selected) {
        rsx! {
            RecipeDetailView {
                recipe,
                plan,
                total_cost: total_cost(),
                unpriced_actions: unpriced_actions(),
                on_back,
                on_toggle_step,
            }
        }
    } else if item.is_some() {
        if recipes.is_empty() {
            rsx! {
                PoEmptyState {
                    message: "No matching recipes for this item type".to_string(),
                    class: "craft__no-match".to_string(),
                }
            }
        } else {
            rsx! { RecipeListView { recipes, on_select: on_select_list } }
        }
    } else {
        rsx! {
            div { class: "craft__empty",
                PoEmptyState {
                    message: "Paste an item to find matching crafting recipes".to_string(),
                    hint: "Or browse all recipes below — paste is optional".to_string(),
                }
            }
            if !recipes.is_empty() {
                div { class: "craft__browse",
                    RecipeListView { recipes, on_select: on_select_browse }
                }
            }
        }
    };

    let header: Element = match &item {
        Some(item) => item_header(item),
        None => rsx! {},
    };

    rsx! {
        div { class: "craft",
            div { class: "craft__header",
                PoButton {
                    kind: ButtonKind::Quiet,
                    compact: true,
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
            div { class: "craft__scroll",
                div { class: "craft__content",
                    if let Some(message) = error {
                        PoErrorBanner { message }
                    }
                    {header}
                    {content}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use poe2holder_core::craft::default_recipes;
    use poe2holder_core::Rarity;

    fn plan_for(recipe: CraftRecipe) -> CraftPlan {
        CraftPlan {
            recipe,
            progress: HashSet::new(),
            total_chaos_cost: None,
            note: None,
        }
    }

    #[test]
    fn craft_recipes_filter_against_default_recipes_by_base_type() {
        let recipes = default_recipes();
        assert_eq!(craft_recipes_for(&recipes, None).len(), recipes.len());

        // Default recipes match by rarity; a rare base stays eligible for the rare recipes.
        let rare_ring = ParsedItem::new(Rarity::Rare, "Doom Loop", "Gold Ring");
        let matched = craft_recipes_for(&recipes, Some(&rare_ring));
        assert_eq!(matched.len(), 4);
        assert!(matched.iter().all(|recipe| recipe.target_rarity.as_deref() == Some("rare")));
        assert!(matched.iter().any(|recipe| recipe.id == "reroll_rare"));

        let magic_ring = ParsedItem::new(Rarity::Magic, "Doom Loop", "Gold Ring");
        let matched = craft_recipes_for(&recipes, Some(&magic_ring));
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].id, "magic_to_rare");

        let unique_ring = ParsedItem::new(Rarity::Unique, "Doom Loop", "Gold Ring");
        assert!(craft_recipes_for(&recipes, Some(&unique_ring)).is_empty());

        // Base-type targeting: a "ring" recipe only matches items whose base type contains it.
        let mut with_base_type = recipes;
        with_base_type.push(CraftRecipe {
            id: "ring_only".to_string(),
            name: "Ring Craft".to_string(),
            description: String::new(),
            target_item_types: vec!["ring".to_string()],
            target_rarity: Some("rare".to_string()),
            steps: Vec::new(),
            notes: None,
        });
        let ring_matches = craft_recipes_for(&with_base_type, Some(&rare_ring));
        assert!(ring_matches.iter().any(|recipe| recipe.id == "ring_only"));
        let blade = ParsedItem::new(Rarity::Rare, "Doom Fang", "Vaal Blade");
        let blade_matches = craft_recipes_for(&with_base_type, Some(&blade));
        assert!(!blade_matches.iter().any(|recipe| recipe.id == "ring_only"));
    }

    #[test]
    fn craft_step_toggle_tracks_completion() {
        let recipe = default_recipes()
            .into_iter()
            .find(|recipe| recipe.id == "upgrade_normal_to_rare")
            .expect("bundled recipe");
        let mut plan = plan_for(recipe.clone());
        assert!(!plan.is_complete());

        for step in &recipe.steps {
            toggle_step(&mut plan, step.order);
        }
        assert!(plan.is_complete());
        assert_eq!(plan.progress.len(), recipe.steps.len());

        let first = recipe.steps[0].order;
        toggle_step(&mut plan, first);
        assert!(!plan.is_complete());
        assert!(!plan.progress.contains(&first));

        toggle_step(&mut plan, first);
        assert!(plan.is_complete());
    }

    #[test]
    fn craft_cost_guard_requires_generation_and_recipe_id() {
        let recipes = default_recipes();
        let selected = recipes.iter().find(|recipe| recipe.id == "reroll_rare");
        assert!(cost_still_valid(2, 2, selected, "reroll_rare"));
        assert!(!cost_still_valid(1, 2, selected, "reroll_rare"));
        assert!(!cost_still_valid(2, 2, selected, "corrupt_item"));
        assert!(!cost_still_valid(2, 2, None, "reroll_rare"));
    }

    #[test]
    fn clipboard_errors_match_exact_strings() {
        assert_eq!(
            clipboard_outcome(None, true).unwrap_err(),
            Some("Clipboard is empty. Copy an item in-game first.".to_string())
        );
        assert_eq!(
            clipboard_outcome(Some("   ".to_string()), true).unwrap_err(),
            Some("Clipboard is empty. Copy an item in-game first.".to_string())
        );
        assert_eq!(
            clipboard_outcome(Some("not an item".to_string()), true).unwrap_err(),
            Some("Clipboard does not contain a valid PoE2 item.".to_string())
        );
        // Silent mount paste never shows errors.
        assert_eq!(clipboard_outcome(None, false).unwrap_err(), None);
        assert_eq!(
            clipboard_outcome(Some("not an item".to_string()), false).unwrap_err(),
            None
        );
    }
}
