//! Application controller: global hotkey state machine, lazy model lifecycle,
//! microphone priority, settings actions, and paste delivery.

use crate::audio::{self, CaptureFailure, CaptureHandle, InputDeviceInfo};
use crate::autostart;
use crate::hotkey::{self, HotkeySignal};
use crate::i18n::{self, t, tf};
use crate::insert;
use crate::model_download::{self, DownloadEvent};
use crate::overlay::Overlay;
use crate::perm::{self, MicrophonePermission};
use crate::settings::{
    AppSettings, DictionaryError, HotkeyId, InputMode, MicPreference, ModelCatalog, StyleCatalog,
    UNLOAD_AFTER_EACH, apply_dictionary, parse_dictionary_text, settings_path,
};
use crate::settings_ui::{self, SettingsWindow};
use crate::smart::SmartEngine;
use crate::worker::{WorkerEvent, WorkerHandle, WorkerMsg};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSImage, NSMenu, NSWorkspace,
    NSMenuItem, NSStatusBar, NSStatusBarButton, NSStatusItem, NSVariableStatusItemLength,
    NSEventMask, NSEventType,
};
use objc2_foundation::{NSData, NSObject, NSObjectProtocol, NSSize, NSTimer, NSString, NSURL};
use std::cell::RefCell;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

const TAP_MAX: Duration = Duration::from_millis(350);
const DOUBLE_TAP_WINDOW: Duration = Duration::from_millis(360);
const ERROR_BANNER_SECONDS: u64 = 6;

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

#[derive(Debug)]
pub struct ControllerIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DeepVoiceController"]
    #[ivars = ControllerIvars]
    pub struct Controller;

    unsafe impl NSObjectProtocol for Controller {}
    unsafe impl NSApplicationDelegate for Controller {}

    impl Controller {
        #[unsafe(method(tick:))]
        fn tick_selector(&self, _timer: &NSTimer) {
            tick();
        }
        #[unsafe(method(openSettings:))]
        fn open_settings_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.show_settings(true));
        }
        #[unsafe(method(statusItemClicked:))]
        fn status_item_clicked_selector(&self, _sender: &AnyObject) {
            status_item_click();
        }
        #[unsafe(method(grantMicrophone:))]
        fn grant_microphone_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.grant_microphone());
        }
        #[unsafe(method(grantAccessibility:))]
        fn grant_accessibility_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.open_accessibility_settings());
        }
        #[unsafe(method(modelChanged:))]
        fn model_changed_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.model_changed());
        }
        #[unsafe(method(styleChanged:))]
        fn style_changed_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.style_changed());
        }
        #[unsafe(method(hotkeyChanged:))]
        fn hotkey_changed_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.hotkey_changed());
        }
        #[unsafe(method(modeChanged:))]
        fn mode_changed_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.mode_changed());
        }
        #[unsafe(method(idleChanged:))]
        fn idle_changed_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.idle_changed());
        }
        #[unsafe(method(languageChanged:))]
        fn language_changed_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.language_changed());
        }
        #[unsafe(method(saveDictionary:))]
        fn save_dictionary_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.save_dictionary());
        }
        #[unsafe(method(unloadModel:))]
        fn unload_model_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.unload_model());
        }
        #[unsafe(method(downloadModel:))]
        fn download_model_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.download_selected_model());
        }
        #[unsafe(method(deleteModel:))]
        fn delete_model_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.delete_selected_model());
        }
        #[unsafe(method(openModelSearch:))]
        fn open_model_search_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.open_model_search());
        }
        #[unsafe(method(smartEnabledChanged:))]
        fn smart_enabled_changed_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.smart_enabled_changed());
        }
        #[unsafe(method(smartModelChanged:))]
        fn smart_model_changed_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.smart_model_changed());
        }
        #[unsafe(method(downloadSmartModel:))]
        fn download_smart_model_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.download_smart_model());
        }
        #[unsafe(method(deleteSmartModel:))]
        fn delete_smart_model_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.delete_smart_model());
        }
        #[unsafe(method(openSmartSearch:))]
        fn open_smart_search_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.open_smart_search());
        }
        #[unsafe(method(tabGeneral:))]
        fn tab_general_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.settings_show_tab(0));
        }
        #[unsafe(method(tabVoice:))]
        fn tab_voice_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.settings_show_tab(1));
        }
        #[unsafe(method(tabInterface:))]
        fn tab_interface_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.settings_show_tab(2));
        }
        #[unsafe(method(navSettings:))]
        fn nav_settings_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.settings_show_nav(0));
        }
        #[unsafe(method(navMicrophone:))]
        fn nav_microphone_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.settings_show_nav(1));
        }
        #[unsafe(method(navKeyboard:))]
        fn nav_keyboard_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.settings_show_nav(2));
        }
        #[unsafe(method(navAbout:))]
        fn nav_about_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.settings_show_nav(3));
        }
        #[unsafe(method(applySettings:))]
        fn apply_settings_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.apply_settings());
        }
        #[unsafe(method(menuBarVisibilityChanged:))]
        fn menu_bar_visibility_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.icon_visibility_changed());
        }
        #[unsafe(method(dockVisibilityChanged:))]
        fn dock_visibility_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.icon_visibility_changed());
        }
        #[unsafe(method(autostartChanged:))]
        fn autostart_changed_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.autostart_changed());
        }
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen_selector(
            &self,
            _sender: &NSApplication,
            _has_visible_windows: bool,
        ) -> bool {
            with_state(|state| state.show_settings(true));
            true
        }
        #[unsafe(method(micMoveUp:))]
        fn mic_move_up_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.move_mic(-1));
        }
        #[unsafe(method(micMoveDown:))]
        fn mic_move_down_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.move_mic(1));
        }
        #[unsafe(method(refreshMicrophones:))]
        fn refresh_microphones_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.refresh_microphones(true));
        }
        #[unsafe(method(quitApplication:))]
        fn quit_application_selector(&self, _sender: &AnyObject) {
            with_state(|state| state.shutdown_for_quit());
            if let Some(mtm) = objc2::MainThreadMarker::new() {
                NSApplication::sharedApplication(mtm).terminate(None);
            }
        }
    }
);

