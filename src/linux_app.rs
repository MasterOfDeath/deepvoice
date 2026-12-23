//! Linux front-end. It shares settings, GigaAM inference, model download and
//! the audio pipeline with the macOS build; only the native chrome differs.
//! Tested on Debian 13 (GNOME on X11). Uses eframe/egui for both the Settings
//! window and a separate always-on-top HUD viewport.

use crate::audio::{self, CaptureFailure, CaptureHandle, InputDeviceInfo};
use crate::autostart;
use crate::signal::HotkeySignal;
use crate::i18n::{self, t, tf};
use crate::linux_hotkey::{self, LinuxHotkey};
use crate::{linux_tray, linux_wayland};
use crate::model_download::{self, DownloadEvent};
use crate::smart::SmartEngine;
use crate::settings::{
    AppSettings, DictionaryError, HotkeyId, InputMode, MicPreference, ModelCatalog, StyleCatalog,
    UNLOAD_AFTER_EACH, apply_dictionary, format_dictionary_text, parse_dictionary_text,
};
use crate::worker::{WorkerEvent, WorkerHandle, WorkerMsg};
use eframe::egui::{self, Color32, RichText};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::fs;
use std::time::{Duration, Instant};

const SETTINGS_W: f32 = 820.0;
const SETTINGS_H: f32 = 880.0;
const HUD_W: f32 = 720.0;
const HUD_H: f32 = 148.0;
const ROW_HEIGHT: f32 = 41.0;
const ROW_BODY: f32 = 38.0;
const TAP_MAX: Duration = Duration::from_millis(350);
const DOUBLE_TAP_WINDOW: Duration = Duration::from_millis(360);
const ERROR_BANNER_SECONDS: u64 = 6;

fn hud_viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("deepvoice-hud")
}

#[derive(Clone, Debug, Default)]
struct HudState {
    visible: bool,
    loading: bool,
    text: String,
}

#[derive(Clone, Debug)]
struct DownloadProgress {
    model_id: String,
    file: String,
    done: u64,
    total: u64,
}

#[derive(Clone, Debug)]
struct LinuxMicRow {
    title: String,
    subtitle: String,
    present: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Holding,
    ListeningToggle,
    WaitingSecond,
    Finishing,
}

pub fn run() -> anyhow::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("DeepVoice — Settings")
        .with_app_id("deepvoice")
        .with_inner_size([SETTINGS_W, SETTINGS_H])
        .with_min_inner_size([SETTINGS_W, 600.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/AppIcon-128.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "DeepVoice",
        options,
        Box::new(|cc| Ok(Box::new(LinuxApp::new(cc)))),
    )
    .map_err(|err| anyhow::anyhow!("eframe: {err}"))
}

struct LinuxApp {
    settings: AppSettings,
    models: ModelCatalog,
    post_models: ModelCatalog,
    styles: StyleCatalog,
    devices: Vec<InputDeviceInfo>,
    worker: WorkerHandle,
    smart_engine: SmartEngine,
    hud: Arc<Mutex<HudState>>,
    hotkey_rx: Receiver<HotkeySignal>,
    hotkey_tx: Sender<HotkeySignal>,
    hotkey_listener: Option<LinuxHotkey>,
    wayland_shortcut: Option<linux_wayland::WaylandShortcut>,
    wayland_input: Option<linux_wayland::WaylandInput>,
    tray: Option<linux_tray::LinuxTray>,
    tray_rx: Receiver<linux_tray::TrayCommand>,
    allow_close: bool,
    phase: Phase,
    active_token: u64,
    capture: Option<CaptureHandle>,
    capture_error: Option<CaptureFailure>,
    first_press_at: Option<Instant>,
    double_deadline: Option<Instant>,
    model_loaded: bool,
    model_loading: bool,
    loaded_model_id: Option<String>,
    active_mic: Option<String>,
    error_banner_until: Option<Instant>,
    target_window: Option<String>,
    dict_draft: String,
    dict_status: String,
    dict_error: bool,
    status: String,
    status_error: bool,
    mic_selected: Option<usize>,
    mic_dragging: Option<usize>,
    download_tx: Sender<DownloadEvent>,
    download_rx: Receiver<DownloadEvent>,
    download: Option<DownloadProgress>,
    tick_count: u64,
    initialized: bool,
    window_title: String,
}

