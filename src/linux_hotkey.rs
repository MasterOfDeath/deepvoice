//! Global hotkey for X11 Linux (the Debian VM runs an Xorg session).
//! We use Xlib directly: one passive grab, then a poll loop so the grab can be
//! cleanly replaced when the user picks another key in Settings.

use crate::signal::HotkeySignal;
use crate::settings::HotkeyId;
use std::ffi::c_void;
use std::os::fd::RawFd;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};

type Display = c_void;
type Window = libc::c_ulong;
type KeySym = libc::c_ulong;
type Bool = libc::c_int;

const KEY_PRESS: i32 = 2;
const KEY_RELEASE: i32 = 3;
const GRAB_MODE_ASYNC: i32 = 1;
const CONTROL_MASK: u32 = 1 << 2;
const SHIFT_MASK: u32 = 1 << 0;
const MOD1_MASK: u32 = 1 << 3;
const LOCK_MASK: u32 = 1 << 1;
const MOD2_MASK: u32 = 1 << 4;

#[link(name = "X11")]
unsafe extern "C" {
    fn XOpenDisplay(name: *const libc::c_char) -> *mut Display;
    fn XCloseDisplay(display: *mut Display) -> libc::c_int;
    fn XDefaultRootWindow(display: *mut Display) -> Window;
    fn XKeysymToKeycode(display: *mut Display, keysym: KeySym) -> libc::c_uint;
    fn XGrabKey(
        display: *mut Display,
        keycode: libc::c_int,
        modifiers: libc::c_uint,
        grab_window: Window,
        owner_events: Bool,
        pointer_mode: libc::c_int,
        keyboard_mode: libc::c_int,
    ) -> libc::c_int;
    fn XkbSetDetectableAutoRepeat(display: *mut Display, detectable: Bool, supported: *mut Bool) -> Bool;
    fn XPending(display: *mut Display) -> libc::c_int;
    fn XNextEvent(display: *mut Display, event: *mut XEvent) -> libc::c_int;
    fn XConnectionNumber(display: *mut Display) -> RawFd;
}

#[repr(C, align(8))]
struct XEvent {
    bytes: [u8; 192],
}

impl Default for XEvent {
    fn default() -> Self {
        Self { bytes: [0; 192] }
    }
}

pub struct LinuxHotkey {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl LinuxHotkey {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for LinuxHotkey {
    fn drop(&mut self) {
        self.stop();
    }
}

fn spec(hotkey: HotkeyId) -> Option<(KeySym, u32)> {
    match hotkey {
        HotkeyId::CtrlAltSpace => Some((0x20, CONTROL_MASK | MOD1_MASK)),
        HotkeyId::CtrlShiftSpace => Some((0x20, CONTROL_MASK | SHIFT_MASK)),
        HotkeyId::F9 => Some((0xffc6, 0)),
        HotkeyId::F10 => Some((0xffc7, 0)),
        HotkeyId::F11 => Some((0xffc8, 0)),
        HotkeyId::F12 => Some((0xffc9, 0)),
        HotkeyId::F13 => Some((0xffca, 0)),
        HotkeyId::F14 => Some((0xffcb, 0)),
        HotkeyId::F15 => Some((0xffcc, 0)),
        HotkeyId::F16 => Some((0xffcd, 0)),
        HotkeyId::F17 => Some((0xffce, 0)),
        HotkeyId::F18 => Some((0xffcf, 0)),
        HotkeyId::F19 => Some((0xffd0, 0)),
        HotkeyId::F20 => Some((0xffd1, 0)),
        _ => None,
    }
}

/// Spawn the X11 grabber. `Err` is a human-readable diagnostic shown in the UI.
pub fn spawn(hotkey: HotkeyId, tx: Sender<HotkeySignal>) -> Result<LinuxHotkey, String> {
    let Some((keysym, modifiers)) = spec(hotkey) else {
        return Err(format!("The hotkey {hotkey:?} is not supported on Linux."));
    };
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let join = thread::Builder::new()
        .name("deepvoice-x11-hotkey".into())
        .spawn(move || {
            unsafe {
                let display = XOpenDisplay(ptr::null());
                if display.is_null() {
                    eprintln!("DeepVoice: XOpenDisplay failed (is DISPLAY set?)");
                    return;
                }
                let mut supported: Bool = 0;
                XkbSetDetectableAutoRepeat(display, 1, &mut supported);
                let root = XDefaultRootWindow(display);
                let keycode = XKeysymToKeycode(display, keysym) as libc::c_int;
                if keycode == 0 {
                    eprintln!("DeepVoice: X11 keycode not found for {hotkey:?}");
                    XCloseDisplay(display);
                    return;
                }
                for extra in [0, LOCK_MASK, MOD2_MASK, LOCK_MASK | MOD2_MASK] {
                    XGrabKey(
                        display,
                        keycode,
                        modifiers | extra,
                        root,
                        0, // deliver to us regardless of which app currently has focus
                        GRAB_MODE_ASYNC,
                        GRAB_MODE_ASYNC,
                    );
                }
                let fd = XConnectionNumber(display);
                let mut pressed = false;
                loop {
                    while XPending(display) > 0 {
                        let mut event = XEvent::default();
                        XNextEvent(display, &mut event);
                        let event_type = *(event.bytes.as_ptr() as *const i32);
                        let code = *(event.bytes.as_ptr().add(84) as *const u32);
                        if code as i32 != keycode {
                            continue;
                        }
                        if event_type == KEY_PRESS {
                            if !pressed {
                                pressed = true;
                                let _ = tx.send(HotkeySignal { down: true });
                            }
                        } else if event_type == KEY_RELEASE {
                            if pressed {
                                pressed = false;
                                let _ = tx.send(HotkeySignal { down: false });
                            }
                        }
                    }
                    if stop_thread.load(Ordering::Acquire) {
                        break;
                    }
                    let mut pollfd = libc::pollfd {
                        fd,
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    libc::poll(&mut pollfd, 1, 100);
                }
                XCloseDisplay(display);
            }
        })
        .map_err(|err| format!("Could not start the hotkey listener: {err}"))?;
    Ok(LinuxHotkey {
        stop,
        join: Some(join),
    })
}
