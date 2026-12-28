//! Platform-independent matching for controller shortcut combinations.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::HotkeyAction;

/// Stable input names supplied by the platform controller backend.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ControllerBinding(pub BTreeSet<String>);

impl ControllerBinding {
    pub fn conflicts_with(&self, other: &Self) -> bool {
        !self.0.is_empty()
            && !other.0.is_empty()
            && (self.0.is_subset(&other.0) || other.0.is_subset(&self.0))
    }
}

/// Tracks input independently for each controller. A combination fires only when it becomes
/// complete, and cannot fire again until at least one of its inputs has been released.
#[derive(Default)]
pub struct ControllerMatcher {
    pressed: HashMap<u32, BTreeSet<String>>,
    armed: HashMap<(u32, HotkeyAction), bool>,
}

impl ControllerMatcher {
    pub fn reset(&mut self) {
        self.pressed.clear();
        self.armed.clear();
    }

    pub fn disconnect(&mut self, device: u32) {
        self.pressed.remove(&device);
        self.armed.retain(|(id, _), _| *id != device);
    }

    pub fn update(
        &mut self,
        device: u32,
        input: &str,
        down: bool,
        enabled: bool,
        bindings: &[(HotkeyAction, ControllerBinding)],
    ) -> Vec<HotkeyAction> {
        let pressed = self.pressed.entry(device).or_default();
        if down {
            pressed.insert(input.to_owned());
        } else {
            pressed.remove(input);
        }
        let mut triggered = Vec::new();
        for (action, binding) in bindings {
            let complete = !binding.0.is_empty() && binding.0.is_subset(pressed);
            let active = self.armed.entry((device, *action)).or_default();
            if down && binding.0.contains(input) && complete && !*active && enabled {
                triggered.push(*action);
            }
            // Keep a held chord latched even while disabled so gaining focus does not fire it.
            *active = complete;
        }
        triggered
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(inputs: &[&str]) -> ControllerBinding {
        ControllerBinding(inputs.iter().map(|s| (*s).to_owned()).collect())
    }

    #[test]
    fn chord_fires_once_and_rearms_after_release() {
        let mut matcher = ControllerMatcher::default();
        let bindings = [(HotkeyAction::PriceCheck, binding(&["left", "a"]))];
        assert!(matcher.update(1, "left", true, true, &bindings).is_empty());
        assert_eq!(
            matcher.update(1, "a", true, true, &bindings),
            vec![HotkeyAction::PriceCheck]
        );
        assert!(matcher.update(1, "a", true, true, &bindings).is_empty());
        matcher.update(1, "a", false, true, &bindings);
        assert_eq!(
            matcher.update(1, "a", true, true, &bindings),
            vec![HotkeyAction::PriceCheck]
        );
    }

    #[test]
    fn different_controllers_cannot_complete_a_chord() {
        let mut matcher = ControllerMatcher::default();
        let bindings = [(HotkeyAction::PriceCheck, binding(&["left", "a"]))];
        matcher.update(1, "left", true, true, &bindings);
        assert!(matcher.update(2, "a", true, true, &bindings).is_empty());
        matcher.disconnect(1);
        assert!(matcher.update(1, "a", true, true, &bindings).is_empty());
    }

    #[test]
    fn held_chord_does_not_fire_when_focus_returns() {
        let mut matcher = ControllerMatcher::default();
        let bindings = [(HotkeyAction::PriceCheck, binding(&["a"]))];
        assert!(matcher.update(1, "a", true, false, &bindings).is_empty());
        assert!(matcher.update(1, "a", true, true, &bindings).is_empty());
        matcher.update(1, "a", false, true, &bindings);
        assert_eq!(
            matcher.update(1, "a", true, true, &bindings),
            vec![HotkeyAction::PriceCheck]
        );
    }

    #[test]
    fn overlapping_bindings_conflict() {
        assert!(binding(&["a"]).conflicts_with(&binding(&["a", "b"])));
        assert!(!binding(&["a"]).conflicts_with(&binding(&["b"])));
        assert!(!binding(&[]).conflicts_with(&binding(&["b"])));
    }

    #[test]
    fn newly_added_binding_does_not_fire_on_unrelated_input() {
        let mut matcher = ControllerMatcher::default();
        matcher.update(1, "a", true, true, &[]);
        let bindings = [(HotkeyAction::PriceCheck, binding(&["a"]))];
        assert!(matcher.update(1, "b", true, true, &bindings).is_empty());
        matcher.update(1, "a", false, true, &bindings);
        assert_eq!(
            matcher.update(1, "a", true, true, &bindings),
            vec![HotkeyAction::PriceCheck]
        );
    }
}
