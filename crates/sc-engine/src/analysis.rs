//! The audio analysis thread: audio source → analyzer → observations/events.

use crate::config::AudioSource;
use crate::engine::CoreMsg;
use crate::logbuf::LogBuffer;
use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use sc_audio_io::AudioConsumer;
use sc_audio_io::file::{PacedSource, TestSignalSource};
use sc_dsp::{AnalysisEventKind, Analyzer, AnalyzerConfig};
use sc_types::{
    MonoNs, MusicalEvent, OnsetKind, SectionState, SourceKind, SourceObservation, TimedEvent,
};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum AnalysisCmd {
    SetManualBpm(Option<f64>),
    ScaleTempo(f64),
    NudgeMs(f64),
    AlignBeatAt(MonoNs),
    DownbeatAt(MonoNs),
    ReleaseDownbeat,
    Reset,
    Shutdown,
}

/// Recent onset for the UI.
#[derive(Debug, Clone, Serialize)]
pub struct OnsetMark {
    pub at_ns: MonoNs,
    pub kind: OnsetKind,
    pub strength: f32,
}

/// Everything the UI shows about the audio input and analysis.
#[derive(Debug, Clone, Serialize, Default)]
pub struct AudioView {
    pub running: bool,
    pub source: String,
    pub sample_rate: u32,
    pub error: Option<String>,
    pub bpm: Option<f64>,
    pub tempo_confidence: f32,
    pub locked: bool,
    pub manual_tempo: bool,
    pub section: Option<SectionState>,
    pub rms_db: f32,
    pub downbeat_confidence: f32,
    pub grid_confidence: f32,
    pub spectrum_db: Vec<f32>,
    pub band_odf: Vec<f32>,
    /// (min, max) per analysis hop, oldest first.
    pub waveform: Vec<(f32, f32)>,
    pub onsets: Vec<OnsetMark>,
    pub last_beat_ns: Option<MonoNs>,
    pub last_beat_in_bar: Option<u8>,
    /// Processing time / audio time, %.
    pub load_pct: f32,
    pub backlog_ms: f32,
    pub dropped_samples: u64,
    pub driver_errors: u64,
    pub clock_drift_ppm: f64,
    /// Analysis delay: beat detected this long after it happened (mean, ms).
    pub detection_delay_ms: f32,
    pub reconnects: u32,
}

