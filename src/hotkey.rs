//! A global, consuming event tap for a single configurable trigger.
//! Only the trigger's own events are swallowed; every other key goes straight
//! through to the focused app unchanged.

use objc2_core_foundation::{CFMachPort, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventMask, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventType,
};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU16, Ordering};
use std::sync::mpsc::Sender;
pub use crate::signal::HotkeySignal;

struct TapContext {
    hotkey: std::sync::Arc<AtomicU16>,
    tx: Sender<HotkeySignal>,
    tap: AtomicPtr<c_void>,
    modifier_pressed: AtomicBool,
}

static INSTALLED: AtomicBool = AtomicBool::new(false);

/// Install the event tap on the main run loop. Returns false when macOS has
/// not granted Accessibility yet (the caller retries after the grant).
pub fn try_install(hotkey: std::sync::Arc<AtomicU16>, tx: Sender<HotkeySignal>) -> bool {
    if INSTALLED.load(Ordering::Acquire) {
        return true;
    }
    let context = Box::into_raw(Box::new(TapContext {
        hotkey,
        tx,
        tap: AtomicPtr::new(ptr::null_mut()),
        modifier_pressed: AtomicBool::new(false),
    }));
    let mask: CGEventMask = (1 << CGEventType::FlagsChanged.0)
        | (1 << CGEventType::KeyDown.0)
        | (1 << CGEventType::KeyUp.0);
    let Some(tap) = (unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            mask,
            Some(event_tap_callback),
            context.cast(),
        )
    }) else {
        // Reclaim the context when the tap could not be created.
        unsafe { drop(Box::from_raw(context)) };
        return false;
    };
    let tap_ptr = (&*tap as *const CFMachPort).cast_mut().cast::<c_void>();
    unsafe { (*context).tap.store(tap_ptr, Ordering::Release) };
    let Some(source) = CFMachPort::new_run_loop_source(None, Some(&tap), 0) else {
        return false;
    };
    let Some(run_loop) = CFRunLoop::main() else {
        return false;
    };
    run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    // Both the context and the CFMachPort must outlive the tap. The run loop
    // retains the source; these two small allocations live for app lifetime.
    std::mem::forget(source);
    std::mem::forget(tap);
    INSTALLED.store(true, Ordering::Release);
    true
}

unsafe extern "C-unwind" fn event_tap_callback(
    _proxy: objc2_core_graphics::CGEventTapProxy,
    event_type: CGEventType,
    event: std::ptr::NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    if event_type == CGEventType::TapDisabledByTimeout
        || event_type == CGEventType::TapDisabledByUserInput
    {
        unsafe {
            let context = &*(user_info as *const TapContext);
            let tap = context.tap.load(Ordering::Acquire).cast::<CFMachPort>();
            if !tap.is_null() {
                CGEvent::tap_enable(&*tap, true);
            }
        }
        return event.as_ptr();
    }

    let context = unsafe { &*(user_info as *const TapContext) };
    let event_ref = unsafe { event.as_ref() };
    let code = CGEvent::integer_value_field(Some(event_ref), CGEventField::KeyboardEventKeycode)
        as u16;
    if code == 9
        && CGEvent::flags(Some(event_ref)).0 & CGEventFlags::MaskCommand.0 != 0
    {
        eprintln!("DeepVoice: event tap saw synthetic Cmd+V");
        return event.as_ptr();
    }
    if code != context.hotkey.load(Ordering::Acquire) {
        return event.as_ptr();
    }

    match event_type {
        CGEventType::FlagsChanged => {
            if !is_modifier_code(code) {
                return event.as_ptr();
            }
            // Toggle instead of looking at the global flags: when the left
            // and right Option are both held, releasing one leaves the shared
            // Alternate flag set. The keycode tells us which trigger changed.
            let was_down = context.modifier_pressed.fetch_xor(true, Ordering::AcqRel);
            let _ = context.tx.send(HotkeySignal {
                down: !was_down,
            });
            // The trigger itself must not leak into the focused app.
            ptr::null_mut()
        }
        CGEventType::KeyDown => {
            let repeat =
                CGEvent::integer_value_field(Some(event_ref), CGEventField::KeyboardEventAutorepeat);
            if repeat == 0 {
                let _ = context.tx.send(HotkeySignal { down: true });
            }
            ptr::null_mut()
        }
        CGEventType::KeyUp => {
            let _ = context.tx.send(HotkeySignal { down: false });
            ptr::null_mut()
        }
        _ => event.as_ptr(),
    }
}

fn is_modifier_code(keycode: u16) -> bool {
    matches!(keycode, 54 | 55 | 58 | 59 | 61 | 62)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_modifiers_use_the_toggle_path() {
        assert!(is_modifier_code(61));
        assert!(is_modifier_code(58));
        assert!(!is_modifier_code(105));
    }
}