impl LinuxApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        install_cyrillic_font(&cc.egui_ctx);
        i18n::set_current(&i18n::resolve_language("auto"));
        let (mut settings, warning) = AppSettings::load();
        let models = ModelCatalog::load();
        let post_models = ModelCatalog::load_postprocess();
        let styles = StyleCatalog::load();
        if models.get(&settings.model_id).is_none() {
            if let Some(first) = models.models.first() {
                settings.model_id = first.id.clone();
            }
        }
        if styles.get(&settings.style_id).is_none() {
            if let Some(first) = styles.styles.first() {
                settings.style_id = first.id.clone();
            }
        }
        if post_models.get(&settings.smart_model_id).is_none() {
            if let Some(first) = post_models.models.first() {
                settings.smart_model_id = first.id.clone();
            }
        }
        if !settings.hotkey.supported_on_linux() {
            settings.hotkey = HotkeyId::CtrlAltSpace;
        }
        i18n::set_current(&i18n::resolve_language(&settings.language));
        let mut devices = audio::input_devices();
        if merge_devices(&mut settings, &devices) {
            let _ = settings.save();
        }
        let (hotkey_tx, hotkey_rx) = mpsc::channel();
        let (download_tx, download_rx) = mpsc::channel();
        let (tray_tx, tray_rx) = mpsc::channel();
        let dict_draft = format_dictionary_text(&settings.replacements);
        let mut app = Self {
            settings,
            models,
            post_models,
            styles,
            devices: {
                let _ = &mut devices;
                devices
            },
            worker: WorkerHandle::spawn(0),
            smart_engine: SmartEngine::spawn(),
            hud: Arc::new(Mutex::new(HudState::default())),
            hotkey_rx,
            hotkey_tx,
            hotkey_listener: None,
            wayland_shortcut: None,
            wayland_input: None,
            tray: None,
            tray_rx,
            allow_close: false,
            phase: Phase::Idle,
            active_token: 0,
            capture: None,
            capture_error: None,
            first_press_at: None,
            double_deadline: None,
            model_loaded: false,
            model_loading: false,
            loaded_model_id: None,
            active_mic: None,
            error_banner_until: None,
            target_window: None,
            dict_draft,
            dict_status: String::new(),
            dict_error: false,
            status: warning.unwrap_or_default(),
            status_error: false,
            mic_selected: None,
            mic_dragging: None,
            download_tx,
            download_rx,
            download: None,
            tick_count: 0,
            initialized: false,
            window_title: String::new(),
        };
        match linux_tray::spawn(tray_tx) {
            Ok(tray) => app.tray = Some(tray),
            Err(error) => {
                eprintln!("DeepVoice: {error}");
                app.set_status(&t("tray.unavailable"), false);
            }
        }
        if linux_wayland::is_wayland_session() {
            match linux_wayland::spawn_input() {
                Ok(input) => app.wayland_input = Some(input),
                Err(error) => eprintln!("DeepVoice: {error}"),
            }
        }
        let idle = if app.settings.unload_after_each {
            0
        } else {
            linux_idle_secs(app.settings.idle_minutes)
        };
        app.worker.send(WorkerMsg::SetIdleSecs(idle));
        app.worker.send(WorkerMsg::SetUnloadAfterEach(app.settings.unload_after_each));
        app.restart_hotkey();
        app.initialized = true;
        app
    }

    fn restart_hotkey(&mut self) {
        if let Some(mut listener) = self.hotkey_listener.take() {
            listener.stop();
        }
        if let Some(mut listener) = self.wayland_shortcut.take() {
            listener.stop();
        }
        if linux_wayland::is_wayland_session() {
            match linux_wayland::spawn_shortcut(self.settings.hotkey, self.hotkey_tx.clone()) {
                Ok(listener) => self.wayland_shortcut = Some(listener),
                Err(error) => self.set_status(&error, true),
            }
        } else {
            match linux_hotkey::spawn(self.settings.hotkey, self.hotkey_tx.clone()) {
                Ok(listener) => self.hotkey_listener = Some(listener),
                Err(error) => self.set_status(&error, true),
            }
        }
    }

    fn set_status(&mut self, message: &str, error: bool) {
        self.status = message.to_string();
        self.status_error = error;
        if error {
            eprintln!("DeepVoice: {message}");
        }
    }

    fn update_hud<F: FnOnce(&mut HudState)>(&self, update: F) {
        if let Ok(mut hud) = self.hud.lock() {
            update(&mut hud);
        }
    }

    fn show_hud_loading(&self, loading: bool) {
        self.update_hud(|hud| {
            hud.visible = true;
            hud.loading = loading;
            hud.text.clear();
        });
    }

    fn hide_hud(&self) {
        self.update_hud(|hud| hud.visible = false);
    }

    fn present_error(&mut self, message: &str) {
        self.error_banner_until = Some(Instant::now() + Duration::from_secs(ERROR_BANNER_SECONDS));
        self.update_hud(|hud| {
            hud.visible = true;
            hud.loading = false;
            hud.text = message.to_string();
        });
        self.set_status(message, true);
    }

    fn poll_worker(&mut self) {
        let mut events = Vec::new();
        loop {
            match self.worker.rx.try_recv() {
                Ok(event) => events.push(event),
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        for event in events {
            self.handle_worker_event(event);
        }
    }

    fn handle_worker_event(&mut self, event: WorkerEvent) {
        match event {
            WorkerEvent::LoadStarted { token, .. } => {
                if token == self.active_token {
                    self.model_loading = true;
                }
            }
            WorkerEvent::ModelLoaded { token, .. } => {
                if token != self.active_token {
                    return;
                }
                self.model_loaded = true;
                self.model_loading = false;
                self.loaded_model_id = self.session_model().map(str::to_string);
                if matches!(self.phase, Phase::Holding | Phase::ListeningToggle) {
                    self.update_hud(|hud| {
                        hud.loading = false;
                        hud.text.clear();
                    });
                }
            }
            WorkerEvent::Partial { token, text } => {
                if token == self.active_token
                    && matches!(self.phase, Phase::Holding | Phase::ListeningToggle)
                {
                    let filtered =
                        apply_dictionary(&text, &self.settings.effective_replacements(&self.styles));
                    self.update_hud(|hud| {
                        hud.loading = false;
                        hud.text = filtered;
                    });
                }
            }
            WorkerEvent::Finished {
                token,
                text,
                elapsed_ms,
                error,
            } => {
                if token != self.active_token {
                    return;
                }
                self.phase = Phase::Idle;
                self.model_loading = false;
                self.first_press_at = None;
                self.double_deadline = None;
                self.hide_hud();
                let filtered =
                    apply_dictionary(&text, &self.settings.effective_replacements(&self.styles))
                        .trim()
                        .to_string();
                let mut messages = Vec::new();
                if let Some(detail) = error {
                    messages.push(tf("error.recognition", &[("detail", &detail)]));
                }
                if let Some(failure) = self.capture_error.take() {
                    messages.push(self.describe_capture_failure(&failure));
                }
                if !filtered.is_empty() && messages.is_empty() && self.settings.smart_enabled {
                    let model = self
                        .post_models
                        .get(&self.settings.smart_model_id)
                        .filter(|model| model.installed())
                        .cloned();
                    if let Some(model) = model {
                        self.phase = Phase::Finishing;
                        let path = model.dir().join(&model.files[0].name);
                        self.set_status(&t("smart.processing"), false);
                        self.smart_engine
                            .postprocess(token, path, filtered, elapsed_ms);
                        return;
                    }
                    messages.push(t("smart.model_missing"));
                }
                self.finish_dictation_text(&filtered, elapsed_ms, messages);
            }
            WorkerEvent::LoadError { token, message } => {
                if token != self.active_token {
                    return;
                }
                self.phase = Phase::Idle;
                self.model_loading = false;
                self.model_loaded = false;
                self.loaded_model_id = None;
                if let Some(mut capture) = self.capture.take() {
                    capture.stop();
                }
                self.present_error(&tf("error.load_model", &[("detail", &message)]));
            }
            WorkerEvent::Unloaded { idle } => {
                self.model_loaded = false;
                self.model_loading = false;
                self.loaded_model_id = None;
                if idle {
                    self.set_status(&t("status.model_unloaded"), false);
                }
            }
            WorkerEvent::CaptureStarted { name } => {
                self.active_mic = Some(name);
            }
            WorkerEvent::CaptureError(failure) => {
                if self.phase == Phase::Finishing {
                    self.capture_error = Some(failure);
                } else if matches!(self.phase, Phase::Holding | Phase::ListeningToggle) {
                    self.capture_error = Some(failure);
                    self.stop_recording();
                } else {
                    let message = self.describe_capture_failure(&failure);
                    self.present_error(&message);
                }
            }
        }
    }

    fn finish_dictation_text(&mut self, text: &str, elapsed_ms: u128, mut messages: Vec<String>) {
        if !text.is_empty() {
            self.deliver_text(text);
        } else if messages.is_empty() {
            self.set_status(&t("status.no_speech"), false);
        }
        if !messages.is_empty() {
            self.present_error(&messages.join("\n"));
        }
        eprintln!(
            "DeepVoice: dictation finished in {elapsed_ms} ms ({} chars)",
            text.chars().count()
        );
    }

    fn poll_smart(&mut self) {
        while let Ok(event) = self.smart_engine.rx.try_recv() {
            if event.token != self.active_token {
                continue;
            }
            self.phase = Phase::Idle;
            match event.result {
                Ok(text) if !text.trim().is_empty() => {
                    self.set_status("", false);
                    self.finish_dictation_text(text.trim(), event.elapsed_ms, Vec::new());
                }
                Ok(_) => self.finish_dictation_text(
                    &event.original,
                    event.elapsed_ms,
                    vec![t("smart.empty_output")],
                ),
                Err(detail) => self.finish_dictation_text(
                    &event.original,
                    event.elapsed_ms,
                    vec![tf("smart.error", &[("detail", &detail)])],
                ),
            }
        }
    }

    fn session_model(&self) -> Option<&str> {
        if !self.model_loaded {
            return None;
        }
        self.models.get(&self.settings.model_id).map(|model| model.id.as_str())
    }

    fn describe_capture_failure(&self, failure: &CaptureFailure) -> String {
        let detail = match failure {
            CaptureFailure::NoDevice => return t("error.no_microphone"),
            CaptureFailure::NoneAvailable => return t("error.mic_unavailable"),
            CaptureFailure::Config(detail)
            | CaptureFailure::UnsupportedFormat(detail)
            | CaptureFailure::Open(detail)
            | CaptureFailure::Start(detail)
            | CaptureFailure::Runtime(detail) => detail.clone(),
        };
        tf("error.microphone", &[("detail", &detail)])
    }

    fn poll_downloads(&mut self) {
        let mut events = Vec::new();
        loop {
            match self.download_rx.try_recv() {
                Ok(event) => events.push(event),
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        for event in events {
            match event {
                DownloadEvent::Progress {
                    model_id,
                    file,
                    done,
                    total,
                } => {
                    let is_smart = self.post_models.get(&model_id).is_some();
                    if self
                        .download
                        .as_ref()
                        .is_some_and(|progress| progress.model_id == model_id)
                    {
                        self.download = Some(DownloadProgress {
                            model_id,
                            file: file.clone(),
                            done,
                            total,
                        });
                        let percent = if total == 0 { 0 } else { (done.min(total) * 100 / total) };
                        self.set_status(
                            &tf(
                                if is_smart {
                                    "smart.downloading_status"
                                } else {
                                    "model.downloading_status"
                                },
                                &[("file", &file), ("percent", &percent.to_string())],
                            ),
                            false,
                        );
                    }
                }
                DownloadEvent::Finished { model_id, result } => {
                    if self
                        .download
                        .as_ref()
                        .is_some_and(|progress| progress.model_id == model_id)
                    {
                        self.download = None;
                    }
                    match result {
                        Ok(()) => self.set_status(&t("model.downloaded"), false),
                        Err(detail) => {
                            self.set_status(&tf("model.download_error", &[("detail", &detail)]), true)
                        }
                    }
                }
            }
        }
    }

    fn poll_hotkeys(&mut self) {
        let mut signals = Vec::new();
        loop {
            match self.hotkey_rx.try_recv() {
                Ok(signal) => signals.push(signal),
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        for signal in signals {
            self.on_hotkey(signal);
        }
    }

    fn on_hotkey(&mut self, signal: HotkeySignal) {
        if signal.down {
            match self.phase {
                Phase::Idle => {
                    if self.settings.input_mode == InputMode::Hold {
                        self.start_recording();
                    } else {
                        self.first_press_at = Some(Instant::now());
                    }
                }
                Phase::WaitingSecond => self.start_recording(),
                Phase::ListeningToggle => self.stop_recording(),
                Phase::Holding | Phase::Finishing => {}
            }
        } else {
            match self.phase {
                Phase::Holding => self.stop_recording(),
                Phase::Idle if self.settings.input_mode == InputMode::DoubleTap => {
                    if let Some(started) = self.first_press_at.take() {
                        if started.elapsed() <= TAP_MAX {
                            self.phase = Phase::WaitingSecond;
                            self.double_deadline = Some(Instant::now() + DOUBLE_TAP_WINDOW);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn start_recording(&mut self) {
        let Some(model) = self.models.get(&self.settings.model_id).cloned() else {
            self.present_error(&t("error.no_model"));
            return;
        };
        if !model.installed() {
            self.present_error(&tf("error.model_missing", &[("name", &model.name)]));
            return;
        }
        refresh_devices(&mut self.settings, &mut self.devices);
        self.target_window = if linux_wayland::is_wayland_session() {
            None
        } else {
            linux_insert::active_window()
        };
        self.active_token = self.active_token.wrapping_add(1);
        let token = self.active_token;
        self.capture_error = None;
        self.error_banner_until = None;
        self.first_press_at = None;
        self.double_deadline = None;
        self.phase = if self.settings.input_mode == InputMode::Hold {
            Phase::Holding
        } else {
            Phase::ListeningToggle
        };
        let needs_load = !self.model_loaded
            || self.loaded_model_id.as_deref() != Some(model.id.as_str());
        self.model_loading = needs_load;
        self.show_hud_loading(needs_load);
        self.worker.send(WorkerMsg::Start {
            token,
            model_dir: model.dir(),
        });
        self.capture = Some(audio::start(
            self.worker.tx.clone(),
            self.settings.mic_priority.clone(),
        ));
    }

    fn stop_recording(&mut self) {
        if !matches!(self.phase, Phase::Holding | Phase::ListeningToggle) {
            return;
        }
        self.phase = Phase::Finishing;
        self.hide_hud();
        if let Some(mut capture) = self.capture.take() {
            capture.stop();
        }
        self.worker.send(WorkerMsg::Stop {
            token: self.active_token,
        });
    }

    fn deliver_text(&mut self, text: &str) {
        if linux_wayland::is_wayland_session() {
            if let Some(input) = self.wayland_input.as_ref() {
                input.send(text);
            } else {
                self.set_status(&t("wayland.input_unavailable"), true);
            }
        } else {
            linux_insert::type_text(text, self.target_window.take());
        }
    }

    fn delete_selected_model(&mut self) {
        if self.phase != Phase::Idle || self.model_loading {
            self.set_status(&t("model.delete_busy"), true);
            return;
        }
        if self.download.is_some() {
            return;
        }
        let Some(model) = self.models.get(&self.settings.model_id).cloned() else {
            return;
        };
        if !model.installed() {
            return;
        }
        let was_loaded = self.loaded_model_id.as_deref() == Some(model.id.as_str());
        if was_loaded {
            self.worker.send(WorkerMsg::UnloadNow);
            self.model_loaded = false;
            self.model_loading = false;
            self.loaded_model_id = None;
        }
        match fs::remove_dir_all(model.dir()) {
            Ok(()) => self.set_status(&t("model.deleted"), false),
            Err(error) => self.set_status(
                &tf("model.delete_failed", &[("detail", &error.to_string())]),
                true,
            ),
        }
    }

    fn tick_timers(&mut self, now: Instant) {
        if let Some(deadline) = self.double_deadline {
            if now >= deadline {
                self.double_deadline = None;
                if self.phase == Phase::WaitingSecond {
                    self.phase = Phase::Idle;
                }
            }
        }
        if let Some(until) = self.error_banner_until {
            if now >= until && self.phase == Phase::Idle {
                self.hide_hud();
                self.error_banner_until = None;
            }
        }
        self.tick_count = self.tick_count.wrapping_add(1);
    }

    fn merge_download_and_devices_if_needed(&mut self) {}

    fn refresh_devices_now(&mut self) {
        refresh_devices(&mut self.settings, &mut self.devices);
        self.set_status(&t("status.mic_refreshed"), false);
    }

    fn mic_rows(&self) -> Vec<LinuxMicRow> {
        let default_name = self
            .devices
            .iter()
            .find(|device| device.is_default)
            .map(|device| device.name.as_str());
        let system_sub = default_name
            .map(|name| tf("mic.system_default_sub", &[("name", name)]))
            .unwrap_or_else(|| t("mic.system_default_unknown"));
        self.settings
            .mic_priority
            .iter()
            .map(|preference| match preference {
                MicPreference::SystemDefault => LinuxMicRow {
                    title: t("mic.system_default"),
                    subtitle: system_sub.clone(),
                    present: default_name.is_some(),
                },
                MicPreference::Device { id, name } => {
                    let found = self.devices.iter().find(|device| &device.id == id);
                    let subtitle = match found {
                        Some(device) if device.is_default => t("mic.connected_default"),
                        Some(_) => t("mic.connected"),
                        None => t("mic.missing"),
                    };
                    LinuxMicRow {
                        title: name.clone(),
                        subtitle,
                        present: found.is_some(),
                    }
                }
            })
            .collect()
    }

    fn move_mic_selected(&mut self, delta: isize) {
        let Some(selected) = self.mic_selected else {
            return;
        };
        let Some(target) = selected.checked_add_signed(delta) else {
            return;
        };
        if target >= self.settings.mic_priority.len() {
            return;
        }
        self.settings.mic_priority.swap(selected, target);
        self.mic_selected = Some(target);
        let _ = self.settings.save();
        self.set_status(&t("status.mic_reordered"), false);
    }

    fn reorder_mic(&mut self, from: usize, slot: usize) {
        let len = self.settings.mic_priority.len();
        if from >= len {
            return;
        }
        let mut to = slot.min(len);
        if to > from {
            to -= 1;
        }
        if to != from {
            let pref = self.settings.mic_priority.remove(from);
            self.settings.mic_priority.insert(to, pref);
            self.mic_selected = Some(to);
            let _ = self.settings.save();
            self.set_status(&t("status.mic_reordered"), false);
        }
    }

    fn start_download(&mut self) {
        if self.download.is_some() {
            return;
        }
        let Some(model) = self.models.get(&self.settings.model_id).cloned() else {
            return;
        };
        if model.installed() {
            return;
        }
        let total = model.total_bytes().max(1);
        let file = model.files.first().map(|file| file.name.clone()).unwrap_or_default();
        self.download = Some(DownloadProgress {
            model_id: model.id.clone(),
            file,
            done: 0,
            total,
        });
        self.set_status(&t("model.download_started"), false);
        model_download::start(model, self.download_tx.clone());
    }

    fn start_smart_download(&mut self) {
        if self.download.is_some() {
            return;
        }
        let Some(model) = self.post_models.get(&self.settings.smart_model_id).cloned() else {
            return;
        };
        if model.installed() {
            return;
        }
        let total = model.total_bytes().max(1);
        let file = model.files.first().map(|file| file.name.clone()).unwrap_or_default();
        self.download = Some(DownloadProgress {
            model_id: model.id.clone(),
            file,
            done: 0,
            total,
        });
        self.set_status(&t("model.download_started"), false);
        model_download::start(model, self.download_tx.clone());
    }

    fn delete_smart_model(&mut self) {
        if self.phase != Phase::Idle || self.model_loading {
            self.set_status(&t("smart.delete_busy"), true);
            return;
        }
        if self.download.is_some() {
            return;
        }
        let Some(model) = self.post_models.get(&self.settings.smart_model_id).cloned() else {
            return;
        };
        if !model.installed() {
            return;
        }
        self.smart_engine.unload();
        match fs::remove_dir_all(model.dir()) {
            Ok(()) => self.set_status(&t("smart.deleted"), false),
            Err(error) => self.set_status(
                &tf("smart.delete_failed", &[("detail", &error.to_string())]),
                true,
            ),
        }
    }
}

impl eframe::App for LinuxApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_tray_commands(ctx);
        if ctx.input(|input| input.viewport().close_requested())
            && self.tray.is_some()
            && !self.allow_close
        {
            // Like the macOS status item, a Linux tray app keeps running in
            // the background. "Quit DeepVoice" is in the tray menu.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        self.poll_worker();
        self.poll_smart();
        self.poll_downloads();
        self.poll_hotkeys();
        self.tick_timers(Instant::now());
        let desired_title = t("window.settings");
        if desired_title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(desired_title.clone()));
            self.window_title = desired_title;
        }
        // The worker and X11 listener are plain threads, so a short periodic
        // repaint is the simplest reliable wake-up across X11/Wayland.
        ctx.request_repaint_after(Duration::from_millis(33));

        egui::CentralPanel::default().show(ctx, |ui| {
            self.draw_settings(ui);
        });
        self.show_hud_viewport(ctx);
    }
}

impl LinuxApp {
    fn poll_tray_commands(&mut self, ctx: &egui::Context) {
        while let Ok(command) = self.tray_rx.try_recv() {
            match command {
                linux_tray::TrayCommand::ShowSettings => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                linux_tray::TrayCommand::UnloadModel => {
                    if self.phase == Phase::Idle {
                        self.worker.send(WorkerMsg::UnloadNow);
                    }
                }
                linux_tray::TrayCommand::Quit => {
                    self.allow_close = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn show_hud_viewport(&self, ctx: &egui::Context) {
        let state = self.hud.lock().map(|hud| hud.clone()).unwrap_or_default();
        let id = hud_viewport_id();
        if !state.visible {
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Visible(false));
            return;
        }
        let monitor = ctx.input(|input| {
            input
                .viewport()
                .monitor_size
                .unwrap_or_else(|| egui::vec2(1920.0, 1080.0))
        });
        let pos = egui::pos2(
            ((monitor.x - HUD_W) / 2.0).max(0.0),
            (monitor.y - HUD_H - 100.0).max(0.0),
        );
        let builder = egui::ViewportBuilder::default()
            .with_title("DeepVoice HUD")
            .with_inner_size([HUD_W, HUD_H])
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false)
            .with_position(pos);
        let state = Arc::clone(&self.hud);
        ctx.show_viewport_deferred(id, builder, move |ctx, _class| {
            draw_hud(ctx, &state);
        });
        ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Visible(true));
    }

    fn draw_settings(&mut self, ui: &mut egui::Ui) {
        let lang = i18n::current();
        let _ = lang;
        ui.horizontal(|ui| {
            ui.heading(RichText::new("DeepVoice").size(30.0).strong());
        });
        ui.label(RichText::new(t("app.tagline")).color(Color32::from_gray(170)));
        if !self.status.is_empty() {
            let color = if self.status_error {
                Color32::from_rgb(255, 120, 120)
            } else {
                Color32::from_gray(170)
            };
            ui.colored_label(color, &self.status);
        }
        ui.add_space(6.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.heading(t("section.model"));
                let old_model = self.settings.model_id.clone();
                egui::ComboBox::from_id_salt("model")
                    .width(600.0)
                    .selected_text(
                        self.models
                            .get(&self.settings.model_id)
                            .map(|model| model.name.clone())
                            .unwrap_or_default(),
                    )
                    .show_ui(ui, |ui| {
                        for model in &self.models.models {
                            let label = if model.installed() {
                                format!("{} · {} MB", model.name, model.size_mb)
                            } else {
                                format!("{} — {}", model.name, t("model.not_installed"))
                            };
                            ui.selectable_value(&mut self.settings.model_id, model.id.clone(), label);
                        }
                    });
                if self.settings.model_id != old_model {
                    let _ = self.settings.save();
                    self.worker.send(WorkerMsg::UnloadNow);
                    self.model_loaded = false;
                    self.model_loading = false;
                    self.loaded_model_id = None;
                }
                let model_installed = self
                    .models
                    .get(&self.settings.model_id)
                    .is_some_and(|model| model.installed());
                ui.horizontal(|ui| {
                    let state = if self.model_loading {
                        t("model.loading")
                    } else if self.model_loaded {
                        t("model.loaded")
                    } else {
                        t("model.unloaded")
                    };
                    ui.label(RichText::new(state).color(Color32::from_gray(170)));
                    if let Some(download) = self
                        .download
                        .as_ref()
                        .filter(|download| self.models.get(&download.model_id).is_some())
                    {
                        let fraction = if download.total == 0 {
                            0.0
                        } else {
                            (download.done as f32 / download.total as f32).clamp(0.0, 1.0)
                        };
                        ui.add(
                            egui::ProgressBar::new(fraction)
                                .desired_width(280.0)
                                .text(format!("{}%", (fraction * 100.0).round() as u64)),
                        );
                    } else if !model_installed {
                        if ui.button(t("model.download_button")).clicked() {
                            self.start_download();
                        }
                    }
                    if ui
                        .add_enabled(
                            self.model_loaded || self.model_loading,
                            egui::Button::new(t("model.unload_button")),
                        )
                        .clicked()
                    {
                        self.worker.send(WorkerMsg::UnloadNow);
                    }
                    if model_installed
                        && ui.button(t("model.delete_button")).clicked()
                    {
                        self.delete_selected_model();
                    }
                    if ui.button(t("model.search_button")).clicked() {
                        let _ = std::process::Command::new("xdg-open")
                            .arg("https://huggingface.co/models?search=gigaam%20onnx&library=onnx")
                            .spawn();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(t("model.idle_label"));
                    let old_idle = if self.settings.unload_after_each {
                        UNLOAD_AFTER_EACH
                    } else {
                        self.settings.idle_minutes
                    };
                    let mut idle = old_idle;
                    egui::ComboBox::from_id_salt("idle")
                        .selected_text(idle_title(idle))
                        .show_ui(ui, |ui| {
                            for value in [15u64, 30, 60, 0, UNLOAD_AFTER_EACH] {
                                ui.selectable_value(&mut idle, value, idle_title(value));
                            }
                        });
                    if idle != old_idle {
                        let unload_after_each = idle == UNLOAD_AFTER_EACH;
                        self.settings.unload_after_each = unload_after_each;
                        self.settings.idle_minutes = if unload_after_each { 0 } else { idle };
                        let _ = self.settings.save();
                        self.worker.send(WorkerMsg::SetIdleSecs(if unload_after_each {
                            0
                        } else {
                            linux_idle_secs(idle)
                        }));
                        self.worker.send(WorkerMsg::SetUnloadAfterEach(unload_after_each));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(t("style.label"));
                    let old_style = self.settings.style_id.clone();
                    egui::ComboBox::from_id_salt("style")
                        .width(460.0)
                        .selected_text(self.style_title(&self.settings.style_id))
                        .show_ui(ui, |ui| {
                            for style in &self.styles.styles {
                                let title = self.style_title(&style.id);
                                ui.selectable_value(&mut self.settings.style_id, style.id.clone(), title);
                            }
                        });
                    if old_style != self.settings.style_id {
                        let _ = self.settings.save();
                    }
                });
                ui.label(
                    RichText::new(self.style_summary(&self.settings.style_id))
                        .small()
                        .color(Color32::from_gray(170)),
                );
                ui.label(
                    RichText::new(t("style.note"))
                        .small()
                        .color(Color32::from_gray(150)),
                );
                ui.add_space(8.0);

                ui.heading(t("section.smart"));
                let smart_toggled = ui
                    .checkbox(&mut self.settings.smart_enabled, t("smart.enable"))
                    .changed();
                if smart_toggled {
                    let _ = self.settings.save();
                    if !self.settings.smart_enabled {
                        self.smart_engine.unload();
                    }
                }
                ui.horizontal(|ui| {
                    ui.label(t("smart.model_label"));
                    let old_smart_model = self.settings.smart_model_id.clone();
                    let selected_text = self
                        .post_models
                        .get(&self.settings.smart_model_id)
                        .map(|model| model.name.clone())
                        .unwrap_or_default();
                    egui::ComboBox::from_id_salt("smart_model")
                        .width(520.0)
                        .selected_text(selected_text)
                        .show_ui(ui, |ui| {
                            for model in &self.post_models.models {
                                let label = if model.installed() {
                                    format!("{} · {} MB", model.name, model.size_mb)
                                } else {
                                    format!("{} — {}", model.name, t("model.not_installed"))
                                };
                                ui.selectable_value(
                                    &mut self.settings.smart_model_id,
                                    model.id.clone(),
                                    label,
                                );
                            }
                        });
                    if old_smart_model != self.settings.smart_model_id {
                        let _ = self.settings.save();
                        self.smart_engine.unload();
                    }
                });
                let smart_installed = self
                    .post_models
                    .get(&self.settings.smart_model_id)
                    .is_some_and(|model| model.installed());
                ui.horizontal(|ui| {
                    if let Some(download) = self
                        .download
                        .as_ref()
                        .filter(|download| self.post_models.get(&download.model_id).is_some())
                    {
                        let fraction = if download.total == 0 {
                            0.0
                        } else {
                            (download.done as f32 / download.total as f32).clamp(0.0, 1.0)
                        };
                        ui.add(
                            egui::ProgressBar::new(fraction)
                                .desired_width(280.0)
                                .text(format!("{}%", (fraction * 100.0).round() as u64)),
                        );
                    } else if !smart_installed {
                        if ui.button(t("smart.download_button")).clicked() {
                            self.start_smart_download();
                        }
                    } else if ui.button(t("smart.delete_button")).clicked() {
                        self.delete_smart_model();
                    }
                    if ui.button(t("smart.search_button")).clicked() {
                        let _ = std::process::Command::new("xdg-open")
                            .arg("https://huggingface.co/models?library=gguf&sort=trending&search=instruct")
                            .spawn();
                    }
                });
                ui.label(
                    RichText::new(t(if smart_installed {
                        "smart.ready"
                    } else {
                        "smart.not_installed"
                    }))
                    .small()
                    .color(Color32::from_gray(170)),
                );
                ui.label(
                    RichText::new(t("smart.enable_hint"))
                        .small()
                        .color(Color32::from_gray(150)),
                );
                ui.label(
                    RichText::new(t("smart.note"))
                        .small()
                        .color(Color32::from_gray(150)),
                );
                if smart_toggled && self.settings.smart_enabled && !smart_installed {
                    self.set_status(&t("smart.model_missing"), false);
                }
                ui.add_space(8.0);

                ui.heading(t("section.input"));
                ui.horizontal(|ui| {
                    ui.label(t("input.hotkey"));
                    let old_hotkey = self.settings.hotkey;
                    egui::ComboBox::from_id_salt("hotkey")
                        .selected_text(self.settings.hotkey.localized_title())
                        .show_ui(ui, |ui| {
                            for id in HotkeyId::LINUX_OPTIONS {
                                ui.selectable_value(
                                    &mut self.settings.hotkey,
                                    id,
                                    id.localized_title(),
                                );
                            }
                        });
                    if old_hotkey != self.settings.hotkey {
                        let _ = self.settings.save();
                        self.restart_hotkey();
                        self.set_status(&t("status.settings_saved"), false);
                    }
                });
                ui.label(RichText::new(t("input.hotkey_hint_linux")).small().color(Color32::from_gray(150)));
                ui.horizontal(|ui| {
                    ui.label(t("input.mode"));
                    let old_mode = self.settings.input_mode;
                    egui::ComboBox::from_id_salt("mode")
                        .selected_text(mode_title(self.settings.input_mode))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.settings.input_mode, InputMode::Hold, t("mode.hold"));
                            ui.selectable_value(&mut self.settings.input_mode, InputMode::DoubleTap, t("mode.double"));
                        });
                    if old_mode != self.settings.input_mode {
                        self.first_press_at = None;
                        self.double_deadline = None;
                        if self.phase == Phase::WaitingSecond {
                            self.phase = Phase::Idle;
                        }
                        let _ = self.settings.save();
                        self.set_status(&t("status.settings_saved"), false);
                    }
                });
                ui.label(
                    RichText::new(mode_hint(self.settings.input_mode))
                        .small()
                        .color(Color32::from_gray(150)),
                );
                ui.label(
                    RichText::new(tf(
                        "input.current",
                        &[
                            ("hotkey", &self.settings.hotkey.localized_title()),
                            ("mode", &mode_title(self.settings.input_mode)),
                        ],
                    ))
                    .small()
                    .color(Color32::from_gray(170)),
                );
                ui.add_space(8.0);

                // Microphone priority list (drag rows or use Up/Down).
                ui.heading(t("section.microphone"));
                ui.label(RichText::new(t("mic.hint")).small().color(Color32::from_gray(150)));
                let rows = self.mic_rows();
                let list_top = ui.cursor().top();
                let old_spacing = ui.spacing().item_spacing.y;
                ui.spacing_mut().item_spacing.y = ROW_HEIGHT - ROW_BODY;
                for (index, row) in rows.iter().enumerate() {
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), ROW_BODY),
                        egui::Sense::click_and_drag(),
                    );
                    let selected = self.mic_selected == Some(index);
                    if response.clicked() {
                        self.mic_selected = Some(index);
                    }
                    if response.drag_started() {
                        self.mic_dragging = Some(index);
                        self.mic_selected = Some(index);
                    }
                    let fill = if selected {
                        Color32::from_rgba_unmultiplied(86, 130, 255, 55)
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 12)
                    };
                    ui.painter().rect_filled(rect, 9.0, fill);
                    let text_color = if row.present {
                        Color32::from_gray(235)
                    } else {
                        Color32::from_gray(120)
                    };
                    ui.painter().text(
                        egui::pos2(rect.left() + 47.0, rect.top() + 11.0),
                        egui::Align2::LEFT_CENTER,
                        format!("{}", index + 1),
                        egui::FontId::proportional(12.0),
                        Color32::from_gray(150),
                    );
                    ui.painter().text(
                        egui::pos2(rect.left() + 47.0, rect.top() + 12.0),
                        egui::Align2::LEFT_CENTER,
                        &row.title,
                        egui::FontId::proportional(13.0),
                        text_color,
                    );
                    ui.painter().text(
                        egui::pos2(rect.left() + 47.0, rect.top() + 27.5),
                        egui::Align2::LEFT_CENTER,
                        &row.subtitle,
                        egui::FontId::proportional(10.5),
                        Color32::from_gray(150),
                    );
                }
                ui.spacing_mut().item_spacing.y = old_spacing;
                if let Some(from) = self.mic_dragging {
                    let pointer = ui.ctx().pointer_interact_pos();
                    if ui.input(|input| input.pointer.any_down()) {
                        if let Some(pos) = pointer {
                            let slot = ((pos.y - list_top) / ROW_HEIGHT).round().clamp(0.0, rows.len() as f32) as usize;
                            let y = list_top + slot as f32 * ROW_HEIGHT;
                            ui.painter().line_segment(
                                [egui::pos2(ui.min_rect().left(), y), egui::pos2(ui.min_rect().right(), y)],
                                egui::Stroke::new(2.0, Color32::from_rgb(93, 151, 255)),
                            );
                        }
                    } else {
                        if let Some(pos) = pointer {
                            self.reorder_mic(from, ((pos.y - list_top) / ROW_HEIGHT).round().clamp(0.0, rows.len() as f32) as usize);
                        }
                        self.mic_dragging = None;
                    }
                }
                ui.horizontal(|ui| {
                    if let Some(name) = self.active_mic.as_deref() {
                        ui.label(RichText::new(tf("mic.active", &[("name", name)])).small());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(t("mic.refresh")).clicked() {
                            self.refresh_devices_now();
                        }
                        if ui.button(t("mic.down")).clicked() {
                            self.move_mic_selected(1);
                        }
                        if ui.button(t("mic.up")).clicked() {
                            self.move_mic_selected(-1);
                        }
                    });
                });
                ui.add_space(8.0);

                ui.heading(t("section.dictionary"));
                ui.label(RichText::new(t("dict.hint")).small().color(Color32::from_gray(150)));
                ui.add(
                    egui::TextEdit::multiline(&mut self.dict_draft)
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(6)
                        .desired_width(f32::INFINITY)
                        .hint_text(t("dict.placeholder")),
                );
                ui.horizontal(|ui| {
                    if ui.button(t("dict.save")).clicked() {
                        match parse_dictionary_text(&self.dict_draft) {
                            Ok(entries) => {
                                self.settings.replacements = entries;
                                match self.settings.save() {
                                    Ok(()) => {
                                        self.dict_status = t("dict.saved");
                                        self.dict_error = false;
                                    }
                                    Err(err) => {
                                        self.dict_status = err.to_string();
                                        self.dict_error = true;
                                    }
                                }
                            }
                            Err(error) => {
                                self.dict_status = linux_dict_error(&error);
                                self.dict_error = true;
                            }
                        }
                    }
                    if !self.dict_status.is_empty() {
                        let color = if self.dict_error {
                            Color32::from_rgb(255, 120, 120)
                        } else {
                            Color32::from_gray(170)
                        };
                        ui.colored_label(color, &self.dict_status);
                    }
                });
                ui.add_space(8.0);

                ui.heading(t("section.language"));
                ui.horizontal(|ui| {
                    ui.label(t("language.label"));
                    let old_lang = self.settings.language.clone();
                    let selected_text = if self.settings.language == "auto" {
                        t("language.auto")
                    } else {
                        i18n::language_name(&self.settings.language)
                    };
                    egui::ComboBox::from_id_salt("language")
                        .selected_text(selected_text)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.settings.language, "auto".into(), t("language.auto"));
                            for (code, name) in i18n::available_languages() {
                                ui.selectable_value(&mut self.settings.language, code, name);
                            }
                        });
                    if old_lang != self.settings.language {
                        i18n::set_current(&i18n::resolve_language(&self.settings.language));
                        let _ = self.settings.save();
                    }
                });
                ui.label(RichText::new(t("language.note")).small().color(Color32::from_gray(150)));
                let autostart_changed = ui
                    .checkbox(&mut self.settings.autostart, t("settings.autostart"))
                    .changed();
                if autostart_changed {
                    match autostart::apply(self.settings.autostart) {
                        Ok(()) => {
                            let _ = self.settings.save();
                            self.set_status(&t("status.settings_saved"), false);
                        }
                        Err(error) => {
                            self.settings.autostart = !self.settings.autostart;
                            self.set_status(
                                &tf("status.autostart_failed", &[("detail", &error)]),
                                true,
                            );
                        }
                    }
                }
                ui.add_space(12.0);
                ui.label(RichText::new(tf("footer.local", &[("version", env!("CARGO_PKG_VERSION"))])).small().color(Color32::from_gray(130)));
            });
    }

    fn style_title(&self, id: &str) -> String {
        let key = format!("style.{id}.name");
        let translated = t(&key);
        if translated != key {
            translated
        } else {
            self.styles.get(id).map(|style| style.name.clone()).unwrap_or_default()
        }
    }

    fn style_summary(&self, id: &str) -> String {
        let key = format!("style.{id}.summary");
        let translated = t(&key);
        if translated != key {
            translated
        } else {
            self.styles.get(id).map(|style| style.summary.clone()).unwrap_or_default()
        }
    }
}