enum Holder {
    #[cfg(feature = "device")]
    Live(#[allow(dead_code)] sc_audio_io::device::LiveInput),
    Paced(#[allow(dead_code)] PacedSource),
}

fn open(src: &AudioSource) -> Result<(Holder, AudioConsumer, String), String> {
    match src {
        AudioSource::Off => Err("audio off".into()),
        #[cfg(feature = "device")]
        AudioSource::Device(cfg) => {
            let (li, c) = sc_audio_io::device::LiveInput::open(cfg).map_err(|e| e.to_string())?;
            let d = format!(
                "{} @ {} Hz, {} ch, buffer {:?}",
                li.device_name, li.sample_rate, li.channels, li.buffer_frames
            );
            Ok((Holder::Live(li), c, d))
        }
        #[cfg(not(feature = "device"))]
        AudioSource::Device(_) => Err("built without audio device support".into()),
        AudioSource::File { path, looped } => {
            let (p, c) = PacedSource::wav(path, *looped).map_err(|e| e.to_string())?;
            Ok((Holder::Paced(p), c, format!("file {}", path.display())))
        }
        AudioSource::TestSignal { style, bpm } => {
            let spec = sc_testgen::scenarios::constant(*style, *bpm, 64);
            let (p, c) = TestSignalSource::start(&spec);
            Ok((
                Holder::Paced(p),
                c,
                format!("test signal {style:?} {bpm} BPM"),
            ))
        }
    }
}

pub struct AnalysisCtx {
    pub source: AudioSource,
    pub cfg: AnalyzerConfig,
    pub latency_ms: f64,
    pub tx: Sender<CoreMsg>,
    pub cmd: Receiver<AnalysisCmd>,
    pub view: Arc<Mutex<AudioView>>,
    pub log: Arc<LogBuffer>,
}

/// Thread body. Returns when it receives `Shutdown` or its channels close.
pub fn run(ctx: AnalysisCtx) {
    let AnalysisCtx {
        source,
        cfg,
        latency_ms,
        tx,
        cmd,
        view,
        log,
    } = ctx;
    let latency_ns = (latency_ms * 1e6) as MonoNs;
    let mut reconnects = 0u32;
    let mut first = true;
    'outer: loop {
        let (holder, mut cons, desc) = match open(&source) {
            Ok(x) => x,
            Err(e) => {
                if first {
                    log.error("audio", format!("cannot open audio source: {e}"));
                }
                first = false;
                {
                    let mut v = view.lock();
                    v.running = false;
                    v.error = Some(e);
                }
                // Retry every 3 s (device unplugged, driver busy, …).
                match cmd.recv_timeout(Duration::from_secs(3)) {
                    Ok(AnalysisCmd::Shutdown)
                    | Err(crossbeam_channel::RecvTimeoutError::Disconnected) => return,
                    _ => continue,
                }
            }
        };
        if !first {
            reconnects += 1;
        }
        first = false;
        log.info("audio", format!("audio input started: {desc}"));
        let sr = cons.sample_rate;
        let mut an = Analyzer::new(sr, cfg.clone());
        let mut buf = vec![0f32; 1024];
        let mut events = Vec::with_capacity(64);
        let mut wave: VecDeque<(f32, f32)> = VecDeque::with_capacity(1024);
        let mut onsets: VecDeque<OnsetMark> = VecDeque::with_capacity(64);
        let mut last_data = sc_time::now_ns();
        let mut last_pub = 0;
        let (mut busy_ns, mut audio_ns) = (0i64, 0i64);
        let mut delay_acc = (0.0f64, 0u32);
        let (mut last_beat_ns, mut last_bib) = (None, None);
        {
            let mut v = view.lock();
            v.running = true;
            v.error = None;
            v.source = desc;
            v.sample_rate = sr;
            v.reconnects = reconnects;
        }
        loop {
            while let Ok(c) = cmd.try_recv() {
                let pos_of = |t: MonoNs, cons: &AudioConsumer| {
                    let ri = cons.read_index() as f64;
                    ri + (t - cons.sample_to_ns(ri)) as f64 * sr as f64 / 1e9
                };
                match c {
                    AnalysisCmd::SetManualBpm(b) => an.set_manual_bpm(b),
                    AnalysisCmd::ScaleTempo(f) => an.scale_tempo(f),
                    AnalysisCmd::NudgeMs(ms) => an.nudge_ms(ms),
                    AnalysisCmd::AlignBeatAt(t) => an.align_beat_at(pos_of(t, &cons)),
                    AnalysisCmd::DownbeatAt(t) => an.set_downbeat_at(pos_of(t, &cons)),
                    AnalysisCmd::ReleaseDownbeat => an.release_downbeat(),
                    AnalysisCmd::Reset => an.reset(),
                    AnalysisCmd::Shutdown => break 'outer,
                }
            }
            let n = cons.read(&mut buf[..256]);
            let now = sc_time::now_ns();
            if n == 0 {
                let stalled = now - last_data > 2_000_000_000;
                let is_device = matches!(source, AudioSource::Device(_));
                if stalled && is_device {
                    log.warn("audio", "no audio for 2 s – reopening the device");
                    drop(holder);
                    view.lock().error = Some("audio stalled, reconnecting".into());
                    continue 'outer;
                }
                if stalled && !is_device {
                    view.lock().running = false;
                }
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            last_data = now;
            let t_start = sc_time::now_ns();
            events.clear();
            an.process(&buf[..n], &mut events);
            busy_ns += sc_time::now_ns() - t_start;
            audio_ns += (n as f64 * 1e9 / sr as f64) as i64;
            let vis = an.visuals();
            if wave.len() >= 1024 {
                wave.pop_front();
            }
            wave.push_back((vis.wave_min, vis.wave_max));
            let st = *an.state();
            for e in &events {
                let t = cons.sample_to_ns(e.sample_pos);
                match &e.kind {
                    AnalysisEventKind::Beat {
                        bpm,
                        confidence,
                        beat_in_bar,
                        ..
                    } => {
                        let det = now - t;
                        delay_acc.0 += det as f64 / 1e6;
                        delay_acc.1 += 1;
                        let db_ok = st.grid.is_some_and(|g| g.downbeat_confidence >= 0.5);
                        last_beat_ns = Some(t);
                        last_bib = Some(*beat_in_bar);
                        let _ = tx.try_send(CoreMsg::Obs(SourceObservation {
                            source: SourceKind::Audio,
                            channel: 0,
                            observed_at_ns: now,
                            beat_time_ns: t - latency_ns,
                            beat_in_bar: db_ok.then_some(*beat_in_bar),
                            beats_per_bar: cfg.beats_per_bar,
                            bpm: *bpm,
                            confidence: *confidence,
                            playing: st.section != SectionState::Silence,
                        }));
                    }
                    AnalysisEventKind::Onset { kind, strength } => {
                        if onsets.len() >= 64 {
                            onsets.pop_front();
                        }
                        onsets.push_back(OnsetMark {
                            at_ns: t,
                            kind: *kind,
                            strength: *strength,
                        });
                        let _ = tx.try_send(CoreMsg::Event(TimedEvent {
                            at_ns: t,
                            event: MusicalEvent::Onset {
                                kind: *kind,
                                strength: *strength,
                            },
                        }));
                    }
                    AnalysisEventKind::TempoChanged { from: Some(f), to } => {
                        let _ = tx.try_send(CoreMsg::Event(TimedEvent {
                            at_ns: t,
                            event: MusicalEvent::TempoChange {
                                from_bpm: *f,
                                to_bpm: *to,
                            },
                        }));
                    }
                    AnalysisEventKind::TempoChanged { .. } => {}
                    AnalysisEventKind::Section(ev) => {
                        log.info("audio", format!("section: {ev:?}"));
                        let _ = tx.try_send(CoreMsg::Event(TimedEvent {
                            at_ns: t,
                            event: ev.clone(),
                        }));
                    }
                }
            }
            if now - last_pub > 33_000_000 {
                last_pub = now;
                let c = &cons.counters;
                use std::sync::atomic::Ordering::Relaxed;
                let mut v = view.lock();
                v.bpm = st.bpm;
                v.tempo_confidence = st.tempo_confidence;
                v.locked = st.locked;
                v.manual_tempo = st.manual_tempo;
                v.section = Some(st.section);
                v.rms_db = st.rms_db;
                v.downbeat_confidence = st.grid.map(|g| g.downbeat_confidence).unwrap_or(0.0);
                v.grid_confidence = st.grid.map(|g| g.confidence).unwrap_or(0.0);
                v.spectrum_db = vis.spectrum_db.to_vec();
                v.band_odf = vis.band_odf.to_vec();
                v.waveform = wave.iter().copied().collect();
                v.onsets = onsets.iter().cloned().collect();
                v.last_beat_ns = last_beat_ns;
                v.last_beat_in_bar = last_bib;
                v.load_pct = if audio_ns > 0 {
                    (busy_ns as f64 / audio_ns as f64 * 100.0) as f32
                } else {
                    0.0
                };
                v.backlog_ms = cons.backlog() as f32 * 1000.0 / sr as f32;
                v.dropped_samples = c.dropped.load(Relaxed);
                v.driver_errors = c.errors.load(Relaxed);
                v.clock_drift_ppm = cons.clock.drift_ppm();
                if delay_acc.1 > 0 {
                    v.detection_delay_ms = (delay_acc.0 / delay_acc.1 as f64) as f32;
                }
                if audio_ns > 5_000_000_000 {
                    busy_ns /= 2;
                    audio_ns /= 2;
                }
            }
        }
    }
    view.lock().running = false;
}