impl Controller {
    pub fn new(mtm: objc2::MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ControllerIvars);
        unsafe { msg_send![super(this), init] }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Holding,
    ListeningToggle,
    WaitingSecond,
    Finishing,
}

#[derive(Clone, Debug)]
struct DownloadProgress {
    model_id: String,
    file: String,
    done: u64,
    total: u64,
}

pub struct AppState {
    mtm: objc2::MainThreadMarker,
    controller: Retained<Controller>,
    settings: AppSettings,
    models: ModelCatalog,
    post_models: ModelCatalog,
    styles: StyleCatalog,
    devices: Vec<InputDeviceInfo>,
    settings_window: Option<SettingsWindow>,
    status_item: Option<Retained<NSStatusItem>>,
    status_menu: Option<Retained<NSMenu>>,
    worker: WorkerHandle,
    smart_engine: SmartEngine,
    overlay: Overlay,
    hotkey_tx: Sender<HotkeySignal>,
    hotkey_rx: Receiver<HotkeySignal>,
    hotkey_keycode: Arc<AtomicU16>,
    main_timer: Option<Retained<NSTimer>>,
    mic_permission_tx: Sender<bool>,
    mic_permission_rx: Receiver<bool>,
    download_tx: Sender<DownloadEvent>,
    download_rx: Receiver<DownloadEvent>,
    download: Option<DownloadProgress>,
    mic_prompt_in_flight: bool,
    ax_prompted: bool,
    tap_installed: bool,
    phase: Phase,
    active_token: u64,
    session_model_id: Option<String>,
    capture: Option<CaptureHandle>,
    capture_error: Option<CaptureFailure>,
    first_press_at: Option<Instant>,
    double_deadline: Option<Instant>,
    model_loaded: bool,
    model_loading: bool,
    loaded_model_id: Option<String>,
    active_mic: Option<String>,
    error_banner_until: Option<Instant>,
    selftest_mode: bool,
    paste_test_at: Option<Instant>,
    tick_count: u64,
    quitting: bool,
}

/// Runs the GUI. Called from `main` after NSApplication has been created.
pub fn run() -> anyhow::Result<()> {
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        anyhow::bail!("DeepVoice must start on the main thread");
    };
    let first_run = !settings_path().exists();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();
    let controller = Controller::new(mtm);

    let mut state = AppState::new(mtm, controller.clone());
    let has_no_icons = !state.settings.show_in_menu_bar && !state.settings.show_in_dock;
    install_menu_bar(mtm, &controller, &mut state);
    unsafe { app.setDelegate(Some(ProtocolObject::from_ref(&*controller))) };
    APP.with(|cell| *cell.borrow_mut() = Some(state));
    with_state(|state| state.apply_icon_visibility());

    if first_run
        || has_no_icons
        || std::env::var("DEEPVOICE_SHOW_SETTINGS").ok().as_deref() == Some("1")
    {
        with_state(|state| state.show_settings(true));
    }
    if std::env::var("DEEPVOICE_PRELOAD").ok().as_deref() == Some("1") {
        with_state(|state| state.preload_model());
    }
    if let Ok(path) = std::env::var("DEEPVOICE_TEST_WAV") {
        with_state(|state| state.start_selftest(std::path::Path::new(&path)));
    }
    if std::env::var("DEEPVOICE_PASTE_TEST").is_ok() {
        let delay_ms = std::env::var("DEEPVOICE_PASTE_TEST_DELAY_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(1500);
        with_state(|state| {
            state.paste_test_at = Some(Instant::now() + Duration::from_millis(delay_ms))
        });
    }

    // Preview hooks used by the README/visual verification. They never affect
    // normal operation and do not require Accessibility or microphone access.
    if let Ok(text) = std::env::var("DEEPVOICE_PREVIEW_TEXT") {
        with_state(|state| state.overlay.show_message(&text));
    } else if std::env::var("DEEPVOICE_PREVIEW_LOADING").ok().as_deref() == Some("1") {
        with_state(|state| state.overlay.show(true));
    }

    let timer = unsafe {
        NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
            0.03,
            &*controller,
            sel!(tick:),
            None,
            true,
        )
    };
    with_state(|state| state.main_timer = Some(timer));
    app.run();
    Ok(())
}

fn with_state<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    APP.with(|cell| cell.borrow_mut().as_mut().map(f))
}

fn any<T>(object: &T) -> &AnyObject {
    unsafe { &*(object as *const T as *const AnyObject) }
}

fn tick() {
    with_state(|state| state.tick());
}

pub fn on_mic_list_reordered(preferences: Vec<MicPreference>) {
    with_state(|state| {
        state.settings.mic_priority = preferences;
        let _ = state.settings.save();
        state.set_status(&t("status.mic_reordered"), false);
    });
}

