#[cfg(target_os = "macos")]
mod app;
mod audio;
#[allow(dead_code)]
mod autostart;
#[cfg(target_os = "macos")]
mod hotkey;
mod i18n;
#[cfg(target_os = "macos")]
mod insert;
#[cfg(target_os = "linux")]
mod linux_app;
#[cfg(target_os = "linux")]
mod linux_hotkey;
#[cfg(target_os = "linux")]
mod linux_tray;
#[cfg(target_os = "linux")]
mod linux_wayland;
#[cfg(target_os = "macos")]
mod micview;
mod model_download;
#[cfg(target_os = "macos")]
mod overlay;
#[cfg(target_os = "macos")]
mod perm;
mod settings;
mod signal;
mod smart;
#[cfg(target_os = "macos")]
mod settings_ui;
mod worker;

use anyhow::Result;
use std::path::PathBuf;

fn main() -> Result<()> {
    settings::migrate_legacy_install();
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("transcribe") => {
            let model = PathBuf::from(args.get(2).expect("model directory"));
            let wav = PathBuf::from(args.get(3).expect("wav file"));
            let text = worker::transcribe_wav(&wav, &model)?;
            println!("{text}");
            return Ok(());
        }
        Some("list-mics") => {
            for device in audio::input_devices() {
                println!(
                    "{}\t{}\t{}",
                    if device.is_default { "*" } else { "-" },
                    device.name,
                    device.id
                );
            }
            return Ok(());
        }
        Some("autostart") => {
            let enabled = matches!(args.get(2).map(String::as_str), Some("on" | "1" | "true"));
            autostart::apply(enabled).map_err(|error| anyhow::anyhow!(error))?;
            println!("autostart {}", if enabled { "on" } else { "off" });
            return Ok(());
        }
        Some("download") => {
            let (settings, _) = settings::AppSettings::load();
            let catalog = settings::ModelCatalog::load();
            let id = args.get(2).cloned().unwrap_or(settings.model_id.clone());
            let model = catalog
                .get(&id)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("unknown model id: {id}"))?;
            println!("Downloading {} to {}", model.name, model.dir().display());
            let (tx, rx) = std::sync::mpsc::channel();
            model_download::start(model.clone(), tx);
            let mut last_percent = 0u64;
            loop {
                match rx.recv() {
                    Ok(model_download::DownloadEvent::Progress { done, total, .. }) => {
                        let percent = if total == 0 { 100 } else { done.min(total) * 100 / total };
                        if percent >= last_percent + 5 || percent == 100 {
                            println!("{percent}%");
                            last_percent = percent;
                        }
                    }
                    Ok(model_download::DownloadEvent::Finished { result, .. }) => {
                        result.map_err(|error| anyhow::anyhow!(error))?;
                        break;
                    }
                    Err(_) => anyhow::bail!("download thread ended unexpectedly"),
                }
            }
            println!("MODEL_READY {}", model.dir().display());
            return Ok(());
        }
        Some("delete-model") => {
            let (settings, _) = settings::AppSettings::load();
            let catalog = settings::ModelCatalog::load();
            let id = args.get(2).cloned().unwrap_or(settings.model_id.clone());
            let model = catalog
                .get(&id)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("unknown model id: {id}"))?;
            if !model.installed() {
                println!("Model is not installed: {}", model.id);
                return Ok(());
            }
            std::fs::remove_dir_all(model.dir())
                .map_err(|error| anyhow::anyhow!("{}: {error}", model.dir().display()))?;
            println!("DELETED {}", model.dir().display());
            return Ok(());
        }
        Some("download-smart") => {
            let (settings, _) = settings::AppSettings::load();
            let catalog = settings::ModelCatalog::load_postprocess();
            let id = args
                .get(2)
                .cloned()
                .unwrap_or(settings.smart_model_id.clone());
            let model = catalog
                .get(&id)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("unknown Smart model id: {id}"))?;
            println!("Downloading {} to {}", model.name, model.dir().display());
            let (tx, rx) = std::sync::mpsc::channel();
            model_download::start(model.clone(), tx);
            let mut last_percent = 0u64;
            loop {
                match rx.recv() {
                    Ok(model_download::DownloadEvent::Progress { done, total, .. }) => {
                        let percent = if total == 0 { 100 } else { done.min(total) * 100 / total };
                        if percent >= last_percent + 5 || percent == 100 {
                            println!("{percent}%");
                            last_percent = percent;
                        }
                    }
                    Ok(model_download::DownloadEvent::Finished { result, .. }) => {
                        result.map_err(|error| anyhow::anyhow!(error))?;
                        break;
                    }
                    Err(_) => anyhow::bail!("download thread ended unexpectedly"),
                }
            }
            println!("SMART_MODEL_READY {}", model.dir().display());
            return Ok(());
        }
        Some("postprocess") => {
            let (settings, _) = settings::AppSettings::load();
            let catalog = settings::ModelCatalog::load_postprocess();
            let Some(model) = catalog.get(&settings.smart_model_id).filter(|m| m.installed()).or_else(|| {
                catalog.models.iter().find(|m| m.installed())
            }) else {
                anyhow::bail!("no installed Smart model (run: deepvoice download-smart)");
            };
            let text = args
                .get(2..)
                .filter(|parts| !parts.is_empty())
                .map(|parts| parts.join(" "))
                .ok_or_else(|| anyhow::anyhow!("usage: deepvoice postprocess <transcript>"))?;
            let engine = smart::SmartEngine::spawn();
            engine.postprocess(1, model.dir().join(&model.files[0].name), text, 0);
            let event = engine
                .rx
                .recv()
                .map_err(|_| anyhow::anyhow!("Smart worker stopped"))?;
            match event.result {
                Ok(text) => println!("{text}"),
                Err(error) => anyhow::bail!("Smart cleanup failed: {error}"),
            }
            return Ok(());
        }
        Some("record-test") => {
            let seconds: u64 = args.get(2).and_then(|value| value.parse().ok()).unwrap_or(3);
            let (settings, _) = settings::AppSettings::load();
            let model = settings::ModelCatalog::load()
                .get(&settings.model_id)
                .map(|model| model.dir())
                .ok_or_else(|| anyhow::anyhow!("no model"))?;
            let worker = worker::WorkerHandle::spawn(0);
            worker.send(worker::WorkerMsg::Start {
                token: 1,
                model_dir: model,
            });
            let mut capture = audio::start(worker.tx.clone(), settings.mic_priority.clone());
            std::thread::sleep(std::time::Duration::from_secs(seconds));
            capture.stop();
            worker.send(worker::WorkerMsg::Stop { token: 1 });
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            let mut final_text = String::new();
            while std::time::Instant::now() < deadline {
                if let Ok(event) = worker.rx.recv_timeout(std::time::Duration::from_millis(200)) {
                    match event {
                        worker::WorkerEvent::CaptureStarted { name } => eprintln!("MIC: {name}"),
                        worker::WorkerEvent::ModelLoaded { load_ms, .. } => eprintln!("LOADED_MS={load_ms}"),
                        worker::WorkerEvent::Partial { text, .. } => eprintln!("PARTIAL: {text}"),
                        worker::WorkerEvent::Finished { text, error, elapsed_ms, .. } => {
                            if let Some(error) = error { eprintln!("ERROR: {error}"); }
                            eprintln!("ELAPSED_MS={elapsed_ms}");
                            final_text = text;
                            break;
                        }
                        worker::WorkerEvent::LoadError { message, .. } => {
                            anyhow::bail!("load error: {message}");
                        }
                        worker::WorkerEvent::CaptureError(error) => {
                            anyhow::bail!("capture error: {error:?}");
                        }
                        _ => {}
                    }
                }
            }
            println!("{final_text}");
            return Ok(());
        }
        None => {}
        Some(other) => {
            eprintln!("Unknown command: {other}");
            std::process::exit(2);
        }
    }
    #[cfg(target_os = "macos")]
    {
        app::run()
    }
    #[cfg(target_os = "linux")]
    {
        linux_app::run()
    }
}