impl Drop for LinuxApp {
    fn drop(&mut self) {
        if let Some(mut capture) = self.capture.take() {
            capture.stop();
        }
        if let Some(mut listener) = self.hotkey_listener.take() {
            listener.stop();
        }
        self.worker.send(WorkerMsg::Shutdown);
    }
}

fn draw_hud(ctx: &egui::Context, state: &Arc<Mutex<HudState>>) {
    let hud = state.lock().map(|state| state.clone()).unwrap_or_default();
    let frame = egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(14, 16, 22, 244))
        .corner_radius(25.0)
        .stroke(egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 30)))
        .inner_margin(egui::Margin::symmetric(30, 20));
    egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
        ui.set_min_size(egui::vec2(HUD_W - 60.0, HUD_H - 40.0));
        let text = if hud.text.trim().is_empty() { t("hud.listening") } else { hud.text.clone() };
        if hud.loading {
            ui.horizontal(|ui| {
                ui.add_space(205.0);
                ui.spinner();
                ui.add_space(10.0);
                ui.label(RichText::new(t("hud.loading")).size(22.0).color(Color32::from_gray(240)));
            });
            return;
        }
        let color = if hud.text.trim().is_empty() {
            Color32::from_gray(130)
        } else {
            Color32::from_gray(242)
        };
        let rect = ui.available_rect_before_wrap();
        let job = egui::text::LayoutJob::simple(
            text,
            egui::FontId::proportional(22.0),
            color,
            rect.width(),
        );
        let galley = ui.fonts(|fonts| fonts.layout_job(job));
        let row_count = galley.rows.len();
        let start = row_count.saturating_sub(3);
        let last_height: f32 = galley.rows[start..].iter().map(|row| row.rect.height()).sum();
        let clip = egui::Rect::from_min_size(
            egui::pos2(rect.left(), rect.bottom() - last_height),
            egui::vec2(rect.width(), last_height),
        );
        let top = rect.bottom() - galley.size().y;
        let painter = ui.painter().with_clip_rect(clip);
        painter.galley(egui::pos2(rect.left(), top), galley, color);
        let bar = egui::Rect::from_min_size(
            egui::pos2(ui.min_rect().left() - 16.0, ui.min_rect().top() + 8.0),
            egui::vec2(4.0, (HUD_H - 64.0).max(20.0)),
        );
        ui.painter().rect_filled(bar, 2.0, Color32::from_rgb(90, 155, 255));
    });
}

