//! Microphone enumeration, priority-based selection, and capture. The
//! CoreAudio stream exists only while the overlay is visible.

use crate::settings::MicPreference;
use crate::worker::WorkerMsg;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureFailure {
    NoDevice,
    NoneAvailable,
    Config(String),
    UnsupportedFormat(String),
    Open(String),
    Start(String),
    Runtime(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

pub struct CaptureHandle {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl CaptureHandle {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for CaptureHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// All currently connected input devices, with stable CoreAudio UIDs.
pub fn input_devices() -> Vec<InputDeviceInfo> {
    let host = cpal::default_host();
    let default_id = host
        .default_input_device()
        .and_then(|device| device.id().ok())
        .map(|id| id.to_string());
    let Ok(devices) = host.input_devices() else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for device in devices {
        let Ok(id) = device.id() else {
            continue;
        };
        let id = id.to_string();
        if !seen.insert(id.clone()) {
            continue;
        }
        let name = device
            .description()
            .map(|description| description.name().to_string())
            .unwrap_or_else(|_| device.to_string());
        #[cfg(target_os = "linux")]
        {
            // ALSA exposes a large number of plugin PCMs as "devices" (null,
            // rate converters, upmixers, …). Only surface the usable default,
            // PulseAudio, and per-card sysdefault entries in the priority UI.
            if !(id == "alsa:default" || id.contains(":sysdefault:")) {
                continue;
            }
        }
        let is_default = default_id.as_deref() == Some(id.as_str());
        result.push(InputDeviceInfo {
            id,
            name,
            is_default,
        });
    }
    result
}

/// Starts capture on a dedicated thread. Configuration/device errors are
/// reported asynchronously through the worker's `CaptureError` event.
/// The first available entry in `priority` wins. `SystemDefault` always
/// resolves to whatever macOS currently uses as its default input.
pub fn start(tx: Sender<WorkerMsg>, priority: Vec<MicPreference>) -> CaptureHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let join = thread::Builder::new()
        .name("deepvoice-capture".into())
        .spawn(move || match capture_loop(tx.clone(), stop_thread, priority) {
            Ok(()) => {}
            Err(failure) => {
                let _ = tx.send(WorkerMsg::CaptureError(failure));
            }
        })
        .ok();
    CaptureHandle { stop, join }
}

fn capture_loop(
    tx: Sender<WorkerMsg>,
    stop: Arc<AtomicBool>,
    priority: Vec<MicPreference>,
) -> Result<(), CaptureFailure> {
    let host = cpal::default_host();
    let device = select_device(&host, &priority)?;
    let display_name = device
        .description()
        .map(|description| description.name().to_string())
        .unwrap_or_else(|_| device.to_string());
    let _ = tx.send(WorkerMsg::ActiveMicrophone(display_name));

    let supported = device
        .default_input_config()
        .map_err(|err| CaptureFailure::Config(err.to_string()))?;
    let sample_format = supported.sample_format();
    let config = supported.config();
    let channels = config.channels as usize;
    let input_rate = config.sample_rate;
    let (raw_tx, raw_rx) = mpsc::channel::<Vec<f32>>();

    let error_tx = tx.clone();
    let err_fn = move |err: cpal::Error| {
        let _ = error_tx.send(WorkerMsg::CaptureError(CaptureFailure::Runtime(
            err.to_string(),
        )));
    };

    // Downmix each device buffer to mono in the audio callback. Sample-rate
    // conversion happens on our capture thread (not the real-time callback).
    let stream = match sample_format {
        cpal::SampleFormat::F32 => {
            let sink = raw_tx.clone();
            device.build_input_stream(
                config.clone(),
                move |data: &[f32], _: &_| {
                    let _ = sink.send(downmix(data, channels));
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let sink = raw_tx.clone();
            device.build_input_stream(
                config.clone(),
                move |data: &[i16], _: &_| {
                    let _ = sink.send(downmix(data, channels));
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let sink = raw_tx.clone();
            device.build_input_stream(
                config.clone(),
                move |data: &[u16], _: &_| {
                    let _ = sink.send(downmix(data, channels));
                },
                err_fn,
                None,
            )
        }
        other => return Err(CaptureFailure::UnsupportedFormat(other.to_string())),
    }
    .map_err(|err| CaptureFailure::Open(err.to_string()))?;

    stream
        .play()
        .map_err(|err| CaptureFailure::Start(err.to_string()))?;

    let mut resampler = LinearResampler::new(input_rate as f64);
    while !stop.load(Ordering::Relaxed) {
        match raw_rx.recv_timeout(Duration::from_millis(100)) {
            Ok(mono) => {
                let mut pcm = Vec::with_capacity(mono.len() / 3 + 2);
                resampler.process(&mono, &mut pcm);
                if !pcm.is_empty() && tx.send(WorkerMsg::Audio(pcm)).is_err() {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    // Drop the stream explicitly, closing the microphone indicator.
    drop(stream);
    Ok(())
}

fn select_device(host: &cpal::Host, priority: &[MicPreference]) -> Result<cpal::Device, CaptureFailure> {
    if priority.is_empty() {
        return host
            .default_input_device()
            .ok_or(CaptureFailure::NoDevice);
    }
    for preference in priority {
        match preference {
            MicPreference::SystemDefault => {
                if let Some(device) = host.default_input_device() {
                    if device.default_input_config().is_ok() {
                        return Ok(device);
                    }
                }
            }
            MicPreference::Device { id, .. } => {
                let Ok(devices) = host.input_devices() else {
                    continue;
                };
                for device in devices {
                    if device
                        .id()
                        .map(|device_id| device_id.to_string() == *id)
                        .unwrap_or(false)
                        && device.default_input_config().is_ok()
                    {
                        return Ok(device);
                    }
                }
            }
        }
    }
    Err(CaptureFailure::NoneAvailable)
}

trait DownmixSample: Copy {
    fn to_f32(self) -> f32;
}

impl DownmixSample for f32 {
    fn to_f32(self) -> f32 {
        self
    }
}

impl DownmixSample for i16 {
    fn to_f32(self) -> f32 {
        self as f32 / 32768.0
    }
}

impl DownmixSample for u16 {
    fn to_f32(self) -> f32 {
        (self as f32 - 32768.0) / 32768.0
    }
}

fn downmix<T: DownmixSample>(data: &[T], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return data.iter().map(|sample| sample.to_f32()).collect();
    }
    data.chunks_exact(channels)
        .map(|frame| frame.iter().map(|sample| sample.to_f32()).sum::<f32>() / channels as f32)
        .collect()
}

/// Streaming linear interpolation to 16 kHz. Speech models tolerate this
/// cleanly, and it handles 44.1 kHz as well as 48 kHz devices.
struct LinearResampler {
    step: f64,
    next_out: f64,
    index: u64,
    previous: f32,
    has_previous: bool,
    passthrough: bool,
}

impl LinearResampler {
    fn new(input_rate: f64) -> Self {
        Self {
            step: input_rate / 16_000.0,
            next_out: 0.0,
            index: 0,
            previous: 0.0,
            has_previous: false,
            passthrough: (input_rate - 16_000.0).abs() < 0.5,
        }
    }

    fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        if self.passthrough {
            output.extend_from_slice(input);
            return;
        }
        for &current in input {
            if !self.has_previous {
                output.push(current);
                self.next_out = self.step;
                self.previous = current;
                self.has_previous = true;
                self.index = 1;
                continue;
            }
            let n = self.index as f64;
            while self.next_out <= n {
                let frac = (self.next_out - (n - 1.0)).clamp(0.0, 1.0) as f32;
                output.push(self.previous + (current - self.previous) * frac);
                self.next_out += self.step;
            }
            self.previous = current;
            self.index += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_downmix_averages_channels() {
        let data = [1.0f32, 0.0, 0.0, 1.0];
        assert_eq!(downmix(&data, 2), vec![0.5, 0.5]);
    }

    #[test]
    fn resampler_48k_to_16k_keeps_duration() {
        let mut resampler = LinearResampler::new(48_000.0);
        let input: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.01).sin()).collect();
        let mut out = Vec::new();
        resampler.process(&input, &mut out);
        assert!((out.len() as i64 - 16_000).abs() <= 1, "got {}", out.len());
    }

    #[test]
    fn resampler_44100_stays_close_to_16k() {
        let mut resampler = LinearResampler::new(44_100.0);
        let mut out = Vec::new();
        resampler.process(&vec![0.0; 44_100], &mut out);
        assert!((out.len() as i64 - 16_000).abs() <= 2, "got {}", out.len());
    }
}
