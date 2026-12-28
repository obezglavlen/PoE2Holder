//! SDL gamepad input. SDL event pumping stays on the Tauri main thread.
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use poe2holder_core::controller::{ControllerBinding, ControllerMatcher};
use poe2holder_core::HotkeyAction;
use sdl3::event::Event;
use sdl3::gamepad::Gamepad;
use sdl3::joystick::JoystickId;
use sdl3::GamepadSubsystem;
use tauri::{AppHandle, Manager};

struct Recording {
    device: Option<u32>,
    inputs: BTreeSet<String>,
    reply: mpsc::Sender<ControllerBinding>,
}

#[derive(Default)]
pub struct ControllerStatus {
    recording: Option<Recording>,
    pub devices: Vec<String>,
    pub error: Option<String>,
    pressed: HashMap<u32, BTreeSet<String>>,
}

pub type SharedController = Arc<Mutex<ControllerStatus>>;

struct Runtime {
    _sdl: sdl3::Sdl,
    gamepads: GamepadSubsystem,
    pump: sdl3::EventPump,
    devices: HashMap<JoystickId, Gamepad>,
    matcher: ControllerMatcher,
    close_matcher: ControllerMatcher,
    triggers: HashMap<(JoystickId, sdl3::gamepad::Axis), bool>,
    sticks: HashMap<(JoystickId, sdl3::gamepad::Axis), i16>,
    touches: HashMap<(JoystickId, i32, i32), (f32, f32)>,
}

thread_local! { static RUNTIME: RefCell<Option<Runtime>> = const { RefCell::new(None) }; }

fn action(name: &str) -> Option<HotkeyAction> {
    match name {
        "priceCheck" => Some(HotkeyAction::PriceCheck),
        "quickTrade" => Some(HotkeyAction::QuickTrade),
        "itemCheck" => Some(HotkeyAction::ItemCheck),
        "waystoneCheck" => Some(HotkeyAction::WaystoneCheck),
        _ => None,
    }
}

fn navigation_action(input: &str) -> Option<&'static str> {
    match input {
        "dpup" => Some("up"),
        "dpdown" => Some("down"),
        "dpleft" => Some("left"),
        "dpright" => Some("right"),
        "a" => Some("activate"),
        "x" => Some("paste"),
        "y" => Some("search"),
        _ => None,
    }
}

fn trigger_pressed(was_pressed: bool, value: i16) -> bool {
    value > if was_pressed { 12_000 } else { 16_000 }
}

fn stick_scroll(value: i16) -> f64 {
    const DEAD_ZONE: f64 = 8_000.0;
    let value = f64::from(value);
    let magnitude = ((value.abs() - DEAD_ZONE) / (32_767.0 - DEAD_ZONE)).clamp(0.0, 1.0);
    value.signum() * magnitude * 16.0
}

fn should_close_panel(recording: bool, visible: bool, focused: bool) -> bool {
    !recording && visible && focused
}

fn swipe_direction(dx: f32, dy: f32) -> Option<&'static str> {
    if dx.abs().max(dy.abs()) < 0.20 {
        None
    } else if dx.abs() > dy.abs() {
        Some(if dx > 0.0 { "right" } else { "left" })
    } else {
        Some(if dy > 0.0 { "down" } else { "up" })
    }
}

pub fn record(shared: &SharedController, timeout: Duration) -> Result<ControllerBinding, String> {
    let (sender, receiver) = mpsc::channel();
    {
        let mut status = shared.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(error) = &status.error {
            return Err(error.clone());
        }
        if status.devices.is_empty() {
            return Err("Connect a controller first.".into());
        }
        if status.recording.is_some() {
            return Err("Already recording a controller shortcut.".into());
        }
        status.recording = Some(Recording {
            device: None,
            inputs: BTreeSet::new(),
            reply: sender,
        });
    }
    let result = receiver
        .recv_timeout(timeout)
        .map_err(|_| "No controller combination recorded. Try again.".to_owned());
    shared.lock().unwrap_or_else(|e| e.into_inner()).recording = None;
    result
}

