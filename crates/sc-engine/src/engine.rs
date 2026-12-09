//! Engine lifecycle, core loop and command handling.

use crate::analysis::{self, AnalysisCmd, AnalysisCtx, AudioView};
use crate::config::{AudioSource, EngineConfig};
use crate::logbuf::LogBuffer;
use crate::midi_in::{MidiClockDecoder, MtcDecoder};
use crate::status::*;
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use parking_lot::Mutex;
use sc_clock::TapTempo;
use sc_djlink::{DjLinkListener, DjLinkState, MasterMode};
use sc_events::{
    DmxBeatChannels, MidiClockGen, Scheduled, StateStream, TriggerEngine, TriggerEngineConfig,
    TriggerRule,
};
use sc_output::OutputManager;
use sc_sync::{ArbitrationMode, SyncEngine};
use sc_types::{ClockSnapshot, MonoNs, MusicalEvent, SourceKind, SourceObservation, TimedEvent};
use serde::Deserialize;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::Duration;

/// Messages into the core loop from source threads.
pub enum CoreMsg {
    Obs(SourceObservation),
    Event(TimedEvent),
    DjLink(sc_djlink::listener::Received),
    Midi(MonoNs, Vec<u8>),
    #[cfg(feature = "tcnet")]
    Tcnet(sc_showkontrol::live::TcnetUpdate),
}

/// User commands (UI, CLI, remote control).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "cmd", content = "arg", rename_all = "snake_case")]
pub enum Command {
    Tap,
    SetManualBpm(Option<f64>),
    /// Align the beat phase of the master clock (and the analyzer) to "now".
    BeatNow,
    /// Declare "now" as a downbeat.
    DownbeatNow,
    ReleaseDownbeat,
    NudgeMs(f64),
    HalveTempo,
    DoubleTempo,
    ResetAnalysis,
    SetArbitration(ArbitrationMode),
    SetSourceEnabled {
        source: SourceKind,
        enabled: bool,
    },
    SetDjLinkMaster(MasterMode),
    Arm {
        output: String,
        armed: bool,
    },
    ArmAll(bool),
    SetRules(Vec<TriggerRule>),
    TestRule(String),
    ClockStop,
    ClockResume,
}

struct Shared {
    snapshot: Mutex<ClockSnapshot>,
    status: Mutex<Option<EngineStatus>>,
    audio: Arc<Mutex<AudioView>>,
}

pub struct Engine {
    cfg: EngineConfig,
    cmd_tx: Sender<Command>,
    core: Option<JoinHandle<()>>,
    analysis_tx: Option<Sender<AnalysisCmd>>,
    analysis: Option<JoinHandle<()>>,
    shared: Arc<Shared>,
    pub log: Arc<LogBuffer>,
    _djlink: Option<Arc<DjLinkListener>>,
    #[cfg(feature = "tcnet")]
    _tcnet: Option<sc_showkontrol::live::ShowKontrolListener>,
    #[cfg(feature = "midi")]
    _midi_in: Option<midir::MidiInputConnection<()>>,
}

