//! Wayland support through XDG Desktop Portals.
//!
//! Wayland compositors do not allow X11-style global grabs or synthetic
//! XTest input.  The desktop portals are the portable way to get both:
//! GlobalShortcuts for the dictation shortcut and RemoteDesktop for typing the
//! finished text into the focused application. The user approves both in the
//! portal dialogs; GNOME and KDE implement these portals.

use crate::settings::HotkeyId;
use crate::signal::HotkeySignal;
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use ashpd::desktop::remote_desktop::{
    DeviceType, KeyState, RemoteDesktop, SelectDevicesOptions,
};
use futures_util::StreamExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub fn is_wayland_session() -> bool {
    std::env::var("XDG_SESSION_TYPE")
        .map(|value| value.eq_ignore_ascii_case("wayland"))
        .unwrap_or(false)
        || std::env::var("WAYLAND_DISPLAY")
            .map(|value| !value.is_empty())
            .unwrap_or(false)
}

fn trigger(hotkey: HotkeyId) -> Option<&'static str> {
    Some(match hotkey {
        HotkeyId::CtrlAltSpace => "CTRL+ALT+space",
        HotkeyId::CtrlShiftSpace => "CTRL+SHIFT+space",
        HotkeyId::F9 => "F9",
        HotkeyId::F10 => "F10",
        HotkeyId::F11 => "F11",
        HotkeyId::F12 => "F12",
        HotkeyId::F13 => "F13",
        HotkeyId::F14 => "F14",
        HotkeyId::F15 => "F15",
        HotkeyId::F16 => "F16",
        HotkeyId::F17 => "F17",
        HotkeyId::F18 => "F18",
        HotkeyId::F19 => "F19",
        HotkeyId::F20 => "F20",
        _ => return None,
    })
}

pub struct WaylandShortcut {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl WaylandShortcut {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for WaylandShortcut {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn spawn_shortcut(hotkey: HotkeyId, tx: Sender<HotkeySignal>) -> Result<WaylandShortcut, String> {
    let Some(preferred) = trigger(hotkey) else {
        return Err(format!("The hotkey {hotkey:?} is not supported on Linux Wayland."));
    };
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let join = thread::Builder::new()
        .name("deepvoice-wayland-hotkey".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    eprintln!("DeepVoice: Wayland hotkey runtime: {error}");
                    return;
                }
            };
            if let Err(error) = runtime.block_on(shortcut_loop(preferred, tx, thread_stop)) {
                eprintln!("DeepVoice: Wayland global shortcut portal: {error}");
            }
        })
        .map_err(|error| format!("Could not start the Wayland hotkey listener: {error}"))?;
    Ok(WaylandShortcut {
        stop,
        join: Some(join),
    })
}

async fn shortcut_loop(
    preferred: &str,
    tx: Sender<HotkeySignal>,
    stop: Arc<AtomicBool>,
) -> Result<(), String> {
    let portal = GlobalShortcuts::new()
        .await
        .map_err(|error| format!("GlobalShortcuts portal unavailable: {error}"))?;
    let version = portal.version();
    let session = portal
        .create_session(Default::default())
        .await
        .map_err(|error| format!("CreateSession: {error}"))?;
    let shortcut = NewShortcut::new("dictation", crate::i18n::t("wayland.shortcut_description"))
        .preferred_trigger(Some(preferred));
    let request = portal
        .bind_shortcuts(&session, &[shortcut], None, Default::default())
        .await
        .map_err(|error| format!("BindShortcuts: {error}"))?;
    let response = request
        .response()
        .map_err(|error| format!("Shortcut binding was not accepted: {error}"))?;
    if response.shortcuts().is_empty() {
        return Err("The system did not bind a shortcut; configure it in the portal dialog".into());
    }
    eprintln!(
        "DeepVoice: Wayland GlobalShortcuts session ready (portal v{version}, preferred {preferred})"
    );

    let mut activated = portal
        .receive_activated()
        .await
        .map_err(|error| format!("Activated stream: {error}"))?;
    let mut deactivated = if version >= 2 {
        Some(
            portal
                .receive_deactivated()
                .await
                .map_err(|error| format!("Deactivated stream: {error}"))?,
        )
    } else {
        None
    };

    // Portal v1 only emits Activated (no release). In that case alternate
    // press/release on each activation: the first press starts hold recording,
    // the next activation stops it. Portals v2+ deliver real release events.
    let mut latched = false;
    loop {
        if stop.load(Ordering::Acquire) {
            break;
        }
        if let Some(deactivated) = deactivated.as_mut() {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(120)) => {}
                event = activated.next() => {
                    if let Some(event) = event {
                        if event.shortcut_id() == "dictation" {
                            let _ = tx.send(HotkeySignal { down: true });
                        }
                    }
                }
                event = deactivated.next() => {
                    if let Some(event) = event {
                        if event.shortcut_id() == "dictation" {
                            let _ = tx.send(HotkeySignal { down: false });
                        }
                    }
                }
            }
        } else {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(120)) => {}
                event = activated.next() => {
                    if let Some(event) = event {
                        if event.shortcut_id() == "dictation" {
                            latched = !latched;
                            let _ = tx.send(HotkeySignal { down: latched });
                        }
                    }
                }
            }
        }
    }
    drop(session);
    Ok(())
}