pub fn start(app: &AppHandle) {
    let shared = Arc::clone(&app.state::<crate::Backend>().controller);
    let init = (|| -> Result<Runtime, String> {
        sdl3::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
        let sdl = sdl3::init().map_err(|e| e.to_string())?;
        let gamepads = sdl.gamepad().map_err(|e| e.to_string())?;
        let pump = sdl.event_pump().map_err(|e| e.to_string())?;
        let mut devices = HashMap::new();
        for id in gamepads.gamepads().unwrap_or_default() {
            if let Ok(device) = gamepads.open(id) {
                devices.insert(id, device);
            }
        }
        Ok(Runtime {
            _sdl: sdl,
            gamepads,
            pump,
            devices,
            matcher: ControllerMatcher::default(),
            close_matcher: ControllerMatcher::default(),
            triggers: HashMap::new(),
            sticks: HashMap::new(),
            touches: HashMap::new(),
        })
    })();
    match init {
        Ok(runtime) => RUNTIME.with(|slot| *slot.borrow_mut() = Some(runtime)),
        Err(error) => {
            shared.lock().unwrap_or_else(|e| e.into_inner()).error =
                Some(format!("Controller input unavailable: {error}"));
            return;
        }
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        let pending = Arc::new(AtomicBool::new(false));
        loop {
            std::thread::sleep(Duration::from_millis(20));
            if pending.swap(true, Ordering::AcqRel) {
                continue;
            }
            let next_pending = Arc::clone(&pending);
            let next_handle = handle.clone();
            if handle
                .run_on_main_thread(move || {
                    tick(&next_handle);
                    next_pending.store(false, Ordering::Release);
                })
                .is_err()
            {
                break;
            }
        }
    });
}