impl Engine {
    pub fn start(cfg: EngineConfig) -> anyhow::Result<Self> {
        cfg.validate()?;
        let log = Arc::new(LogBuffer::new(1000));
        log.info(
            "engine",
            format!("SYNC CORE {} starting", env!("CARGO_PKG_VERSION")),
        );
        let (core_tx, core_rx) = bounded::<CoreMsg>(4096);
        let (cmd_tx, cmd_rx) = unbounded::<Command>();
        let shared = Arc::new(Shared {
            snapshot: Mutex::new(ClockSnapshot::idle(sc_time::now_ns())),
            status: Mutex::new(None),
            audio: Arc::new(Mutex::new(AudioView::default())),
        });

        // ---- audio analysis ----
        let (analysis_tx, analysis) = if !matches!(cfg.audio, AudioSource::Off) {
            let (atx, arx) = unbounded();
            let ctx = AnalysisCtx {
                source: cfg.audio.clone(),
                cfg: cfg.analyzer.clone(),
                latency_ms: cfg.audio_latency_ms,
                tx: core_tx.clone(),
                cmd: arx,
                view: shared.audio.clone(),
                log: log.clone(),
            };
            let h = std::thread::Builder::new()
                .name("sc-analysis".into())
                .spawn(move || analysis::run(ctx))?;
            (Some(atx), Some(h))
        } else {
            (None, None)
        };

        // ---- Pro DJ Link ----
        let djlink = if cfg.djlink.enabled {
            let (tx, rx) = unbounded();
            let l = DjLinkListener::start(&cfg.djlink, tx);
            for e in &l.errors {
                log.error("djlink", e.clone());
            }
            log.info("djlink", format!("listening on ports {:?}", l.bound));
            let ctx = core_tx.clone();
            std::thread::Builder::new()
                .name("sc-djlink-fwd".into())
                .spawn(move || {
                    for r in rx {
                        if ctx.send(CoreMsg::DjLink(r)).is_err() {
                            break;
                        }
                    }
                })?;
            Some(Arc::new(l))
        } else {
            None
        };

        // ---- ShowKontrol / TCNet ----
        #[cfg(feature = "tcnet")]
        let tcnet = if cfg.showkontrol.enabled {
            let (tx, rx) = unbounded();
            let sk = &cfg.showkontrol;
            let l = sc_showkontrol::live::ShowKontrolListener::start(
                sc_showkontrol::ShowKontrolConfig {
                    latency_ms: sk.latency_ms,
                    prefer_master_layer: sk.prefer_master_layer,
                    fixed_layer: sk.fixed_layer,
                },
                tx,
            );
            let ctx = core_tx.clone();
            std::thread::Builder::new()
                .name("sc-tcnet-fwd".into())
                .spawn(move || {
                    for r in rx {
                        if ctx.send(CoreMsg::Tcnet(r)).is_err() {
                            break;
                        }
                    }
                })?;
            log.info("showkontrol", "TCNet node started (passive slave)");
            Some(l)
        } else {
            None
        };
        #[cfg(not(feature = "tcnet"))]
        if cfg.showkontrol.enabled {
            log.warn(
                "showkontrol",
                "this build has no TCNet support (feature 'tcnet')",
            );
        }

        // ---- MIDI in ----
        let mut midi_view = MidiInView {
            enabled: cfg.midi_in.enabled,
            port: cfg.midi_in.port.clone(),
            ..Default::default()
        };
        #[cfg(feature = "midi")]
        let midi_in = if cfg.midi_in.enabled {
            let (tx, rx) = bounded(4096);
            match crate::midi_in::live::open(&cfg.midi_in.port, tx) {
                Ok(c) => {
                    midi_view.connected = true;
                    log.info("midi", format!("MIDI input '{}' open", cfg.midi_in.port));
                    let ctx = core_tx.clone();
                    std::thread::Builder::new()
                        .name("sc-midi-fwd".into())
                        .spawn(move || {
                            for (t, b) in rx {
                                if ctx.send(CoreMsg::Midi(t, b)).is_err() {
                                    break;
                                }
                            }
                        })?;
                    Some(c)
                }
                Err(e) => {
                    log.error("midi", e.clone());
                    midi_view.error = Some(e);
                    None
                }
            }
        } else {
            None
        };

        // ---- outputs + core ----
        let outputs = OutputManager::new(&cfg.outputs);
        for o in &cfg.outputs {
            log.info(
                "output",
                format!("output '{}' ({}) created – DISARMED", o.id, o.name),
            );
        }
        let core_ctx = CoreCtx {
            cfg: cfg.clone(),
            rx: core_rx,
            cmd: cmd_rx,
            shared: shared.clone(),
            log: log.clone(),
            outputs,
            analysis_tx: analysis_tx.clone(),
            djlink: djlink.clone(),
            midi_view,
        };
        let core = std::thread::Builder::new()
            .name("sc-core".into())
            .spawn(move || core_loop(core_ctx))?;
        drop(core_tx);

        Ok(Self {
            cfg,
            cmd_tx,
            core: Some(core),
            analysis_tx,
            analysis,
            shared,
            log,
            _djlink: djlink,
            #[cfg(feature = "tcnet")]
            _tcnet: tcnet,
            #[cfg(feature = "midi")]
            _midi_in: midi_in,
        })
    }

    pub fn config(&self) -> &EngineConfig {
        &self.cfg
    }

    pub fn command(&self, c: Command) {
        let _ = self.cmd_tx.send(c);
    }

    /// Latest clock snapshot (updated every core tick, ~1 kHz).
    pub fn snapshot(&self) -> ClockSnapshot {
        *self.shared.snapshot.lock()
    }

