//! Close floating panels on Escape without taking focus from the game.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;

use poe2holder_app::logger::log;
use tauri::AppHandle;

type Ref = *mut c_void;
type EventCallback = unsafe extern "C" fn(Ref, u32, Ref, Ref) -> Ref;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events: u64,
        callback: EventCallback,
        info: Ref,
    ) -> Ref;
    fn CGEventTapEnable(tap: Ref, enable: bool);
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    fn CGEventGetFlags(event: Ref) -> u64;
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFMachPortCreateRunLoopSource(allocator: Ref, port: Ref, order: isize) -> Ref;
    fn CFRunLoopGetMain() -> Ref;
    fn CFRunLoopAddSource(run_loop: Ref, source: Ref, mode: Ref);
    fn CFRelease(value: *const c_void);
    static kCFRunLoopCommonModes: Ref;
}

const KEY_DOWN: u32 = 10;
const KEY_UP: u32 = 11;
const KEY_CODE_FIELD: u32 = 9;
const ESCAPE: i64 = 53;
const MODIFIERS: u64 = 0x001e_0000;
const TAP_DISABLED_TIMEOUT: u32 = 0xffff_fffe;
const TAP_DISABLED_USER: u32 = 0xffff_ffff;

struct Tap {
    app: AppHandle,
    port: Ref,
    swallowing_escape: bool,
}

thread_local! {
    // The tap and callback context live on the main run loop for the lifetime of the app.
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    static REQUESTED_INPUT_MONITORING: Cell<bool> = const { Cell::new(false) };
}

/// Install on the main thread; retry on the next panel opening if permission was unavailable.
pub fn install(app: &AppHandle) {
    INSTALLED.with(|installed| {
        if installed.get() {
            return;
        }
        if !crate::platform::is_accessibility_trusted() {
            log("Escape handler unavailable: Accessibility permission not granted");
            return;
        }
        unsafe {
            let context = Box::into_raw(Box::new(Tap {
                app: app.clone(),
                port: ptr::null_mut(),
                swallowing_escape: false,
            }));
            let port = CGEventTapCreate(
                1,
                0,
                0,
                (1 << KEY_DOWN) | (1 << KEY_UP),
                callback,
                context.cast(),
            );
            if port.is_null() {
                drop(Box::from_raw(context));
                if !CGPreflightListenEventAccess() {
                    REQUESTED_INPUT_MONITORING.with(|requested| {
                        if !requested.replace(true) {
                            let _ = CGRequestListenEventAccess();
                        }
                    });
                    log("Escape handler unavailable: grant Input Monitoring and Accessibility permission, then restart the app");
                } else {
                    log("Could not create Escape event tap; check Accessibility permission and restart the app");
                }
                return;
            }
            let source = CFMachPortCreateRunLoopSource(ptr::null_mut(), port, 0);
            if source.is_null() {
                CFRelease(port);
                drop(Box::from_raw(context));
                log("Could not create Escape event tap run-loop source");
                return;
            }
            (*context).port = port;
            CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
            CFRelease(source);
            CGEventTapEnable(port, true);
            installed.set(true);
            log("Escape handler installed");
        }
    });
}

unsafe extern "C" fn callback(_proxy: Ref, kind: u32, event: Ref, info: Ref) -> Ref {
    let tap = &mut *info.cast::<Tap>();
    if kind == TAP_DISABLED_TIMEOUT || kind == TAP_DISABLED_USER {
        tap.swallowing_escape = false;
        CGEventTapEnable(tap.port, true);
        return event;
    }
    if CGEventGetIntegerValueField(event, KEY_CODE_FIELD) != ESCAPE {
        return event;
    }
    let mut eligible = false;
    if kind == KEY_DOWN && !tap.swallowing_escape && CGEventGetFlags(event) & MODIFIERS == 0 {
        let visible = crate::panel::has_visible_panel(&tap.app);
        if visible {
            let game_focused = crate::platform::is_game_focused();
            let panel_focused = crate::panel::panel_is_focused(&tap.app);
            eligible = game_focused || panel_focused;
            log(&format!(
                "Escape handler: panel visible, game focused={game_focused}, panel focused={panel_focused}"
            ));
        }
    }
    let (swallow, close) = handle_escape(&mut tap.swallowing_escape, kind, eligible);
    if close {
        crate::panel::hide_all(&tap.app);
    }
    if swallow {
        return ptr::null_mut();
    }
    event
}

fn handle_escape(swallowing: &mut bool, kind: u32, eligible: bool) -> (bool, bool) {
    if *swallowing {
        if kind == KEY_UP {
            *swallowing = false;
        }
        return (true, false);
    }
    if kind == KEY_DOWN && eligible {
        *swallowing = true;
        return (true, true);
    }
    (false, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_only_closes_when_eligible_and_swallows_repeats_and_release() {
        let mut swallowing = false;
        assert_eq!(
            handle_escape(&mut swallowing, KEY_DOWN, false),
            (false, false)
        );
        assert_eq!(handle_escape(&mut swallowing, KEY_DOWN, true), (true, true));
        assert_eq!(
            handle_escape(&mut swallowing, KEY_DOWN, false),
            (true, false)
        );
        assert_eq!(handle_escape(&mut swallowing, KEY_UP, false), (true, false));
        assert_eq!(
            handle_escape(&mut swallowing, KEY_DOWN, false),
            (false, false)
        );
    }
}