fn tick(app: &AppHandle) {
    let Some(backend) = app.try_state::<crate::Backend>() else {
        return;
    };
    RUNTIME.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(runtime) = slot.as_mut() else {
            return;
        };
        for event in runtime.pump.poll_iter() {
            match event {
                Event::GamepadAdded { which, .. } => {
                    if !runtime.devices.contains_key(&which) {
                        if let Ok(device) = runtime.gamepads.open(which) {
                            runtime.devices.insert(which, device);
                        }
                    }
                }
                Event::GamepadRemoved { which, .. } => {
                    runtime.devices.remove(&which);
                    backend
                        .controller
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .pressed
                        .remove(&which.raw());
                    runtime.matcher.disconnect(which.raw());
                    runtime.close_matcher.disconnect(which.raw());
                    runtime.triggers.retain(|(id, _), _| *id != which);
                    runtime.sticks.retain(|(id, _), _| *id != which);
                    runtime.touches.retain(|(id, _, _), _| *id != which);
                }
                Event::GamepadButtonDown { which, button, .. } => {
                    process(
                        app,
                        &backend,
                        &mut runtime.matcher,
                        &mut runtime.close_matcher,
                        which.raw(),
                        button.string(),
                        true,
                    );
                }
                Event::GamepadButtonUp { which, button, .. } => {
                    process(
                        app,
                        &backend,
                        &mut runtime.matcher,
                        &mut runtime.close_matcher,
                        which.raw(),
                        button.string(),
                        false,
                    );
                }
                Event::GamepadAxisMotion {
                    which, axis, value, ..
                } if matches!(
                    axis,
                    sdl3::gamepad::Axis::TriggerLeft | sdl3::gamepad::Axis::TriggerRight
                ) =>
                {
                    let current = runtime.triggers.entry((which, axis)).or_default();
                    let down = trigger_pressed(*current, value);
                    if down != *current {
                        *current = down;
                        process(
                            app,
                            &backend,
                            &mut runtime.matcher,
                            &mut runtime.close_matcher,
                            which.raw(),
                            axis.string(),
                            down,
                        );
                    }
                }
                Event::GamepadAxisMotion {
                    which, axis, value, ..
                } if matches!(
                    axis,
                    sdl3::gamepad::Axis::LeftY | sdl3::gamepad::Axis::RightY
                ) =>
                {
                    runtime.sticks.insert((which, axis), value);
                }
                Event::GamepadTouchpadDown {
                    which,
                    touchpad,
                    finger,
                    x,
                    y,
                    ..
                } => {
                    runtime.touches.insert((which, touchpad, finger), (x, y));
                }
                Event::GamepadTouchpadUp {
                    which,
                    touchpad,
                    finger,
                    x,
                    y,
                    ..
                } => {
                    if let Some((start_x, start_y)) =
                        runtime.touches.remove(&(which, touchpad, finger))
                    {
                        let dx = x - start_x;
                        let dy = y - start_y;
                        if let Some(direction) = swipe_direction(dx, dy) {
                            let input = format!("touchpad{touchpad}_{direction}");
                            process(
                                app,
                                &backend,
                                &mut runtime.matcher,
                                &mut runtime.close_matcher,
                                which.raw(),
                                input.clone(),
                                true,
                            );
                            process(
                                app,
                                &backend,
                                &mut runtime.matcher,
                                &mut runtime.close_matcher,
                                which.raw(),
                                input,
                                false,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
        let recording = backend
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recording
            .is_some();
        if !recording
            && crate::panel::has_visible_panel(app)
            && (crate::platform::is_game_focused() || crate::panel::panel_is_focused(app))
        {
            let scroll = runtime
                .sticks
                .values()
                .copied()
                .map(stick_scroll)
                .max_by(|a, b| a.abs().total_cmp(&b.abs()))
                .unwrap_or(0.0);
            if scroll != 0.0 {
                crate::panel::scroll_visible_panel(app, scroll);
            }
        }
        backend
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .devices = runtime
            .devices
            .iter()
            .map(|(id, device)| device.name().unwrap_or_else(|| format!("Controller {id}")))
            .collect();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_navigation_maps_standard_buttons() {
        assert_eq!(navigation_action("dpup"), Some("up"));
        assert_eq!(navigation_action("dpdown"), Some("down"));
        assert_eq!(navigation_action("dpleft"), Some("left"));
        assert_eq!(navigation_action("dpright"), Some("right"));
        assert_eq!(navigation_action("a"), Some("activate"));
        assert_eq!(navigation_action("x"), Some("paste"));
        assert_eq!(navigation_action("y"), Some("search"));
        assert_eq!(navigation_action("b"), None);
    }

    #[test]
    fn triggers_have_hysteresis() {
        assert!(!trigger_pressed(false, 15_000));
        assert!(trigger_pressed(false, 17_000));
        assert!(trigger_pressed(true, 15_000));
        assert!(!trigger_pressed(true, 12_000));
    }

    #[test]
    fn stick_scroll_has_dead_zone_and_proportional_direction() {
        assert_eq!(stick_scroll(8_000), 0.0);
        assert_eq!(stick_scroll(-8_000), 0.0);
        assert!(stick_scroll(16_000) > 0.0);
        assert!(stick_scroll(-16_000) < 0.0);
        assert_eq!(stick_scroll(i16::MAX), 16.0);
        assert_eq!(stick_scroll(i16::MIN), -16.0);
    }

    #[test]
    fn swipes_require_distance_and_use_dominant_axis() {
        assert_eq!(swipe_direction(0.1, 0.1), None);
        assert_eq!(swipe_direction(-0.3, 0.1), Some("left"));
        assert_eq!(swipe_direction(0.4, 0.1), Some("right"));
        assert_eq!(swipe_direction(0.1, -0.3), Some("up"));
        assert_eq!(swipe_direction(0.1, 0.4), Some("down"));
    }

    #[test]
    fn configured_close_shortcut_requires_an_active_visible_panel() {
        assert!(should_close_panel(false, true, true));
        assert!(!should_close_panel(true, true, true));
        assert!(!should_close_panel(false, false, true));
        assert!(!should_close_panel(false, true, false));
    }

    #[test]
    fn closing_requires_the_configured_combination_and_rearms_on_release() {
        let mut matcher = ControllerMatcher::default();
        let bindings = [(
            HotkeyAction::PriceCheck,
            ControllerBinding(
                ["leftshoulder".to_owned(), "east".to_owned()]
                    .into_iter()
                    .collect(),
            ),
        )];
        assert!(matcher.update(1, "east", true, true, &bindings).is_empty());
        matcher.update(1, "east", false, true, &bindings);
        matcher.update(1, "leftshoulder", true, true, &bindings);
        assert_eq!(
            matcher.update(1, "east", true, true, &bindings),
            vec![HotkeyAction::PriceCheck]
        );
        assert!(matcher.update(1, "east", true, true, &bindings).is_empty());
        matcher.update(1, "east", false, true, &bindings);
        assert_eq!(
            matcher.update(1, "east", true, true, &bindings),
            vec![HotkeyAction::PriceCheck]
        );
    }

    #[test]
    fn unassigned_close_shortcut_never_matches_b() {
        let mut matcher = ControllerMatcher::default();
        assert!(matcher.update(1, "east", true, true, &[]).is_empty());
    }
}

fn process(
    app: &AppHandle,
    backend: &crate::Backend,
    matcher: &mut ControllerMatcher,
    close_matcher: &mut ControllerMatcher,
    device: u32,
    input: String,
    down: bool,
) {
    let (recording, pressed) = {
        let mut status = backend.controller.lock().unwrap_or_else(|e| e.into_inner());
        let pressed = status.pressed.entry(device).or_default();
        if down {
            pressed.insert(input.clone());
        } else {
            pressed.remove(&input);
        }
        let pressed = pressed.clone();
        let recording = if let Some(rec) = status.recording.as_mut() {
            if rec.device.is_none() && down {
                rec.device = Some(device);
            }
            if rec.device == Some(device) {
                if down {
                    rec.inputs.insert(input.clone());
                } else if rec.inputs.contains(&input) {
                    let _ = rec.reply.send(ControllerBinding(rec.inputs.clone()));
                }
            }
            true
        } else {
            false
        };
        (recording, pressed)
    };
    let stored = backend.data.controller_bindings();
    let bindings: Vec<_> = stored
        .iter()
        .filter_map(|(name, binding)| action(name).map(|action| (action, binding.clone())))
        .collect();
    let close_bindings: Vec<_> = stored
        .get("closePanel")
        .map(|binding| (HotkeyAction::PriceCheck, binding.clone()))
        .into_iter()
        .collect();
    let game_focused = !recording && crate::platform::is_game_focused();
    let visible = !close_bindings.is_empty() && crate::panel::has_visible_panel(app);
    let close_focused = game_focused || (visible && crate::panel::panel_is_focused(app));
    if !close_matcher
        .update(
            device,
            &input,
            down,
            should_close_panel(recording, visible, close_focused),
            &close_bindings,
        )
        .is_empty()
    {
        crate::panel::hide_all(app);
    }
    // Configured shortcut inputs take precedence over panel navigation.
    if down
        && !recording
        && (game_focused || crate::panel::panel_is_focused(app))
        && crate::panel::has_visible_panel(app)
        && !stored
            .values()
            .any(|binding| binding.0.contains(&input) && binding.0.is_subset(&pressed))
    {
        if let Some(action) = navigation_action(&input) {
            crate::panel::navigate_visible_panel(app, action);
        }
    }
    for action in matcher.update(device, &input, down, game_focused, &bindings) {
        crate::panel::handle_hotkey(app, action);
    }
}