impl AppState {
    fn new(mtm: objc2::MainThreadMarker, controller: Retained<Controller>) -> Self {
        i18n::set_current(&i18n::resolve_language("auto"));
        let (mut settings, startup_warning) = AppSettings::load();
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
        if !settings.hotkey.supported_on_macos() {
            settings.hotkey = HotkeyId::RightOption;
        }
        let resolved_language = i18n::resolve_language(&settings.language);
        i18n::set_current(&resolved_language);
        let mut devices = audio::input_devices();
        if settings_ui::merge_input_devices(&mut settings, &devices) {
            let _ = settings.save();
        }
        let (hotkey_tx, hotkey_rx) = mpsc::channel();
        let hotkey_keycode = Arc::new(AtomicU16::new(settings.hotkey.keycode()));
        let (mic_permission_tx, mic_permission_rx) = mpsc::channel();
        let (download_tx, download_rx) = mpsc::channel();
        let idle_secs = if settings.unload_after_each {
            0
        } else {
            effective_idle_secs(settings.idle_minutes)
        };
        let worker = WorkerHandle::spawn(idle_secs);
        let smart_engine = SmartEngine::spawn();
        worker.send(WorkerMsg::SetUnloadAfterEach(settings.unload_after_each));
        let overlay = Overlay::new(mtm);
        let _ = &mut devices;
        let mut state = Self {
            mtm,
            controller,
            settings,
            models,
            post_models,
            styles,
            devices,
            settings_window: None,
            status_item: None,
            status_menu: None,
            worker,
            smart_engine,
            overlay,
            hotkey_tx,
            hotkey_rx,
            hotkey_keycode,
            main_timer: None,
            mic_permission_tx,
            mic_permission_rx,
            download_tx,
            download_rx,
            download: None,
            mic_prompt_in_flight: false,
            ax_prompted: false,
            tap_installed: false,
            phase: Phase::Idle,
            active_token: 0,
            session_model_id: None,
            capture: None,
            capture_error: None,
            first_press_at: None,
            double_deadline: None,
            model_loaded: false,
            model_loading: false,
            loaded_model_id: None,
            active_mic: None,
            error_banner_until: None,
            selftest_mode: false,
            paste_test_at: None,
            tick_count: 0,
            quitting: false,
        };
        if let Some(warning) = startup_warning {
            state.set_status(&warning, true);
        }
        state
    }

    fn ensure_settings_window(&mut self) {
        if self.settings_window.is_some() {
            return;
        }
        let window = SettingsWindow::new(
            self.mtm,
            &self.controller,
            &self.settings,
            &self.models,
            &self.post_models,
            &self.styles,
            self.model_loaded,
            self.model_loading,
            perm::microphone_permission(),
            perm::accessibility_trusted(),
            self.active_mic.as_deref(),
        );
        window.set_microphones(settings_ui::rows_for(&self.settings, &self.devices));
        window.set_download_ui(
            self.models
                .get(&self.settings.model_id)
                .is_some_and(|model| model.installed()),
            self.download.as_ref().map(|progress| (progress.done, progress.total)),
        );
        self.settings_window = Some(window);
    }

    pub fn show_settings(&mut self, activate: bool) {
        self.ensure_settings_window();
        if let Some(window) = self.settings_window.as_ref() {
            window.set_permissions(perm::microphone_permission(), perm::accessibility_trusted());
            window.set_model_state(self.model_loaded, self.model_loading);
            window.set_active_mic(self.active_mic.as_deref());
            window.show(activate);
        }
        let prompts_suppressed = std::env::var("DEEPVOICE_NO_PERMISSION_PROMPTS").ok().as_deref() == Some("1");
        if !prompts_suppressed && !self.ax_prompted && !perm::accessibility_trusted() {
            self.ax_prompted = true;
            perm::prompt_accessibility();
        }
    }

    fn rebuild_settings_window(&mut self) {
        let frame = self
            .settings_window
            .as_ref()
            .map(|window| window.window.frame());
        let visible = self
            .settings_window
            .as_ref()
            .is_some_and(|window| window.window.isVisible());
        if let Some(old) = self.settings_window.take() {
            old.hide();
        }
        self.ensure_settings_window();
        if let (Some(window), Some(frame)) = (self.settings_window.as_ref(), frame) {
            window.window.setFrame_display(frame, true);
            if visible {
                window.show(true);
            }
        }
    }

