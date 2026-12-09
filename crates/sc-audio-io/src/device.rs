//! Live audio devices through cpal.
//!
//! Supported host APIs (as provided by cpal): WASAPI (Windows, default),
//! ASIO (Windows, cargo feature `asio`), CoreAudio (macOS), ALSA (Linux,
//! default; PipeWire/PulseAudio devices appear through the ALSA plugins,
//! including "monitor" sources for system-audio loopback), JACK (feature
//! `jack`). On WASAPI, output devices are listed as loopback candidates.

use crate::transfer::{AudioConsumer, audio_channel};
use crate::{AudioError, AudioInputConfig, DeviceInfo};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

fn host_for(name: Option<&str>) -> Result<cpal::Host, AudioError> {
    match name {
        None => Ok(cpal::default_host()),
        Some(n) => {
            let id = cpal::available_hosts()
                .into_iter()
                .find(|h| h.name().eq_ignore_ascii_case(n))
                .ok_or_else(|| AudioError::NoDevice(format!("host '{n}' not available")))?;
            cpal::host_from_id(id).map_err(|e| AudioError::Backend(e.to_string()))
        }
    }
}

fn dev_name(d: &cpal::Device) -> String {
    d.description()
        .map(|x| x.name().to_string())
        .unwrap_or_else(|_| "<unknown>".into())
}

/// List input devices of all available hosts.
pub fn list_devices() -> Vec<DeviceInfo> {
    let mut out = Vec::new();
    for id in cpal::available_hosts() {
        let Ok(host) = cpal::host_from_id(id) else {
            continue;
        };
        let default_name = host.default_input_device().map(|d| dev_name(&d));
        let Ok(devs) = host.devices() else { continue };
        for d in devs {
            let name = dev_name(&d);
            let loopback = !d.supports_input() && d.supports_output() && id.name() == "WASAPI";
            if !d.supports_input() && !loopback {
                continue;
            }
            let cfg = if loopback {
                d.default_output_config()
            } else {
                d.default_input_config()
            };
            let Ok(cfg) = cfg else { continue };
            let rates = d
                .supported_input_configs()
                .map(|it| {
                    it.map(|r| (r.min_sample_rate(), r.max_sample_rate()))
                        .collect()
                })
                .unwrap_or_default();
            out.push(DeviceInfo {
                host: id.name().to_string(),
                is_default: Some(&name) == default_name.as_ref(),
                name,
                channels: cfg.channels(),
                default_sample_rate: cfg.sample_rate(),
                sample_rates: rates,
                loopback,
            });
        }
    }
    out
}

/// An open live input. Dropping it stops the stream.
pub struct LiveInput {
    stop: Option<mpsc::Sender<()>>,
    handle: Option<JoinHandle<()>>,
    pub device_name: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub buffer_frames: Option<u32>,
}

impl LiveInput {
    /// Open the configured device. The cpal stream lives on a dedicated
    /// owner thread (cpal streams are not `Send` on every platform).
    pub fn open(cfg: &AudioInputConfig) -> Result<(Self, AudioConsumer), AudioError> {
        let (ready_tx, ready_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let cfg = cfg.clone();
        let handle = std::thread::Builder::new()
            .name("sc-audio-device".into())
            .spawn(move || match build(&cfg) {
                Ok((stream, info, consumer)) => {
                    if let Err(e) = stream.play() {
                        let _ = ready_tx.send(Err(AudioError::Backend(e.to_string())));
                        return;
                    }
                    let _ = ready_tx.send(Ok((info, consumer)));
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| AudioError::Backend(e.to_string()))?;
        let (info, consumer) = ready_rx
            .recv_timeout(Duration::from_secs(10))
            .map_err(|_| AudioError::Backend("audio device did not start within 10 s".into()))??;
        Ok((
            Self {
                stop: Some(stop_tx),
                handle: Some(handle),
                device_name: info.0,
                sample_rate: info.1,
                channels: info.2,
                buffer_frames: cfg_buffer(&info.3),
            },
            consumer,
        ))
    }
}

fn cfg_buffer(b: &cpal::BufferSize) -> Option<u32> {
    match b {
        cpal::BufferSize::Fixed(n) => Some(*n),
        cpal::BufferSize::Default => None,
    }
}

impl Drop for LiveInput {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

type Built = (
    cpal::Stream,
    (String, u32, u16, cpal::BufferSize),
    AudioConsumer,
);

fn build(cfg: &AudioInputConfig) -> Result<Built, AudioError> {
    let host = host_for(cfg.host.as_deref())?;
    let device = match &cfg.device {
        None => host
            .default_input_device()
            .ok_or_else(|| AudioError::NoDevice("no default input".into()))?,
        Some(want) => {
            let w = want.to_lowercase();
            host.devices()
                .map_err(|e| AudioError::Backend(e.to_string()))?
                .find(|d| dev_name(d).to_lowercase().contains(&w))
                .ok_or_else(|| AudioError::NoDevice(want.clone()))?
        }
    };
    let name = dev_name(&device);
    let loopback = !device.supports_input() && device.supports_output();
    let def = if loopback {
        device.default_output_config()
    } else {
        device.default_input_config()
    }
    .map_err(|e| AudioError::Backend(e.to_string()))?;
    let mut sc = def.config();
    if let Some(sr) = cfg.sample_rate {
        sc.sample_rate = sr;
    }
    if let Some(b) = cfg.buffer_frames {
        sc.buffer_size = cpal::BufferSize::Fixed(b);
    }
    let fmt = def.sample_format();
    let (tx, rx) = audio_channel(sc.sample_rate, 2.0);
    let select = cfg.channels.clone();
    let channels = sc.channels;
    let stream = match fmt {
        SampleFormat::F32 => run::<f32>(&device, &sc, tx, select),
        SampleFormat::I16 => run::<i16>(&device, &sc, tx, select),
        SampleFormat::I32 => run::<i32>(&device, &sc, tx, select),
        SampleFormat::U16 => run::<u16>(&device, &sc, tx, select),
        SampleFormat::F64 => run::<f64>(&device, &sc, tx, select),
        other => {
            return Err(AudioError::Backend(format!(
                "unsupported sample format {other:?}"
            )));
        }
    }
    .or_else(|e| {
        // Fixed buffer sizes are not supported by every driver: retry with default.
        if matches!(sc.buffer_size, cpal::BufferSize::Fixed(_)) {
            tracing::warn!("fixed buffer size rejected ({e}), retrying with driver default");
            Err(e)
        } else {
            Err(e)
        }
    })?;
    Ok((stream, (name, sc.sample_rate, channels, sc.buffer_size), rx))
}

fn run<T>(
    device: &cpal::Device,
    sc: &cpal::StreamConfig,
    mut tx: crate::AudioProducer,
    select: Vec<u16>,
) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let ch = sc.channels as usize;
    let counters = tx.counters.clone();
    device
        .build_input_stream::<T, _, _>(
            sc.clone(),
            move |data: &[T], info: &cpal::InputCallbackInfo| {
                // Capture time of the first frame = now − (callback − capture).
                let ts = info.timestamp();
                let delay = ts.callback.saturating_duration_since(ts.capture).as_nanos() as i64;
                let at = sc_time::now_ns() - delay;
                let frames = data.len() / ch.max(1);
                tx.push_interleaved(frames, ch, &select, |i| data[i].to_sample::<f32>(), at);
            },
            move |err| {
                counters
                    .errors
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                // Not in the audio callback: logging is fine here.
                tracing::error!("audio stream error: {err}");
            },
            None,
        )
        .map_err(|e| AudioError::Backend(e.to_string()))
}
