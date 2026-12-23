//! StatusNotifierItem tray for Linux desktops.
//!
//! KDE Plasma shows StatusNotifierItem natively. GNOME Shell needs the
//! AppIndicator extension (installed by default on Ubuntu; Fedora package:
//! gnome-shell-extension-appindicator). Without a StatusNotifierWatcher the
//! spawn returns Err and the app keeps the old close-to-quit behaviour.

use crate::i18n::t;
use ksni::blocking::TrayMethods;
use std::sync::OnceLock;
use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy)]
pub enum TrayCommand {
    ShowSettings,
    UnloadModel,
    Quit,
}

pub struct LinuxTray(ksni::blocking::Handle<DeepVoiceTray>);

pub struct DeepVoiceTray {
    tx: Sender<TrayCommand>,
}

fn icon_pixmap() -> Vec<ksni::Icon> {
    static ICON: OnceLock<ksni::Icon> = OnceLock::new();
    vec![ICON
        .get_or_init(|| {
            let decoded = eframe::icon_data::from_png_bytes(include_bytes!("../assets/AppIcon-64.png"))
                .expect("embedded DeepVoice icon must be a valid PNG");
            let mut data = decoded.rgba;
            // StatusNotifierItem expects ARGB32 in network byte order.
            for pixel in data.chunks_exact_mut(4) {
                pixel.rotate_right(1);
            }
            ksni::Icon {
                width: decoded.width as i32,
                height: decoded.height as i32,
                data,
            }
        })
        .clone()]
}

impl ksni::Tray for DeepVoiceTray {
    fn id(&self) -> String {
        "deepvoice".into()
    }

    fn title(&self) -> String {
        "DeepVoice".into()
    }

    fn icon_name(&self) -> String {
        "deepvoice".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        icon_pixmap()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayCommand::ShowSettings);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::{MenuItem, StandardItem};
        let item = |label: String, icon: &str, command: TrayCommand| {
            StandardItem {
                label,
                icon_name: icon.into(),
                activate: Box::new(move |tray: &mut DeepVoiceTray| {
                    let _ = tray.tx.send(command);
                }),
                ..Default::default()
            }
            .into()
        };
        vec![
            item(t("menu.show"), "window-new", TrayCommand::ShowSettings),
            item(t("model.unload_button"), "edit-clear", TrayCommand::UnloadModel),
            MenuItem::Separator,
            item(t("menu.quit"), "application-exit", TrayCommand::Quit),
        ]
    }
}

/// Start the StatusNotifierItem service. Returns Err when the desktop has no
/// StatusNotifierWatcher (e.g. stock GNOME without the AppIndicator extension).
pub fn spawn(tx: Sender<TrayCommand>) -> Result<LinuxTray, String> {
    let tray = DeepVoiceTray { tx };
    tray.spawn()
        .map(LinuxTray)
        .map_err(|err| format!("tray: {err}"))
}

impl Drop for LinuxTray {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}