    fn tick(&mut self) {
        if self.quitting {
            return;
        }
        insert::poll_restore();
        self.drain_worker();
        self.poll_smart();
        self.drain_downloads();
        self.drain_hotkeys();
        while let Ok(granted) = self.mic_permission_rx.try_recv() {
            self.mic_prompt_in_flight = false;
            self.set_status(
                &t(if granted {
                    "status.mic_permission_granted"
                } else {
                    "status.mic_permission_denied"
                }),
                !granted,
            );
        }

        let now = Instant::now();
        if let Some(at) = self.paste_test_at {
            if now >= at {
                self.paste_test_at = None;
                let text = std::env::var("DEEPVOICE_PASTE_TEST").unwrap_or_default();
                eprintln!("DeepVoice PASTE_TEST start chars={}", text.chars().count());
                insert::paste_text(&text);
                eprintln!("DeepVoice PASTE_TEST done");
            }
        }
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
                self.overlay.hide();
                self.error_banner_until = None;
            }
        }

        self.tick_count = self.tick_count.wrapping_add(1);
        if self.tick_count % 20 == 1 {
            self.ensure_event_tap();
            let mic = perm::microphone_permission();
            let ax = perm::accessibility_trusted();
            if self.tap_installed || !ax {
                // nothing else
            }
            if let Some(window) = self.settings_window.as_ref() {
                window.set_permissions(mic, ax);
                window.set_download_ui(
                    self.models
                        .get(&self.settings.model_id)
                        .is_some_and(|model| model.installed()),
                    self.download
                        .as_ref()
                        .map(|progress| (progress.done, progress.total)),
                );
            }
        }
    }

    fn ensure_event_tap(&mut self) {
        if self.tap_installed {
            return;
        }
        if std::env::var("DEEPVOICE_DISABLE_HOTKEY").ok().as_deref() == Some("1") {
            return;
        }
        if perm::accessibility_trusted()
            && hotkey::try_install(Arc::clone(&self.hotkey_keycode), self.hotkey_tx.clone())
        {
            self.tap_installed = true;
        }
    }

    fn drain_hotkeys(&mut self) {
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
        if !perm::accessibility_trusted() {
            self.present_error(&t("error.accessibility_permission"));
            return;
        }
        if perm::microphone_permission() != MicrophonePermission::Authorized {
            if perm::microphone_permission() == MicrophonePermission::NotDetermined {
                self.grant_microphone();
            } else {
                self.present_error(&t("error.microphone_permission"));
            }
            return;
        }
        let Some(model) = self.models.get(&self.settings.model_id).cloned() else {
            self.present_error(&t("error.no_model"));
            return;
        };
        if !model.installed() {
            self.present_error(&tf("error.model_missing", &[("name", &model.name)]));
            return;
        }

        // Auto-detection happens per dictation: newly connected microphones
        // are appended to the saved priority and the first available wins.
        self.refresh_microphones(false);
        self.active_token = self.active_token.wrapping_add(1);
        let token = self.active_token;
        self.session_model_id = Some(model.id.clone());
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
        // If the worker already says a different model is loaded, the load
        // event will arrive again. Otherwise clear loading state on model load.
        self.overlay.show(needs_load);
        self.worker.send(WorkerMsg::Start {
            token,
            model_dir: model.dir(),
        });
        self.capture = Some(audio::start(
            self.worker.tx.clone(),
            self.settings.mic_priority.clone(),
        ));
        if let Some(window) = self.settings_window.as_ref() {
            window.set_model_state(self.model_loaded, self.model_loading);
        }
    }

    fn stop_recording(&mut self) {
        if !matches!(self.phase, Phase::Holding | Phase::ListeningToggle) {
            return;
        }
        self.phase = Phase::Finishing;
        self.overlay.hide();
        if let Some(mut capture) = self.capture.take() {
            capture.stop();
        }
        self.worker.send(WorkerMsg::Stop {
            token: self.active_token,
        });
    }

    fn drain_worker(&mut self) {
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

    fn drain_downloads(&mut self) {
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
                    let matches = self
                        .download
                        .as_ref()
                        .is_some_and(|progress| progress.model_id == model_id);
                    if matches {
                        self.download = Some(DownloadProgress {
                            model_id,
                            file: file.clone(),
                            done,
                            total,
                        });
                        let percent = if total == 0 { 0 } else { (done.min(total) * 100 / total) };
                        let text = tf(
                            if is_smart {
                                "smart.downloading_status"
                            } else {
                                "model.downloading_status"
                            },
                            &[("file", &file), ("percent", &percent.to_string())],
                        );
                        if let Some(window) = self.settings_window.as_ref() {
                            if is_smart {
                                window.set_smart_ui(false, Some((done, total)));
                            } else {
                                window.set_download_ui(false, Some((done, total)));
                            }
                            window.set_status(&text, false);
                        }
                    }
                }
                DownloadEvent::Finished { model_id, result } => {
                    let is_smart = self.post_models.get(&model_id).is_some();
                    if self
                        .download
                        .as_ref()
                        .is_some_and(|progress| progress.model_id == model_id)
                    {
                        self.download = None;
                    }
                    if let Some(window) = self.settings_window.as_ref() {
                        if is_smart {
                            let installed = self
                                .post_models
                                .get(&self.settings.smart_model_id)
                                .is_some_and(|model| model.installed());
                            window.set_smart_ui(installed, None);
                        } else {
                            let installed = self
                                .models
                                .get(&self.settings.model_id)
                                .is_some_and(|model| model.installed());
                            window.set_download_ui(installed, None);
                        }
                        match result {
                            Ok(()) => window.set_status(&t("model.downloaded"), false),
                            Err(detail) => window.set_status(
                                &tf("model.download_error", &[("detail", &detail)]),
                                true,
                            ),
                        }
                    }
                }
            }
        }
    }

    fn handle_worker_event(&mut self, event: WorkerEvent) {
        match event {
            WorkerEvent::LoadStarted { token, .. } => {
                if token == 0 || (token == self.active_token && self.phase != Phase::Idle) {
                    self.model_loading = true;
                    if token == 0 {
                        self.loaded_model_id = None;
                    }
                    if let Some(window) = self.settings_window.as_ref() {
                        window.set_model_state(self.model_loaded, true);
                    }
                }
            }
            WorkerEvent::ModelLoaded { token, .. } => {
                if token == 0 {
                    self.model_loaded = true;
                    self.model_loading = false;
                    self.loaded_model_id = Some(self.settings.model_id.clone());
                    if let Some(window) = self.settings_window.as_ref() {
                        window.set_model_state(true, false);
                    }
                    return;
                }
                if token != self.active_token {
                    return;
                }
                self.model_loaded = true;
                self.model_loading = false;
                self.loaded_model_id = self.session_model_id.clone();
                if matches!(self.phase, Phase::Holding | Phase::ListeningToggle) {
                    self.overlay.set_text("");
                }
                if let Some(window) = self.settings_window.as_ref() {
                    window.set_model_state(true, false);
                }
            }
            WorkerEvent::Partial { token, text } => {
                if token == self.active_token && self.overlay_visible_for_token(token) {
                    let filtered = apply_dictionary(&text, &self.settings.effective_replacements(&self.styles));
                    self.overlay.set_text(&filtered);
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
                self.overlay.hide();
                let filtered = apply_dictionary(
                    &text,
                    &self.settings.effective_replacements(&self.styles),
                )
                .trim()
                .to_string();
                let mut messages = Vec::new();
                if let Some(detail) = error {
                    messages.push(tf("error.recognition", &[("detail", &detail)]));
                }
                if let Some(capture_error) = self.capture_error.take() {
                    messages.push(self.describe_capture_failure(&capture_error));
                }
                if !self.selftest_mode
                    && !filtered.is_empty()
                    && messages.is_empty()
                    && self.settings.smart_enabled
                {
                    let model = self
                        .post_models
                        .get(&self.settings.smart_model_id)
                        .filter(|model| model.installed())
                        .cloned();
                    if let Some(model) = model {
                        self.phase = Phase::Finishing;
                        if let Some(window) = self.settings_window.as_ref() {
                            window.set_status(&t("smart.processing"), false);
                        }
                        let path = model.dir().join(&model.files[0].name);
                        self.smart_engine
                            .postprocess(token, path, filtered, elapsed_ms);
                        return;
                    }
                    messages.push(t("smart.model_missing"));
                }
                self.deliver_dictation_text(&filtered, elapsed_ms, messages);
            }
            WorkerEvent::LoadError { token, message } => {
                if token != self.active_token && token != 0 {
                    return;
                }
                self.phase = Phase::Idle;
                self.model_loading = false;
                self.model_loaded = false;
                self.loaded_model_id = None;
                if let Some(mut capture) = self.capture.take() {
                    capture.stop();
                }
                if let Some(window) = self.settings_window.as_ref() {
                    window.set_model_state(false, false);
                }
                self.present_error(&tf("error.load_model", &[("detail", &message)]));
            }
            WorkerEvent::Unloaded { idle } => {
                self.model_loaded = false;
                self.model_loading = false;
                self.loaded_model_id = None;
                if let Some(window) = self.settings_window.as_ref() {
                    window.set_model_state(false, false);
                }
                if idle {
                    self.set_status(&t("status.model_unloaded"), false);
                }
            }
            WorkerEvent::CaptureStarted { name } => {
                self.active_mic = Some(name);
                if let Some(window) = self.settings_window.as_ref() {
                    window.set_active_mic(self.active_mic.as_deref());
                }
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

    fn deliver_dictation_text(&mut self, text: &str, elapsed_ms: u128, mut messages: Vec<String>) {
        if self.selftest_mode {
            eprintln!("SELFTEST_FINAL: {text}");
            self.selftest_mode = false;
        } else if !text.is_empty() {
            if perm::accessibility_trusted() {
                insert::paste_text(text);
            } else {
                messages.push(t("error.accessibility_permission"));
            }
        }
        if let Some(window) = self.settings_window.as_ref() {
            window.set_model_state(self.model_loaded, false);
        }
        if !messages.is_empty() {
            self.present_error(&messages.join("\n"));
        } else if text.is_empty() {
            self.set_status(&t("status.no_speech"), false);
        }
        if !self.quitting {
            eprintln!(
                "DeepVoice: dictation finished in {elapsed_ms} ms ({} chars)",
                text.chars().count()
            );
        }
    }

    fn poll_smart(&mut self) {
        while let Ok(event) = self.smart_engine.rx.try_recv() {
            if event.token != self.active_token {
                continue;
            }
            self.phase = Phase::Idle;
            match event.result {
                Ok(text) if !text.trim().is_empty() => {
                    if let Some(window) = self.settings_window.as_ref() {
                        window.set_status("", false);
                    }
                    self.deliver_dictation_text(text.trim(), event.elapsed_ms, Vec::new());
                }
                Ok(_) => {
                    self.deliver_dictation_text(
                        &event.original,
                        event.elapsed_ms,
                        vec![t("smart.empty_output")],
                    );
                }
                Err(detail) => {
                    self.deliver_dictation_text(
                        &event.original,
                        event.elapsed_ms,
                        vec![tf("smart.error", &[("detail", &detail)])],
                    );
                }
            }
        }
    }

    fn overlay_visible_for_token(&self, _token: u64) -> bool {
        matches!(self.phase, Phase::Holding | Phase::ListeningToggle)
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

    fn present_error(&mut self, message: &str) {
        self.error_banner_until = Some(Instant::now() + Duration::from_secs(ERROR_BANNER_SECONDS));
        self.overlay.show_message(message);
        self.set_status(message, true);
    }

    fn set_status(&self, message: &str, error: bool) {
        if let Some(window) = self.settings_window.as_ref() {
            window.set_status(message, error);
        }
        if error {
            eprintln!("DeepVoice: {message}");
        }
    }

    fn grant_microphone(&mut self) {
        match perm::microphone_permission() {
            MicrophonePermission::NotDetermined => {
                if self.mic_prompt_in_flight {
                    return;
                }
                self.mic_prompt_in_flight = true;
                perm::request_microphone(self.mic_permission_tx.clone());
            }
            MicrophonePermission::Denied => perm::open_microphone_settings(),
            MicrophonePermission::Authorized => {}
        }
    }

    fn open_accessibility_settings(&mut self) {
        if perm::accessibility_trusted() {
            self.ensure_event_tap();
        } else {
            self.ax_prompted = true;
            perm::prompt_accessibility();
            perm::open_accessibility_settings();
        }
    }

    fn refresh_microphones_after_settings_change(&mut self) {
        if let Some(window) = self.settings_window.as_ref() {
            window.set_microphones(settings_ui::rows_for(&self.settings, &self.devices));
        }
    }

    fn refresh_microphones(&mut self, announce: bool) {
        self.devices = audio::input_devices();
        if settings_ui::merge_input_devices(&mut self.settings, &self.devices) {
            let _ = self.settings.save();
        }
        self.refresh_microphones_after_settings_change();
        if announce {
            self.set_status(&t("status.mic_refreshed"), false);
        }
    }

    fn move_mic(&mut self, delta: isize) {
        let Some(window) = self.settings_window.as_ref() else {
            return;
        };
        let Some(preferences) = window.mic_list.move_selected(delta) else {
            return;
        };
        self.settings.mic_priority = preferences;
        let _ = self.settings.save();
        self.set_status(&t("status.mic_reordered"), false);
    }

    fn model_changed(&mut self) {
        let Some(window) = self.settings_window.as_ref() else {
            return;
        };
        let Some(model_id) = window.selected_model().cloned() else {
            return;
        };
        if model_id == self.settings.model_id {
            return;
        }
        self.settings.model_id = model_id;
        let _ = self.settings.save();
        self.worker.send(WorkerMsg::UnloadNow);
        self.model_loaded = false;
        self.model_loading = false;
        self.loaded_model_id = None;
        window.set_model_state(false, false);
        let installed = self
            .models
            .get(&self.settings.model_id)
            .is_some_and(|model| model.installed());
        window.set_download_ui(installed, None);
        self.set_status(&t("status.settings_saved"), false);
    }

    fn style_changed(&mut self) {
        let Some(window) = self.settings_window.as_ref() else {
            return;
        };
        let Some(style_id) = window.selected_style().cloned() else {
            return;
        };
        if style_id == self.settings.style_id {
            return;
        }
        self.settings.style_id = style_id.clone();
        let _ = self.settings.save();
        window.set_style_hint(&style_id, &self.styles);
        self.set_status(&t("status.settings_saved"), false);
    }

    fn hotkey_changed(&mut self) {
        let Some(window) = self.settings_window.as_ref() else {
            return;
        };
        let Some(hotkey) = window.selected_hotkey() else {
            return;
        };
        self.settings.hotkey = hotkey;
        self.hotkey_keycode.store(hotkey.keycode(), Ordering::Release);
        self.first_press_at = None;
        self.double_deadline = None;
        if self.phase == Phase::WaitingSecond {
            self.phase = Phase::Idle;
        }
        let _ = self.settings.save();
        window.set_current_hotkey(&hotkey.localized_title(), self.settings.input_mode);
        self.set_status(&t("status.settings_saved"), false);
    }

    fn mode_changed(&mut self) {
        let Some(window) = self.settings_window.as_ref() else {
            return;
        };
        let Some(mode) = window.selected_mode() else {
            return;
        };
        self.settings.input_mode = mode;
        self.first_press_at = None;
        self.double_deadline = None;
        if self.phase == Phase::WaitingSecond {
            self.phase = Phase::Idle;
        }
        let _ = self.settings.save();
        window.set_mode_hint(mode);
        window.set_current_hotkey(&self.settings.hotkey.localized_title(), mode);
        self.set_status(&t("status.settings_saved"), false);
    }

    fn idle_changed(&mut self) {
        let Some(window) = self.settings_window.as_ref() else {
            return;
        };
        let Some(value) = window.selected_idle() else {
            return;
        };
        let unload_after_each = value == UNLOAD_AFTER_EACH;
        self.settings.unload_after_each = unload_after_each;
        self.settings.idle_minutes = if unload_after_each { 0 } else { value };
        let _ = self.settings.save();
        self.worker.send(WorkerMsg::SetIdleSecs(if unload_after_each {
            0
        } else {
            effective_idle_secs(value)
        }));
        self.worker.send(WorkerMsg::SetUnloadAfterEach(unload_after_each));
        self.set_status(&t("status.settings_saved"), false);
    }

    fn language_changed(&mut self) {
        let Some(window) = self.settings_window.as_ref() else {
            return;
        };
        let Some(code) = window.selected_language().cloned() else {
            return;
        };
        if code == self.settings.language {
            return;
        }
        // Do not throw away an in-progress dictionary edit when retranslating.
        let dict_text = window.dict_text_value();
        match parse_dictionary_text(&dict_text) {
            Ok(entries) => self.settings.replacements = entries,
            Err(error) => {
                window.set_dict_status(&dictionary_error_text(&error), true);
                if let Some(index) = window.language_codes.iter().position(|code| code == &self.settings.language) {
                    window.language_popup.selectItemAtIndex(index as isize);
                }
                return;
            }
        }
        self.settings.language = code.clone();
        let _ = self.settings.save();
        i18n::set_current(&i18n::resolve_language(&code));
        self.rebuild_settings_window();
    }

    fn save_dictionary(&mut self) {
        let Some(window) = self.settings_window.as_ref() else {
            return;
        };
        let text = window.dict_text_value();
        match parse_dictionary_text(&text) {
            Ok(entries) => {
                self.settings.replacements = entries;
                match self.settings.save() {
                    Ok(()) => window.set_dict_status(&t("dict.saved"), false),
                    Err(err) => window.set_dict_status(&err.to_string(), true),
                }
            }
            Err(error) => window.set_dict_status(&dictionary_error_text(&error), true),
        }
    }

    fn unload_model(&mut self) {
        if self.phase == Phase::Idle {
            self.worker.send(WorkerMsg::UnloadNow);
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
        let Some(selected_id) = self
            .settings_window
            .as_ref()
            .and_then(|window| window.selected_model().cloned())
        else {
            return;
        };
        let Some(model) = self.models.get(&selected_id).cloned() else {
            return;
        };
        if !model.installed() {
            return;
        }
        let was_loaded = self.loaded_model_id.as_deref() == Some(selected_id.as_str());
        if was_loaded {
            self.worker.send(WorkerMsg::UnloadNow);
            self.model_loaded = false;
            self.model_loading = false;
            self.loaded_model_id = None;
        }
        match fs::remove_dir_all(model.dir()) {
            Ok(()) => {
                self.rebuild_settings_window();
                self.set_status(&t("model.deleted"), false);
            }
            Err(error) => {
                self.set_status(&tf("model.delete_failed", &[("detail", &error.to_string())]), true);
            }
        }
    }

    fn open_model_search(&mut self) {
        const URL: &str = "https://huggingface.co/models?search=gigaam%20onnx&library=onnx";
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(URL)) {
            let _ = NSWorkspace::sharedWorkspace().openURL(&url);
        }
    }

    fn open_smart_search(&mut self) {
        const URL: &str = "https://huggingface.co/models?library=gguf&sort=trending&search=instruct";
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(URL)) {
            let _ = NSWorkspace::sharedWorkspace().openURL(&url);
        }
    }

    fn autostart_changed(&mut self) {
        let Some(window) = self.settings_window.as_ref() else {
            return;
        };
        let enabled = window.selected_autostart();
        match autostart::apply(enabled) {
            Ok(()) => {
                self.settings.autostart = enabled;
                let _ = self.settings.save();
                self.set_status(&t("status.settings_saved"), false);
            }
            Err(error) => {
                window.set_autostart(self.settings.autostart);
                self.set_status(
                    &tf("status.autostart_failed", &[("detail", &error)]),
                    true,
                );
            }
        }
    }

    fn settings_show_tab(&mut self, tab: usize) {
        if let Some(window) = self.settings_window.as_ref() {
            window.show_tab(tab);
        }
    }

    fn settings_show_nav(&mut self, item: usize) {
        if let Some(window) = self.settings_window.as_ref() {
            window.show_nav(item);
        }
    }

    fn apply_settings(&mut self) {
        let _ = self.settings.save();
        self.set_status(&t("status.settings_saved"), false);
    }

    fn smart_enabled_changed(&mut self) {
        let Some(window) = self.settings_window.as_ref() else {
            return;
        };
        let enabled = window.selected_smart_enabled();
        self.settings.smart_enabled = enabled;
        let _ = self.settings.save();
        if !enabled {
            self.smart_engine.unload();
        }
        let installed = self
            .post_models
            .get(&self.settings.smart_model_id)
            .is_some_and(|model| model.installed());
        window.set_smart_ui(installed, None);
        if enabled && !installed {
            self.set_status(&t("smart.model_missing"), false);
        } else {
            self.set_status(&t("status.settings_saved"), false);
        }
    }

    fn smart_model_changed(&mut self) {
        let Some(window) = self.settings_window.as_ref() else {
            return;
        };
        let Some(id) = window.selected_smart_model().cloned() else {
            return;
        };
        if id == self.settings.smart_model_id {
            return;
        }
        self.settings.smart_model_id = id;
        let _ = self.settings.save();
        self.smart_engine.unload();
        let installed = self
            .post_models
            .get(&self.settings.smart_model_id)
            .is_some_and(|model| model.installed());
        window.set_smart_ui(installed, None);
        self.set_status(&t("status.settings_saved"), false);
    }

    fn download_smart_model(&mut self) {
        if self.download.is_some() {
            return;
        }
        let Some(id) = self
            .settings_window
            .as_ref()
            .and_then(|window| window.selected_smart_model().cloned())
        else {
            return;
        };
        let Some(model) = self.post_models.get(&id).cloned() else {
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
        if let Some(window) = self.settings_window.as_ref() {
            window.set_smart_ui(false, Some((0, total)));
            window.set_status(&t("model.download_started"), false);
        }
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
        let Some(id) = self
            .settings_window
            .as_ref()
            .and_then(|window| window.selected_smart_model().cloned())
        else {
            return;
        };
        let Some(model) = self.post_models.get(&id).cloned() else {
            return;
        };
        if !model.installed() {
            return;
        }
        self.smart_engine.unload();
        match fs::remove_dir_all(model.dir()) {
            Ok(()) => {
                if let Some(window) = self.settings_window.as_ref() {
                    window.set_smart_ui(false, None);
                }
                self.set_status(&t("smart.deleted"), false);
            }
            Err(error) => {
                self.set_status(
                    &tf("smart.delete_failed", &[("detail", &error.to_string())]),
                    true,
                );
            }
        }
    }

    fn preload_model(&mut self) {
        let Some(model) = self.models.get(&self.settings.model_id).cloned() else {
            return;
        };
        if !model.installed() {
            return;
        }
        self.model_loading = true;
        if let Some(window) = self.settings_window.as_ref() {
            window.set_model_state(self.model_loaded, true);
        }
        self.worker.send(WorkerMsg::Preload {
            model_dir: model.dir(),
        });
    }

    fn start_selftest(&mut self, path: &std::path::Path) {
        let samples = match crate::worker::read_wav_samples(path) {
            Ok(samples) => samples,
            Err(error) => {
                eprintln!("SELFTEST_ERROR: {error}");
                return;
            }
        };
        let Some(model) = self.models.get(&self.settings.model_id).cloned() else {
            eprintln!("SELFTEST_ERROR: model missing");
            return;
        };
        if !model.installed() {
            eprintln!("SELFTEST_ERROR: model not installed");
            return;
        }
        self.active_token = self.active_token.wrapping_add(1);
        let token = self.active_token;
        self.selftest_mode = true;
        self.session_model_id = Some(model.id.clone());
        self.phase = Phase::ListeningToggle;
        self.model_loading = true;
        self.overlay.show(true);
        self.worker.send(WorkerMsg::Start {
            token,
            model_dir: model.dir(),
        });
        for chunk in samples.chunks(1600) {
            self.worker.send(WorkerMsg::Audio(chunk.to_vec()));
        }
        self.worker.send(WorkerMsg::Stop { token });
        eprintln!("SELFTEST_STARTED samples={}", samples.len());
    }

    fn icon_visibility_changed(&mut self) {
        let Some(window) = self.settings_window.as_ref() else {
            return;
        };
        let (menu_bar, dock) = window.selected_icon_visibility();
        self.settings.show_in_menu_bar = menu_bar;
        self.settings.show_in_dock = dock;
        let _ = self.settings.save();
        self.apply_icon_visibility();
        self.set_status(&t("status.settings_saved"), false);
    }

    fn apply_icon_visibility(&self) {
        if let Some(item) = self.status_item.as_ref() {
            item.setVisible(self.settings.show_in_menu_bar);
        }
        let policy = if self.settings.show_in_dock {
            NSApplicationActivationPolicy::Regular
        } else {
            NSApplicationActivationPolicy::Accessory
        };
        NSApplication::sharedApplication(self.mtm).setActivationPolicy(policy);
    }

    fn download_selected_model(&mut self) {
        if self.download.is_some() {
            return;
        }
        let Some(selected_id) = self
            .settings_window
            .as_ref()
            .and_then(|window| window.selected_model().cloned())
        else {
            return;
        };
        let Some(model) = self.models.get(&selected_id).cloned() else {
            return;
        };
        if model.installed() {
            return;
        }
        let total = model.total_bytes().max(1);
        let first_file = model
            .files
            .first()
            .map(|file| file.name.clone())
            .unwrap_or_default();
        self.download = Some(DownloadProgress {
            model_id: model.id.clone(),
            file: first_file,
            done: 0,
            total,
        });
        if let Some(window) = self.settings_window.as_ref() {
            window.set_download_ui(false, Some((0, total)));
            window.set_status(&t("model.download_started"), false);
        }
        model_download::start(model, self.download_tx.clone());
    }

    fn shutdown_for_quit(&mut self) {
        self.quitting = true;
        if let Some(mut capture) = self.capture.take() {
            capture.stop();
        }
        self.overlay.hide();
        self.worker.send(WorkerMsg::Shutdown);
    }
}

fn dictionary_error_text(error: &DictionaryError) -> String {
    match error {
        DictionaryError::MissingEquals(line) => tf("dict.error.missing_equals", &[("line", &line.to_string())]),
        DictionaryError::EmptyFrom(line) => tf("dict.error.empty_from", &[("line", &line.to_string())]),
        DictionaryError::EmptyTo(line) => tf("dict.error.empty_to", &[("line", &line.to_string())]),
    }
}

fn effective_idle_secs(minutes: u64) -> u64 {
    if let Ok(value) = std::env::var("DEEPVOICE_IDLE_TEST_SECS") {
        if let Ok(seconds) = value.parse::<u64>() {
            return seconds;
        }
    }
    minutes.saturating_mul(60)
}

fn install_menu_bar(
    mtm: objc2::MainThreadMarker,
    controller: &Retained<Controller>,
    state: &mut AppState,
) {
    let app = NSApplication::sharedApplication(mtm);
    let main_menu = NSMenu::new(mtm);

    let help_item = NSMenuItem::new(mtm);
    help_item.setTitle(&NSString::from_str(APP_TITLE_FOR_MENU));
    let help_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(APP_TITLE_FOR_MENU));
    help_item.setSubmenu(Some(&help_menu));
    main_menu.addItem(&help_item);

    help_menu.addItem(&menu_item(mtm, &t("menu.settings"), Some(sel!(openSettings:)), ",", Some(any(&**controller))));
    help_menu.addItem(&menu_item(mtm, &t("menu.quit"), Some(sel!(quitApplication:)), "q", Some(any(&**controller))));

    let edit_item = NSMenuItem::new(mtm);
    edit_item.setTitle(&NSString::from_str(&t("menu.edit")));
    let edit_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(&t("menu.edit")));
    edit_item.setSubmenu(Some(&edit_menu));
    edit_menu.addItem(&menu_item(mtm, &t("edit.undo"), Some(sel!(undo:)), "z", None));
    edit_menu.addItem(&menu_item(mtm, &t("edit.cut"), Some(sel!(cut:)), "x", None));
    edit_menu.addItem(&menu_item(mtm, &t("edit.copy"), Some(sel!(copy:)), "c", None));
    edit_menu.addItem(&menu_item(mtm, &t("edit.paste"), Some(sel!(paste:)), "v", None));
    edit_menu.addItem(&menu_item(mtm, &t("edit.select_all"), Some(sel!(selectAll:)), "a", None));
    main_menu.addItem(&edit_item);
    app.setMainMenu(Some(&main_menu));

    let status_bar = NSStatusBar::systemStatusBar();
    let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);
    if let Some(button) = status_item.button(mtm) {
        // The old menu bar used the generic mic.fill system symbol. Use the
        // DeepVoice mark as a template image so the system colours it for
        // light/dark menu bars (and at Retina density via the 36px bitmap).
        const TRAY_ICON: &[u8] = include_bytes!("../resources/TrayIconTemplate.png");
        let data = unsafe {
            NSData::dataWithBytes_length(TRAY_ICON.as_ptr().cast(), TRAY_ICON.len())
        };
        if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
            image.setTemplate(true);
            image.setSize(NSSize::new(18.0, 18.0));
            button.setImage(Some(&image));
        } else {
            button.setTitle(&NSString::from_str("DeepVoice"));
        }
        unsafe {
            button.setTarget(Some(any(&**controller)));
            button.setAction(Some(sel!(statusItemClicked:)));
        }
        button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
    }
    let status_menu = NSMenu::new(mtm);
    status_menu.addItem(&menu_item(mtm, &t("menu.settings"), Some(sel!(openSettings:)), ",", Some(any(&**controller))));
    status_menu.addItem(&menu_item(mtm, &t("menu.quit"), Some(sel!(quitApplication:)), "q", Some(any(&**controller))));
    state.status_item = Some(status_item);
    state.status_menu = Some(status_menu);
}

fn status_item_click() {
    let popup = with_state(|state| {
        let app = NSApplication::sharedApplication(state.mtm);
        // Accessibility (AXPress) invokes the action without a mouse event;
        // treat that like a normal left click.
        let Some(event) = app.currentEvent() else {
            state.show_settings(true);
            return None;
        };
        if event.r#type() == NSEventType::RightMouseUp
            || event.r#type() == NSEventType::RightMouseDown
        {
            let item = state.status_item.as_ref()?;
            let button = item.button(state.mtm)?;
            let menu = state.status_menu.clone()?;
            Some((menu, event, button))
        } else {
            state.show_settings(true);
            None
        }
    });
    if let Some((menu, event, button)) = popup.flatten() {
        NSMenu::popUpContextMenu_withEvent_forView(&menu, &event, &button);
    }
}

const APP_TITLE_FOR_MENU: &str = "DeepVoice";

fn menu_item(
    mtm: objc2::MainThreadMarker,
    title: &str,
    selector: Option<objc2::runtime::Sel>,
    key: &str,
    target: Option<&AnyObject>,
) -> Retained<NSMenuItem> {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            selector,
            &NSString::from_str(key),
        )
    };
    unsafe { item.setTarget(target) };
    item
}
