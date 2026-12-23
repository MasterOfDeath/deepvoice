//! "Launch DeepVoice at login" support.
//!
//! macOS: a per-user LaunchAgent in ~/Library/LaunchAgents.
//! Linux: an XDG autostart desktop entry in ~/.config/autostart (honoured by
//! GNOME, KDE and most other desktop environments).

use std::fs;
use std::path::PathBuf;

#[cfg(target_os = "macos")]
fn launch_agent_path() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var("HOME").ok()?);
    Some(home.join("Library/LaunchAgents/com.deepvoice.app.plist"))
}

#[cfg(target_os = "linux")]
fn autostart_entry_path() -> Option<PathBuf> {
    let base = match std::env::var("XDG_CONFIG_HOME") {
        Ok(dir) => PathBuf::from(dir),
        Err(_) => PathBuf::from(std::env::var("HOME").ok()?).join(".config"),
    };
    Some(base.join("autostart/deepvoice.desktop"))
}

#[cfg(target_os = "macos")]
fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Enable/disable autostart. Does not launch a second copy immediately; the
/// desktop starts DeepVoice at the next login.
pub fn apply(enabled: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;

    #[cfg(target_os = "macos")]
    {
        let path = launch_agent_path().ok_or_else(|| "HOME is not set".to_string())?;
        if !enabled {
            if path.exists() {
                fs::remove_file(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            }
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
        }
        let exe_xml = xml_escape(&exe.to_string_lossy());
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n\
             <dict>\n\
               <key>Label</key><string>com.deepvoice.app</string>\n\
               <key>ProgramArguments</key><array><string>{exe_xml}</string></array>\n\
               <key>RunAtLoad</key><true/>\n\
               <key>ProcessType</key><string>Interactive</string>\n\
               <key>LimitLoadToSessionType</key><string>Aqua</string>\n\
             </dict>\n\
             </plist>\n"
        );
        fs::write(&path, plist).map_err(|err| format!("{}: {err}", path.display()))?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        let path = autostart_entry_path().ok_or_else(|| "HOME/XDG_CONFIG_HOME is not set".to_string())?;
        if !enabled {
            if path.exists() {
                fs::remove_file(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            }
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
        }
        let exe = exe.to_string_lossy();
        let entry = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=DeepVoice\n\
             Comment=Local Russian voice typing with GigaAM\n\
             Exec=\"{exe}\"\n\
             Terminal=false\n\
             X-GNOME-Autostart-enabled=true\n\
             NoDisplay=true\n"
        );
        fs::write(&path, entry).map_err(|err| format!("{}: {err}", path.display()))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (enabled, exe);
        Err("Autostart is not implemented on this platform".into())
    }
}