fn install_cyrillic_font(ctx: &egui::Context) {
    let paths = [
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/opentype/noto/NotoSans-Regular.ttf",
    ];
    for path in paths {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "deepvoice-fallback".into(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .push("deepvoice-fallback".into());
            }
            ctx.set_fonts(fonts);
            break;
        }
    }
}

fn merge_devices(settings: &mut AppSettings, devices: &[InputDeviceInfo]) -> bool {
    let mut changed = false;
    for device in devices {
        let present = settings.mic_priority.iter().any(|pref| match pref {
            MicPreference::SystemDefault => false,
            MicPreference::Device { id, .. } => id == &device.id,
        });
        if !present {
            settings.mic_priority.push(MicPreference::Device {
                id: device.id.clone(),
                name: device.name.clone(),
            });
            changed = true;
        }
    }
    for pref in settings.mic_priority.iter_mut() {
        if let MicPreference::Device { id, name } = pref {
            if let Some(device) = devices.iter().find(|device| &device.id == id) {
                if &device.name != name {
                    *name = device.name.clone();
                    changed = true;
                }
            }
        }
    }
    changed
}

fn refresh_devices(settings: &mut AppSettings, devices: &mut Vec<InputDeviceInfo>) {
    *devices = audio::input_devices();
    if merge_devices(settings, devices) {
        let _ = settings.save();
    }
}

