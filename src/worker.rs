//! The single inference worker. It owns the ONNX Runtime sessions, lazily
//! loads GigaAM on the first dictation, streams partials, and drops the whole
//! engine after a configurable period without dictation.

use gigastt_core::inference::{Engine, StreamingState};
use crate::audio::CaptureFailure;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum WorkerMsg {
    /// Begin a new utterance and load `model_dir` if needed.
    Start { token: u64, model_dir: PathBuf },
    /// Load the model without beginning an utterance (used for warm starts
    /// and the memory benchmark harness).
    Preload { model_dir: PathBuf },
    /// Mono 16 kHz f32 PCM.
    Audio(Vec<f32>),
    /// Finish the active utterance, run the tail through GigaAM and return all text.
    Stop { token: u64 },
    SetIdleSecs(u64),
    /// Unload the model immediately after every finished dictation. The next
    /// `Start` loads it again from disk.
    SetUnloadAfterEach(bool),
    UnloadNow,
    CaptureError(CaptureFailure),
    ActiveMicrophone(String),
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum WorkerEvent {
    LoadStarted {
        token: u64,
        model_dir: PathBuf,
    },
    ModelLoaded {
        token: u64,
        load_ms: u128,
    },
    Partial {
        token: u64,
        text: String,
    },
    Finished {
        token: u64,
        text: String,
        elapsed_ms: u128,
        error: Option<String>,
    },
    LoadError {
        token: u64,
        message: String,
    },
    Unloaded {
        idle: bool,
    },
    CaptureError(CaptureFailure),
    CaptureStarted {
        name: String,
    },
}

pub struct WorkerHandle {
    pub tx: Sender<WorkerMsg>,
    pub rx: Receiver<WorkerEvent>,
    join: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    pub fn spawn(idle_secs: u64) -> Self {
        let (tx, rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let join = thread::Builder::new()
            .name("deepvoice-inference".into())
            .spawn(move || worker_loop(rx, event_tx, idle_secs))
            .expect("spawn inference worker");
        Self {
            tx,
            rx: event_rx,
            join: Some(join),
        }
    }

    pub fn send(&self, message: WorkerMsg) {
        let _ = self.tx.send(message);
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerMsg::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

struct Session {
    token: u64,
    state: StreamingState,
    final_text: String,
    started: Instant,
}

struct Worker {
    engine: Option<Engine>,
    loaded_dir: Option<PathBuf>,
    session: Option<Session>,
    idle_secs: u64,
    unload_after_each: bool,
    last_activity: Instant,
    events: Sender<WorkerEvent>,
}

impl Worker {
    fn emit(&self, event: WorkerEvent) {
        let _ = self.events.send(event);
    }

    fn load_engine(&mut self, token: u64, model_dir: &Path) -> Result<(), String> {
        let dir = model_dir.to_string_lossy().into_owned();
        self.emit(WorkerEvent::LoadStarted {
            token,
            model_dir: model_dir.to_path_buf(),
        });
        let started = Instant::now();
        // One triplet is enough for one dictation at a time and is the lowest
        // memory configuration: the engine's default is two triplets.
        let engine = Engine::load_with_pool_size_min(&dir, 1, 1).map_err(|err| {
            format!(
                "{err}"
            )
        })?;
        self.engine = Some(engine);
        self.loaded_dir = Some(model_dir.to_path_buf());
        self.last_activity = Instant::now();
        self.emit(WorkerEvent::ModelLoaded {
            token,
            load_ms: started.elapsed().as_millis(),
        });
        Ok(())
    }

    fn ensure_engine(&mut self, token: u64, model_dir: &Path) -> Result<(), String> {
        let same = self.engine.is_some() && self.loaded_dir.as_deref() == Some(model_dir);
        if !same {
            self.engine = None;
            self.loaded_dir = None;
            self.load_engine(token, model_dir)?;
        }
        Ok(())
    }

    fn start(&mut self, token: u64, model_dir: PathBuf) {
        if self.session.is_some() {
            return;
        }
        if let Err(message) = self.ensure_engine(token, &model_dir) {
            self.emit(WorkerEvent::LoadError { token, message });
            return;
        }
        if let Some(engine) = self.engine.as_ref() {
            self.session = Some(Session {
                token,
                state: engine.create_state(false),
                final_text: String::new(),
                started: Instant::now(),
            });
        }
    }

    fn audio(&mut self, samples: Vec<f32>) {
        let (Some(engine), Some(session)) = (self.engine.as_ref(), self.session.as_mut()) else {
            return;
        };
        if samples.is_empty() {
            return;
        }
        let token = session.token;
        let events = self.events.clone();
        let mut guard = match engine.pool.checkout_blocking() {
            Ok(guard) => guard,
            Err(err) => {
                let _ = events.send(WorkerEvent::Finished {
                    token,
                    text: session.final_text.clone(),
                    elapsed_ms: session.started.elapsed().as_millis(),
                    error: Some(err.to_string()),
                });
                self.session = None;
                return;
            }
        };
        match engine.process_chunk(&samples, &mut session.state, &mut guard) {
            Ok(segments) => {
                if segments.is_empty() {
                    return;
                }
                let mut shown = session.final_text.clone();
                for segment in segments {
                    if segment.is_final {
                        session.final_text = join_text(&session.final_text, &segment.text);
                        shown = session.final_text.clone();
                    } else {
                        shown = join_text(&session.final_text, &segment.text);
                    }
                }
                let _ = events.send(WorkerEvent::Partial { token, text: shown });
            }
            Err(err) => {
                let _ = events.send(WorkerEvent::Finished {
                    token,
                    text: session.final_text.clone(),
                    elapsed_ms: session.started.elapsed().as_millis(),
                    error: Some(err.to_string()),
                });
                self.session = None;
            }
        }
    }

    fn stop(&mut self, token: u64) {
        let Some(mut session) = self.session.take() else {
            return;
        };
        if session.token != token {
            self.session = Some(session);
            return;
        }
        let mut text = session.final_text.clone();
        let mut error = None;
        if let Some(engine) = self.engine.as_ref() {
            if let Ok(mut guard) = engine.pool.checkout_blocking() {
                match engine.try_finish_stream(&mut session.state, &mut guard) {
                    Ok(Some(segment)) => {
                        text = join_text(&text, &segment.text);
                    }
                    Ok(None) => {}
                    Err(err) => {
                        // A failed final tail often still has a readable
                        // partial. flush_state keeps it instead of losing all.
                        if let Some(segment) = engine.flush_state(&mut session.state) {
                            text = join_text(&text, &segment.text);
                        }
                        error = Some(err.to_string());
                    }
                }
            } else {
                error = Some("session pool unavailable while finishing".into());
            }
        }
        self.last_activity = Instant::now();
        self.emit(WorkerEvent::Finished {
            token,
            text,
            elapsed_ms: session.started.elapsed().as_millis(),
            error,
        });
        if self.unload_after_each {
            self.unload();
        }
    }

    fn unload(&mut self) {
        let had_engine = self.engine.is_some();
        self.session = None;
        self.engine = None;
        self.loaded_dir = None;
        if had_engine {
            release_free_pages();
            self.emit(WorkerEvent::Unloaded { idle: true });
        }
    }

    fn maybe_unload_idle(&mut self) {
        if self.idle_secs == 0 || self.engine.is_none() || self.session.is_some() {
            return;
        }
        if self.last_activity.elapsed() >= Duration::from_secs(self.idle_secs) {
            self.unload();
        }
    }
}

fn worker_loop(rx: Receiver<WorkerMsg>, events: Sender<WorkerEvent>, idle_secs: u64) {
    let mut worker = Worker {
        engine: None,
        loaded_dir: None,
        session: None,
        idle_secs,
        unload_after_each: false,
        last_activity: Instant::now(),
        events,
    };
    loop {
        // With a loaded model, wake up periodically so idleness can be
        // enforced. With no model there is nothing to unload: block for free.
        let message = if worker.engine.is_some() {
            let wait = if worker.session.is_some() {
                Duration::from_millis(250)
            } else {
                Duration::from_millis(250)
            };
            match rx.recv_timeout(wait) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(message) => Some(message),
                Err(_) => break,
            }
        };
        if let Some(message) = message {
            match message {
                WorkerMsg::Start { token, model_dir } => worker.start(token, model_dir),
                WorkerMsg::Preload { model_dir } => {
                    if worker.engine.is_none() && worker.session.is_none() {
                        if let Err(message) = worker.ensure_engine(0, &model_dir) {
                            worker.emit(WorkerEvent::LoadError { token: 0, message });
                        }
                    }
                }
                WorkerMsg::Audio(samples) => worker.audio(samples),
                WorkerMsg::Stop { token } => worker.stop(token),
                WorkerMsg::SetIdleSecs(secs) => {
                    worker.idle_secs = secs;
                    worker.maybe_unload_idle();
                }
                WorkerMsg::SetUnloadAfterEach(enabled) => {
                    worker.unload_after_each = enabled;
                    if enabled && worker.session.is_none() {
                        worker.unload();
                    }
                }
                WorkerMsg::UnloadNow => {
                    if worker.session.is_none() {
                        worker.unload();
                    }
                }
                WorkerMsg::CaptureError(message) => {
                    worker.emit(WorkerEvent::CaptureError(message));
                }
                WorkerMsg::ActiveMicrophone(name) => {
                    worker.emit(WorkerEvent::CaptureStarted { name });
                }
                WorkerMsg::Shutdown => break,
            }
        }
        worker.maybe_unload_idle();
    }
}

/// The model owns pages in multiple allocator zones; on macOS this advice
/// returns free large allocations promptly so Activity Monitor sees the idle
/// footprint drop right after the unload event.
fn release_free_pages() {
    #[cfg(target_os = "macos")]
    unsafe {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut libc::c_void, goal: usize) -> usize;
        }
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

fn join_text(left: &str, right: &str) -> String {
    let left = left.trim_end();
    let right = right.trim();
    if right.is_empty() {
        return left.to_string();
    }
    if left.is_empty() {
        return right.to_string();
    }
    if right.starts_with([',', '.', '!', '?', ':', ';', '…', '»', ')']) {
        return format!("{left}{right}");
    }
    format!("{left} {right}")
}

/// Feed a 16 kHz mono WAV through the exact streaming path used by the app.
/// Used by `deepvoice transcribe` for deterministic engine checks and memory
/// measurements without needing microphone/accessibility permissions.
pub fn read_wav_samples(path: &Path) -> anyhow::Result<Vec<f32>> {
    use anyhow::{Context, bail};
    let mut reader = hound::WavReader::open(path).with_context(|| format!("open {}", path.display()))?;
    let spec = reader.spec();
    if spec.channels != 1 || spec.sample_rate != 16_000 {
        bail!(
            "expected mono 16 kHz WAV, got {} Hz / {} channels",
            spec.sample_rate,
            spec.channels
        );
    }
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => reader
            .samples::<i16>()
            .map(|sample| sample.map(|s| s as f32 / 32768.0))
            .collect::<Result<_, _>>()?,
    };
    Ok(samples)
}

pub fn transcribe_wav(path: &Path, model_dir: &Path) -> anyhow::Result<String> {
    let samples = read_wav_samples(path)?;
    let dir = model_dir.to_string_lossy().into_owned();
    let started = Instant::now();
    let mut engine = Engine::load_with_pool_size_min(&dir, 1, 1)?;
    if let Ok(secs) = std::env::var("DEEPVOICE_STREAM_WINDOW_SECS") {
        if let Ok(secs) = secs.parse::<f64>() {
            engine = engine.with_stream_max_window_secs(secs);
            eprintln!("STREAM_WINDOW_SECS={secs}");
        }
    }
    if let Ok(list) = std::env::var("DEEPVOICE_HOTWORDS") {
        let phrases: Vec<(String, f32)> = list
            .split('|')
            .filter(|phrase| !phrase.trim().is_empty())
            .map(|phrase| (phrase.trim().to_string(), 1.0))
            .collect();
        let boost = std::env::var("DEEPVOICE_HOTWORDS_BOOST")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(5.0);
        engine = engine.with_hotwords(&phrases, boost);
        eprintln!("HOTWORDS={} BOOST={boost}", phrases.len());
    }
    eprintln!("LOADED_MS={}", started.elapsed().as_millis());
    let mut state = engine.create_state(false);
    let mut guard = engine.pool.checkout_blocking()?;
    let mut text = String::new();
    for chunk in samples.chunks(1600) {
        let segments = engine.process_chunk(chunk, &mut state, &mut guard)?;
        for segment in segments {
            if segment.is_final {
                text = join_text(&text, &segment.text);
                eprintln!("PARTIAL_FINAL: {text}");
            } else {
                let shown = join_text(&text, &segment.text);
                eprintln!("PARTIAL: {shown}");
            }
        }
    }
    if let Some(segment) = engine.try_finish_stream(&mut state, &mut guard)? {
        text = join_text(&text, &segment.text);
    }
    eprintln!("TOTAL_MS={}", started.elapsed().as_millis());
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joining_streaming_segments_keeps_punctuation_attached() {
        assert_eq!(join_text("Hello", "world"), "Hello world");
        assert_eq!(join_text("Hello, world", "."), "Hello, world.");
        assert_eq!(join_text("", "  test  "), "test");
        assert_eq!(join_text("test", "  "), "test");
    }
}