    /// Latest full status (updated at ~30 Hz).
    pub fn status(&self) -> Option<EngineStatus> {
        self.shared.status.lock().clone()
    }

    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        if let Some(a) = self.analysis_tx.take() {
            let _ = a.send(AnalysisCmd::Shutdown);
        }
        if let Some(h) = self.analysis.take() {
            let _ = h.join();
        }
        // Closing the command channel stops the core loop.
        let (dead, _) = unbounded();
        self.cmd_tx = dead;
        if let Some(h) = self.core.take() {
            let _ = h.join();
        }
        self.log.info("engine", "stopped");
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

struct CoreCtx {
    cfg: EngineConfig,
    rx: Receiver<CoreMsg>,
    cmd: Receiver<Command>,
    shared: Arc<Shared>,
    log: Arc<LogBuffer>,
    outputs: OutputManager,
    analysis_tx: Option<Sender<AnalysisCmd>>,
    djlink: Option<Arc<DjLinkListener>>,
    midi_view: MidiInView,
}

fn core_loop(ctx: CoreCtx) {
    let CoreCtx {
        mut cfg,
        rx,
        cmd,
        shared,
        log,
        outputs,
        analysis_tx,
        djlink,
        mut midi_view,
    } = ctx;
    let t_start = sc_time::now_ns();
    let mut sync = SyncEngine::new(cfg.sync.clone());
    let mut dj = DjLinkState::new(cfg.djlink.master, cfg.djlink.latency_ms);
    let mut midi_clk = MidiClockDecoder::new(cfg.midi_in.beats_per_bar, cfg.midi_in.latency_ms);
    let mut mtc = MtcDecoder::default();
    let mut triggers = TriggerEngine::new(
        TriggerEngineConfig {
            lookahead_ns: (cfg.trigger_lookahead_ms * 1e6) as MonoNs,
            require_running: true,
        },
        cfg.rules.clone(),
    );
    let g = &cfg.generators;
    let mut midi_gen = g.midi_clock_output.as_ref().map(|o| {
        let mut m = MidiClockGen::new(o.clone());
        m.transport = g.midi_clock_transport;
        m
    });
    let mut state_gen = g.osc_state_output.as_ref().map(|o| {
        StateStream::new(
            o.clone(),
            g.osc_state_prefix.clone().unwrap_or("/sync-core".into()),
            g.osc_state_rate_hz.unwrap_or(30.0),
        )
    });
    let mut dmx_gen = g
        .dmx_beat_output
        .as_ref()
        .map(|o| DmxBeatChannels::new(o.clone(), g.dmx_beat_channel.unwrap_or(1)));
    #[cfg(feature = "tcnet")]
    let mut sk_view = ShowKontrolView {
        enabled: cfg.showkontrol.enabled,
        available: true,
        ..Default::default()
    };
    #[cfg(not(feature = "tcnet"))]
    let sk_view = ShowKontrolView {
        enabled: cfg.showkontrol.enabled,
        available: false,
        ..Default::default()
    };

    let mut tap = TapTempo::default();
    let mut musical: Vec<MusicalEvent> = Vec::with_capacity(32);
    let mut timed: Vec<TimedEvent> = Vec::with_capacity(32);
    let mut clock_events = Vec::with_capacity(8);
    let mut sched: Vec<Scheduled> = Vec::with_capacity(128);
    let mut metrics = CoreMetrics::default();
    let (mut late_sum, mut work_sum) = (0.0, 0.0);
    let mut src_lat: Option<f64> = None;
    let period = (cfg.core_period_us.max(250) * 1000) as MonoNs;
    let mut next = sc_time::now_ns();
    let mut last_status = 0;
    let mut audio_running_prev = false;

    loop {
        // ---------- wait for the next tick ----------
        next += period;
        let now0 = sc_time::now_ns();
        if next > now0 {
            std::thread::sleep(Duration::from_nanos((next - now0) as u64));
        } else if now0 - next > 50 * period {
            next = now0; // re-anchor after a long stall (suspend, debugger)
        }
        let now = sc_time::now_ns();
        let late = (now - next).max(0) as f64 / 1e3;
        metrics.ticks += 1;
        late_sum += late;
        metrics.wake_late_max_us = metrics.wake_late_max_us.max(late);
        if late > 5000.0 {
            metrics.overruns += 1;
        }

        // ---------- commands ----------
        loop {
            match cmd.try_recv() {
                Ok(c) => handle_command(
                    c,
                    now,
                    &mut sync,
                    &mut triggers,
                    &mut tap,
                    &mut dj,
                    &outputs,
                    analysis_tx.as_ref(),
                    &log,
                    &mut sched,
                    &mut cfg,
                ),
                Err(crossbeam_channel::TryRecvError::Empty) => break,
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    outputs.arm("*", false);
                    return;
                }
            }
        }

        // ---------- inputs ----------
        musical.clear();
        let active = sync.active();
        let mut feed = |o: SourceObservation, sync: &mut SyncEngine| {
            if Some(o.source) == active {
                let a = (o.observed_at_ns - o.beat_time_ns) as f64 / 1e6;
                src_lat = Some(src_lat.map_or(a, |p| p * 0.9 + a * 0.1));
            }
            sync.observe(o, now);
        };
        while let Ok(m) = rx.try_recv() {
            match m {
                CoreMsg::Obs(o) => feed(o, &mut sync),
                CoreMsg::Event(e) => musical.push(e.event),
                CoreMsg::DjLink(r) => {
                    if let Some(o) = dj.handle(r.recv_ns, Some(r.src.ip()), &r.packet) {
                        feed(o, &mut sync);
                    }
                }
                CoreMsg::Midi(t, b) => {
                    if let Some(o) = midi_clk.handle(&b, t) {
                        feed(o, &mut sync);
                    }
                    if let Some(tc) = mtc.handle(&b, t) {
                        midi_view.timecode = Some(tc);
                    }
                }
                #[cfg(feature = "tcnet")]
                CoreMsg::Tcnet(u) => match u {
                    sc_showkontrol::live::TcnetUpdate::Observation(o) => feed(o, &mut sync),
                    sc_showkontrol::live::TcnetUpdate::Event(e) => musical.push(e),
                    sc_showkontrol::live::TcnetUpdate::Nodes { count, attached } => {
                        sk_view.nodes = count;
                        sk_view.attached = attached;
                    }
                },
            }
        }
        dj.tick(now);
        timed.clear();
        dj.drain_events(&mut timed);
        sync.tick(now);
        sync.drain_events(&mut timed);
        for e in &timed {
            if let MusicalEvent::SourceChanged { from, to } = &e.event {
                let lbl = |s: &Option<SourceKind>| s.map(|k| k.label()).unwrap_or("none");
                log.info("sync", format!("active source {} → {}", lbl(from), lbl(to)));
            }
            musical.push(e.event.clone());
        }
        clock_events.clear();
        sync.drain_clock_events(&mut clock_events);
        for e in &clock_events {
            log.info("clock", format!("{e:?}"));
        }
        let snap = sync.snapshot(now);
        *shared.snapshot.lock() = snap;

        // ---------- triggers & generators ----------
        triggers.tick(&snap, &musical, now, &mut sched);
        if let Some(g) = midi_gen.as_mut() {
            g.tick(&snap, now, &mut sched);
        }
        if let Some(g) = state_gen.as_mut() {
            g.tick(&snap, now, &mut sched);
        }
        if let Some(g) = dmx_gen.as_mut() {
            g.tick(&snap, now, &mut sched);
        }
        for s in sched.drain(..) {
            outputs.send(&s.output, s.due_ns, s.msg);
        }
        let work = (sc_time::now_ns() - now) as f64 / 1e3;
        work_sum += work;
        metrics.work_max_us = metrics.work_max_us.max(work);

        // ---------- watchdog + status (30 Hz) ----------
        if now - last_status > 33_000_000 {
            last_status = now;
            let audio = shared.audio.lock().clone();
            if audio.running != audio_running_prev && !matches!(cfg.audio, AudioSource::Off) {
                if !audio.running {
                    log.warn("watchdog", "audio input stopped");
                }
                audio_running_prev = audio.running;
            }
            metrics.wake_late_mean_us = late_sum / metrics.ticks as f64;
            metrics.work_mean_us = work_sum / metrics.ticks as f64;
            metrics.source_latency_ms = src_lat;
            metrics.uptime_s = (now - t_start) as f64 / 1e9;
            midi_view.bpm = midi_clk.bpm;
            midi_view.jitter_us = midi_clk.jitter_us;
            let djv = match &djlink {
                Some(l) => DjLinkView {
                    enabled: true,
                    bound_ports: l.bound.to_vec(),
                    errors: l.errors.clone(),
                    packets: l.stats.packets.load(Ordering::Relaxed),
                    rejected: l.stats.rejected.load(Ordering::Relaxed),
                    players: dj.players.values().cloned().collect(),
                    master: dj.master,
                },
                None => DjLinkView::default(),
            };
            let st = EngineStatus {
                schema: crate::config::CONFIG_SCHEMA,
                clock: snap,
                active_source: sync.active(),
                sources: sync.health(now),
                audio,
                djlink: djv,
                showkontrol: sk_view.clone(),
                midi_in: midi_view.clone(),
                outputs: outputs.status(),
                recent_triggers: triggers
                    .log
                    .entries
                    .iter()
                    .rev()
                    .take(50)
                    .cloned()
                    .collect(),
                triggers_fired: triggers.log.total,
                metrics: metrics.clone(),
                log_seq: log.last_seq(),
            };
            *shared.status.lock() = Some(st);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_command(
    c: Command,
    now: MonoNs,
    sync: &mut SyncEngine,
    triggers: &mut TriggerEngine,
    tap: &mut TapTempo,
    dj: &mut DjLinkState,
    outputs: &OutputManager,
    analysis: Option<&Sender<AnalysisCmd>>,
    log: &LogBuffer,
    sched: &mut Vec<Scheduled>,
    cfg: &mut EngineConfig,
) {
    let to_an = |a: AnalysisCmd| {
        if let Some(tx) = analysis {
            let _ = tx.send(a);
        }
    };
    match c {
        Command::Tap => {
            if let Some(bpm) = tap.tap(now) {
                sync.set_manual_bpm(Some(bpm), now);
                if sync.active() == Some(SourceKind::Manual) || sync.active().is_none() {
                    sync.clock_mut().align_beat(now);
                }
                log.info("manual", format!("tap tempo {bpm:.2} BPM"));
            }
        }
        Command::SetManualBpm(b) => {
            sync.set_manual_bpm(b, now);
            to_an(AnalysisCmd::SetManualBpm(b));
            log.info("manual", format!("manual BPM {b:?}"));
        }
        Command::BeatNow => {
            sync.clock_mut().align_beat(now);
            to_an(AnalysisCmd::AlignBeatAt(now));
        }
        Command::DownbeatNow => {
            sync.clock_mut().align_downbeat(now);
            to_an(AnalysisCmd::DownbeatAt(now));
            log.info("manual", "downbeat set");
        }
        Command::ReleaseDownbeat => to_an(AnalysisCmd::ReleaseDownbeat),
        Command::NudgeMs(ms) => {
            sync.clock_mut().nudge_ms(now, ms);
            to_an(AnalysisCmd::NudgeMs(ms));
        }
        Command::HalveTempo => to_an(AnalysisCmd::ScaleTempo(0.5)),
        Command::DoubleTempo => to_an(AnalysisCmd::ScaleTempo(2.0)),
        Command::ResetAnalysis => to_an(AnalysisCmd::Reset),
        Command::SetArbitration(m) => {
            cfg.sync.mode = m;
            let mut sc = sync.config().clone();
            sc.mode = m;
            sync.set_config(sc);
            log.info("sync", format!("arbitration {m:?}"));
        }
        Command::SetSourceEnabled { source, enabled } => {
            let mut sc = sync.config().clone();
            sc.sources.entry(source).or_default().enabled = enabled;
            sync.set_config(sc.clone());
            cfg.sync = sc;
            log.info(
                "sync",
                format!(
                    "{} {}",
                    source.label(),
                    if enabled { "enabled" } else { "disabled" }
                ),
            );
        }
        Command::SetDjLinkMaster(m) => dj.set_mode(m, now),
        Command::Arm { output, armed } => {
            outputs.arm(&output, armed);
            log.warn(
                "output",
                format!(
                    "output '{output}' {}",
                    if armed { "ARMED" } else { "disarmed" }
                ),
            );
        }
        Command::ArmAll(armed) => {
            outputs.arm("*", armed);
            log.warn(
                "output",
                format!("all outputs {}", if armed { "ARMED" } else { "disarmed" }),
            );
        }
        Command::SetRules(r) => {
            log.info("triggers", format!("{} rules loaded", r.len()));
            cfg.rules = r.clone();
            triggers.set_rules(r);
        }
        Command::TestRule(id) => {
            let s = sync.snapshot(now);
            if !triggers.fire_now(&id, &s, now, sched) {
                log.warn("triggers", format!("unknown rule '{id}'"));
            }
        }
        Command::ClockStop => sync.clock_mut().stop(now),
        Command::ClockResume => sync.clock_mut().resume(now),
    }
}