pub struct WaylandInput {
    tx: Sender<String>,
}

impl WaylandInput {
    pub fn send(&self, text: &str) {
        let _ = self.tx.send(text.to_string());
    }
}

/// Start the background RemoteDesktop portal session used to type text.
/// The first run (or every run, when the portal does not issue a restore
/// token) may show the desktop's permission dialog.
pub fn spawn_input() -> Result<WaylandInput, String> {
    let (tx, rx) = mpsc::channel::<String>();
    thread::Builder::new()
        .name("deepvoice-wayland-input".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    eprintln!("DeepVoice: Wayland input runtime: {error}");
                    return;
                }
            };
            if let Err(error) = runtime.block_on(input_loop(rx)) {
                eprintln!("DeepVoice: Wayland RemoteDesktop portal: {error}");
            }
        })
        .map_err(|error| format!("Could not start the Wayland input thread: {error}"))?;
    Ok(WaylandInput { tx })
}

async fn input_loop(rx: Receiver<String>) -> Result<(), String> {
    let portal = RemoteDesktop::new()
        .await
        .map_err(|error| format!("RemoteDesktop portal unavailable: {error}"))?;
    let session = portal
        .create_session(Default::default())
        .await
        .map_err(|error| format!("CreateSession: {error}"))?;
    portal
        .select_devices(
            &session,
            SelectDevicesOptions::default().set_devices(DeviceType::KEYBOARD),
        )
        .await
        .map_err(|error| format!("SelectDevices: {error}"))?
        .response()
        .map_err(|error| format!("SelectDevices response: {error}"))?;
    let selected = portal
        .start(&session, None, Default::default())
        .await
        .map_err(|error| format!("Start: {error}"))?
        .response()
        .map_err(|error| format!("Start response: {error}"))?;
    if !selected.devices().contains(DeviceType::KEYBOARD) {
        return Err("the user did not grant keyboard access".into());
    }
    eprintln!("DeepVoice: Wayland RemoteDesktop keyboard session ready");

    loop {
        while let Ok(text) = rx.try_recv() {
            for ch in text.chars() {
                let Some(keysym) = keysym_for_char(ch) else {
                    continue;
                };
                portal
                    .notify_keyboard_keysym(
                        &session,
                        keysym as i32,
                        KeyState::Pressed,
                        Default::default(),
                    )
                    .await
                    .map_err(|error| format!("NotifyKeyboardKeysym pressed: {error}"))?;
                portal
                    .notify_keyboard_keysym(
                        &session,
                        keysym as i32,
                        KeyState::Released,
                        Default::default(),
                    )
                    .await
                    .map_err(|error| format!("NotifyKeyboardKeysym released: {error}"))?;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

fn keysym_for_char(ch: char) -> Option<u32> {
    match ch {
        '\r' => None,
        '\n' => Some(0xff0d), // XK_Return
        '\t' => Some(0xff09), // XK_Tab
        c if (' '..='~').contains(&c) => Some(c as u32),
        c => Some(0x0100_0000 | c as u32),
    }
}