fn linux_idle_secs(minutes: u64) -> u64 {
    if let Ok(value) = std::env::var("DEEPVOICE_IDLE_TEST_SECS") {
        if let Ok(seconds) = value.parse::<u64>() {
            return seconds;
        }
    }
    minutes.saturating_mul(60)
}

fn idle_title(minutes: u64) -> String {
    match minutes {
        15 => t("model.idle.15"),
        30 => t("model.idle.30"),
        60 => t("model.idle.60"),
        UNLOAD_AFTER_EACH => t("model.idle.after_each"),
        _ => t("model.idle.never"),
    }
}

fn mode_title(mode: InputMode) -> String {
    match mode {
        InputMode::Hold => t("mode.hold"),
        InputMode::DoubleTap => t("mode.double"),
    }
}

fn mode_hint(mode: InputMode) -> String {
    match mode {
        InputMode::Hold => t("mode.hold.hint"),
        InputMode::DoubleTap => t("mode.double.hint"),
    }
}

fn linux_dict_error(error: &DictionaryError) -> String {
    match error {
        DictionaryError::MissingEquals(line) => tf("dict.error.missing_equals", &[("line", &line.to_string())]),
        DictionaryError::EmptyFrom(line) => tf("dict.error.empty_from", &[("line", &line.to_string())]),
        DictionaryError::EmptyTo(line) => tf("dict.error.empty_to", &[("line", &line.to_string())]),
    }
}

/// X11 text insertion via xdotool. We copy the active window id before the
/// HUD appears and reactivate it after hiding so the found text lands in the
/// app the user was actually typing in.
mod linux_insert {
    use std::process::Command;
    use std::thread;
    use std::time::Duration;

    pub fn active_window() -> Option<String> {
        let output = Command::new("xdotool").arg("getactivewindow").output().ok()?;
        if !output.status.success() {
            return None;
        }
        let id = String::from_utf8_lossy(&output.stdout).trim().to_string();
        (!id.is_empty()).then_some(id)
    }

    pub fn type_text(text: &str, target_window: Option<String>) {
        if let Some(window) = target_window {
            let _ = Command::new("xdotool")
                .args(["windowactivate", "--sync", &window])
                .status();
            thread::sleep(Duration::from_millis(70));
        }
        let status = Command::new("xdotool")
            .args(["type", "--clearmodifiers", "--delay", "2", "--", text])
            .status();
        if let Ok(status) = status {
            if !status.success() {
                eprintln!("DeepVoice: xdotool type failed with {status}");
            }
        } else {
            eprintln!("DeepVoice: xdotool is not installed; install xdotool to insert text");
        }
    }
}
