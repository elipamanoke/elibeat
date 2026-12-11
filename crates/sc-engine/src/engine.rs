//! Engine lifecycle, core loop and command handling.

use crate::analysis::{self, AnalysisCmd, AnalysisCtx, AudioView};
use crate::config::{AudioSource, EngineConfig};
use crate::logbuf::LogBuffer;
use crate::midi_in::{MidiClockDecoder, MtcDecoder};
use crate::status::*;
use crate::tracks::{FetchRequest, Fetched, SharedLibrary, TrackKey, TrackService, enrich};
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use parking_lot::Mutex;
use sc_clock::TapTempo;
use sc_djlink::{DjLinkListener, DjLinkState, MasterMode};
use sc_events::{
    DmxBeatChannels, MidiClockGen, Scheduled, StageGenerator, StageOutputs, StateStream,
    TriggerEngine, TriggerEngineConfig, TriggerRule,
};
use sc_output::{OutMsg, OutputManager};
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
    Track(Box<Fetched>),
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
    /// Replace the show (cues, phrase and track triggers).
    SetShow(sc_show::Show),
    /// The library changed (after an import): re-merge loaded tracks.
    LibraryChanged,
    /// Fetch the metadata of all loaded tracks again.
    RefreshTracks,
    /// Replace the step sequencers (running ones keep running).
    SetSequencers(Vec<sc_seq::Sequencer>),
    /// Start / stop / jump a sequencer.
    Seq(sc_seq::SeqCommand),
    /// Start the sequencer if stopped, stop it if running.
    SeqToggle(String),
    /// Arm all outputs if none is armed, otherwise disarm all.
    ToggleArmAll,
    /// Ableton Link settings (enable/disable live, no engine restart).
    SetLink(crate::link::LinkSettings),
    /// Replace the hardware controller mappings.
    SetControllers(Vec<sc_control::ControllerSetup>),
    /// Report the next message of a controller (and store it for `control`).
    ControllerLearn {
        controller: String,
        control: Option<String>,
    },
    ControllerCancelLearn,
    /// Light one control white for a second.
    ControllerIdentify {
        controller: String,
        control: String,
    },
    /// Replace the stage show (rig, patterns, looks, cues, outputs).
    SetStage(Box<crate::config::StageSettings>),
    /// Call a stage cue; it takes over at the moment the cue names.
    StageGo(String),
    /// Hold the energy at a fader value, or hand it back to the analyser.
    StageEnergy(Option<f32>),
}

struct Shared {
    snapshot: Mutex<ClockSnapshot>,
    status: Mutex<Option<EngineStatus>>,
    audio: Arc<Mutex<AudioView>>,
    /// Track data currently loaded per player.
    tracks: Mutex<std::collections::BTreeMap<u8, Arc<sc_track::TrackData>>>,
    library: SharedLibrary,
}

pub struct Engine {
    cfg: EngineConfig,
    cmd_tx: Sender<Command>,
    core: Option<JoinHandle<()>>,
    analysis_tx: Option<Sender<AnalysisCmd>>,
    analysis: Option<JoinHandle<()>>,
    shared: Arc<Shared>,
    pub log: Arc<LogBuffer>,
    /// Sent and received messages for the monitor view.
    pub monitor: Arc<crate::monitor::Monitor>,
    _djlink: Option<Arc<DjLinkListener>>,
    #[cfg(feature = "tcnet")]
    _tcnet: Option<sc_showkontrol::live::ShowKontrolListener>,
    #[cfg(feature = "midi")]
    _midi_in: Option<midir::MidiInputConnection<()>>,
}

impl Engine {
    pub fn start(cfg: EngineConfig) -> anyhow::Result<Self> {
        Self::start_with_monitor(cfg, Arc::new(crate::monitor::Monitor::new(2000)))
    }

    /// Like [`Engine::start`], recording into `monitor`. A monitor kept by the
    /// caller survives engine restarts, and with it a running OSC listener.
    pub fn start_with_monitor(
        cfg: EngineConfig,
        monitor: Arc<crate::monitor::Monitor>,
    ) -> anyhow::Result<Self> {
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
            tracks: Mutex::new(Default::default()),
            library: Arc::new(parking_lot::RwLock::new(sc_rekordbox::Library::default())),
        });
        if let Some(p) = &cfg.library_path {
            if p.exists() {
                match sc_rekordbox::Library::load(p) {
                    Ok(l) => {
                        log.info(
                            "library",
                            format!("{} tracks loaded from {}", l.len(), p.display()),
                        );
                        *shared.library.write() = l;
                    }
                    Err(e) => log.error("library", format!("{}: {e}", p.display())),
                }
            } else {
                log.info("library", format!("{} does not exist yet", p.display()));
            }
        }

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

        // ---- track metadata (dbserver) ----
        let track_service = if cfg.djlink.enabled && cfg.metadata.enabled {
            if !cfg.djlink.announce {
                log.warn(
                    "tracks",
                    "track metadata and show cues need DJ Link announce mode (status packets)",
                );
            }
            let ctx = core_tx.clone();
            Some(TrackService::start(cfg.metadata.query_port, move |f| {
                ctx.send(CoreMsg::Track(Box::new(f))).is_ok()
            }))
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
            track_service,
            cfg: cfg.clone(),
            rx: core_rx,
            cmd: cmd_rx,
            shared: shared.clone(),
            log: log.clone(),
            outputs,
            analysis_tx: analysis_tx.clone(),
            djlink: djlink.clone(),
            midi_view,
            monitor: monitor.clone(),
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
            monitor,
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

    /// Full data of the track loaded on `player` (beat grid, cues, phrases,
    /// waveform), if known.
    pub fn track(&self, player: u8) -> Option<Arc<sc_track::TrackData>> {
        self.shared.tracks.lock().get(&player).cloned()
    }

    /// Import a rekordbox USB/SD export (medium root or export.pdb) into the
    /// library, save it (if `library_path` is configured) and re-merge the
    /// loaded tracks. Blocking file I/O: call from a UI worker thread.
    pub fn import_library(
        &self,
        root: &std::path::Path,
    ) -> anyhow::Result<sc_rekordbox::ImportReport> {
        let (tracks, rep) = sc_rekordbox::import_export(root)?;
        let (added, updated) = {
            let mut lib = self.shared.library.write();
            let r = lib.merge(tracks);
            if let Some(p) = &self.cfg.library_path {
                lib.save(p)?;
            }
            r
        };
        self.log.info(
            "library",
            format!(
                "imported {}: {} tracks ({added} new, {updated} updated), {} with phrases, {} without analysis files",
                rep.export.display(),
                rep.tracks,
                rep.with_phrases,
                rep.missing_analysis
            ),
        );
        for w in rep.warnings.iter().take(20) {
            self.log.warn("library", w.clone());
        }
        self.command(Command::LibraryChanged);
        Ok(rep)
    }

    /// Replace the show live (no restart). Validates outputs; the caller
    /// persists the configuration.
    pub fn set_show(&mut self, show: sc_show::Show) -> anyhow::Result<()> {
        show.validate().map_err(|e| anyhow::anyhow!(e))?;
        for o in show.outputs() {
            if !self.cfg.outputs.iter().any(|x| x.id == o) {
                anyhow::bail!("show targets unknown output '{o}'");
            }
        }
        self.cfg.show = show.clone();
        self.command(Command::SetShow(show));
        Ok(())
    }

    /// Replace the step sequencers live. Validates them and their outputs;
    /// the caller persists the configuration.
    pub fn set_sequencers(&mut self, seqs: Vec<sc_seq::Sequencer>) -> anyhow::Result<()> {
        sc_seq::validate_all(&seqs).map_err(|e| anyhow::anyhow!(e))?;
        for s in &seqs {
            for o in s.outputs() {
                if !self.cfg.outputs.iter().any(|x| x.id == o) {
                    anyhow::bail!("sequencer '{}' targets unknown output '{o}'", s.id);
                }
            }
        }
        self.cfg.sequencers = seqs.clone();
        self.command(Command::SetSequencers(seqs));
        Ok(())
    }

    /// Replace the controller mappings live. Validates them and their outputs;
    /// the caller persists the configuration.
    pub fn set_controllers(
        &mut self,
        list: Vec<sc_control::ControllerSetup>,
    ) -> anyhow::Result<()> {
        sc_control::validate_all(&list).map_err(|e| anyhow::anyhow!(e))?;
        for c in &list {
            for o in c.outputs() {
                if !self.cfg.outputs.iter().any(|x| x.id == o) {
                    anyhow::bail!("controller '{}' targets unknown output '{o}'", c.id);
                }
            }
        }
        self.cfg.controllers = list.clone();
        self.command(Command::SetControllers(list));
        Ok(())
    }

    /// Change the Ableton Link settings live.
    pub fn set_link(&mut self, s: crate::link::LinkSettings) -> anyhow::Result<()> {
        s.validate().map_err(|e| anyhow::anyhow!(e))?;
        self.cfg.link = s.clone();
        self.command(Command::SetLink(s));
        Ok(())
    }

    /// Replace the stage show live (no restart). Every output it names must
    /// exist; the caller persists the configuration.
    pub fn set_stage(&mut self, stage: crate::config::StageSettings) -> anyhow::Result<()> {
        for o in stage.outputs() {
            if !self.cfg.outputs.iter().any(|x| x.id == o) {
                anyhow::bail!("stage show targets unknown output '{o}'");
            }
        }
        self.cfg.stage = stage.clone();
        self.command(Command::SetStage(Box::new(stage)));
        Ok(())
    }

    /// Search the library (title/artist substring) – for the show editor.
    pub fn library_search(&self, q: &str, limit: usize) -> Vec<sc_track::TrackMeta> {
        let q = q.to_lowercase();
        self.shared
            .library
            .read()
            .tracks
            .iter()
            .filter(|t| {
                q.is_empty()
                    || t.meta.title.to_lowercase().contains(&q)
                    || t.meta.artist.to_lowercase().contains(&q)
            })
            .take(limit)
            .map(|t| t.meta.clone())
            .collect()
    }

    /// Library entry by signature (for editing cues of a track that is not loaded).
    pub fn library_track(&self, signature: &str) -> Option<sc_track::TrackData> {
        self.shared
            .library
            .read()
            .find_signature(signature)
            .cloned()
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
    track_service: Option<TrackService>,
    cfg: EngineConfig,
    rx: Receiver<CoreMsg>,
    cmd: Receiver<Command>,
    shared: Arc<Shared>,
    log: Arc<LogBuffer>,
    outputs: OutputManager,
    analysis_tx: Option<Sender<AnalysisCmd>>,
    djlink: Option<Arc<DjLinkListener>>,
    midi_view: MidiInView,
    monitor: Arc<crate::monitor::Monitor>,
}

fn core_loop(ctx: CoreCtx) {
    sc_time::set_timing_thread();
    let CoreCtx {
        track_service,
        mut cfg,
        rx,
        cmd,
        shared,
        log,
        outputs,
        analysis_tx,
        djlink,
        mut midi_view,
        monitor,
    } = ctx;
    // Last message per rule / sequencer lane (DMX frames left out), for the
    // "last sent" view. Keys are rule ids, so the map stays as small as the
    // configuration.
    let mut last_sent: std::collections::HashMap<String, (String, MonoNs, OutMsg, bool)> =
        std::collections::HashMap::new();
    // Commands produced inside the core (controller buttons). A separate channel:
    // holding a clone of the public command sender here would keep that channel
    // alive forever, and the core exits only when it disconnects.
    let (cmd_tx, ctl_cmd_rx) = unbounded::<Command>();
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
    let mut stage_gen = build_stage(&cfg.stage, &cfg.outputs);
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

    let mut seqs = sc_seq::SeqEngine::new(
        cfg.sequencers.clone(),
        (cfg.trigger_lookahead_ms * 1e6) as MonoNs,
    );
    let mut seq_fired: Vec<sc_seq::SeqFired> = Vec::new();
    let mut ctl = crate::controllers::ControllerHub::new(cfg.controllers.clone());
    let mut link = crate::link::LinkHub::new(cfg.link.clone());
    let mut link_obs: Vec<SourceObservation> = Vec::new();
    let mut ctl_fb = sc_control::FeedbackState::default();
    let mut ctl_fb_at: MonoNs = 0;
    let mut ctl_learned = Vec::new();
    let mut show = sc_show::ShowEngine::new(cfg.show.clone());
    let mut show_fired: Vec<sc_show::ShowFired> = Vec::new();
    let mut show_log: std::collections::VecDeque<sc_show::ShowFired> =
        std::collections::VecDeque::with_capacity(100);
    let mut show_total: u64 = 0;
    let mut slots: std::collections::BTreeMap<u8, PlayerSlot> = Default::default();
    let mut tracks_dirty = false;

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
            match ctl_cmd_rx.try_recv().or_else(|_| cmd.try_recv()) {
                Ok(Command::SetSequencers(list)) => {
                    if let Err(e) = sc_seq::validate_all(&list) {
                        log.error("sequencer", e);
                        continue;
                    }
                    log.info("sequencer", format!("{} sequencer(s) loaded", list.len()));
                    seqs.set(list.clone());
                    cfg.sequencers = list;
                }
                Ok(Command::SeqToggle(id)) => {
                    let snap = sync.snapshot(now);
                    let running = seqs
                        .status(&snap, now)
                        .iter()
                        .any(|s| s.id == id && s.running);
                    let c = if running {
                        sc_seq::SeqCommand::Stop { id }
                    } else {
                        sc_seq::SeqCommand::Start {
                            id,
                            launch: sc_seq::Launch::Bar,
                        }
                    };
                    seqs.command(&c, &snap, now);
                }
                Ok(Command::SetLink(s)) => {
                    log.info(
                        "link",
                        format!(
                            "Ableton Link {}",
                            if s.enabled { "Enabled" } else { "Disabled" }
                        ),
                    );
                    link.set(s.clone());
                    cfg.link = s;
                }
                Ok(Command::SetControllers(list)) => {
                    if let Err(e) = sc_control::validate_all(&list) {
                        log.error("controller", e);
                        continue;
                    }
                    log.info(
                        "controller",
                        format!("{} controller(s) configured", list.len()),
                    );
                    ctl.set(list.clone(), &log);
                    cfg.controllers = list;
                }
                Ok(Command::ControllerLearn {
                    controller,
                    control,
                }) => {
                    if !ctl.learn(&controller, control) {
                        log.warn("controller", format!("unknown controller '{controller}'"));
                    }
                }
                Ok(Command::ControllerCancelLearn) => ctl.cancel_learn(),
                Ok(Command::ControllerIdentify {
                    controller,
                    control,
                }) => {
                    ctl.identify(&controller, &control, now);
                }
                Ok(Command::ToggleArmAll) => {
                    let any = cfg.outputs.iter().any(|o| outputs.is_armed(&o.id));
                    handle_command(
                        Command::ArmAll(!any),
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
                    );
                }
                Ok(Command::Seq(c)) => {
                    let snap = sync.snapshot(now);
                    if !seqs.command(&c, &snap, now) {
                        log.warn("sequencer", format!("command not applied: {c:?}"));
                    }
                }
                Ok(Command::SetShow(sh)) => {
                    if let Err(e) = sh.validate() {
                        log.error("show", e);
                        continue;
                    }
                    let snap = sync.snapshot(now);
                    show.set_show(sh.clone(), &snap, now, &mut sched);
                    for p in slots.values_mut() {
                        p.last_input = None;
                    }
                    log.info(
                        "show",
                        format!(
                            "show loaded: {} cues, {} phrase triggers, {} track triggers",
                            sh.cues.len(),
                            sh.phrase_triggers.len(),
                            sh.track_triggers.len()
                        ),
                    );
                    cfg.show = sh;
                }
                Ok(Command::LibraryChanged) => {
                    let lib = shared.library.read();
                    for p in slots.values_mut() {
                        if let Some(raw) = &p.raw {
                            p.data = Some(Arc::new(enrich(raw.clone(), &lib)));
                            p.last_input = None;
                        }
                    }
                    tracks_dirty = true;
                }
                Ok(Command::SetStage(st)) => {
                    let st = *st;
                    // The outputs hold and refresh what the old show sent
                    // last; take it dark before the new one (or none) takes
                    // over, so a switched-off show leaves no lamp lit.
                    if let Some(g) = &stage_gen {
                        g.blackout(now, &mut sched);
                    }
                    stage_gen = build_stage(&st, &cfg.outputs);
                    log.info(
                        "stage",
                        format!(
                            "stage show {}: {} elements, {} patterns, {} looks, {} cues",
                            if st.enabled { "on" } else { "off" },
                            st.map.elements.len(),
                            st.show.patterns.len(),
                            st.show.looks.len(),
                            st.show.cue_list.cues.len()
                        ),
                    );
                    cfg.stage = st;
                }
                Ok(Command::StageGo(cue)) => {
                    let snap = sync.snapshot(now);
                    match stage_gen.as_mut().map(|g| g.go(&cue, &snap, now)) {
                        Some(true) => log.info("stage", format!("go {cue}")),
                        Some(false) => log.warn("stage", format!("no cue '{cue}'")),
                        None => log.warn("stage", "stage show is off"),
                    }
                }
                Ok(Command::StageEnergy(v)) => {
                    if let Some(g) = stage_gen.as_mut() {
                        g.energy_override = v.map(|x| x.clamp(0.0, 1.0));
                    }
                }
                Ok(Command::RefreshTracks) => {
                    for p in slots.values_mut() {
                        if p.key.is_some() {
                            p.state = "loading";
                            p.last_req_ns = 0;
                            p.attempts = 0;
                        }
                    }
                }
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
                    ctl.shutdown(&log);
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
                CoreMsg::Track(f) => {
                    for (dev, p) in slots.iter_mut() {
                        if p.key != Some(f.key) {
                            continue;
                        }
                        match &f.result {
                            Ok(d) => {
                                let merged = enrich(d.clone(), &shared.library.read());
                                log.info(
                                    "tracks",
                                    format!(
                                        "player {dev}: {} — {} ({} beats, {} cues, {} phrases, {}; {:.0} ms)",
                                        merged.meta.artist,
                                        merged.meta.title,
                                        merged.grid.as_ref().map_or(0, |g| g.len()),
                                        merged.cues.len(),
                                        merged.phrases.len(),
                                        merged.source,
                                        f.elapsed_ms
                                    ),
                                );
                                p.raw = Some(d.clone());
                                p.data = Some(Arc::new(merged));
                                p.state = "ok";
                                p.error = None;
                            }
                            Err(e) => {
                                if p.error.as_deref() != Some(e.as_str()) {
                                    log.warn("tracks", format!("player {dev}: {e}"));
                                }
                                p.state = "error";
                                p.error = Some(e.clone());
                            }
                        }
                        tracks_dirty = true;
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

        // ---------- Ableton Link (lead with this snapshot, observe for the next tick) ----------
        link.tick(now, &snap, &mut link_obs);
        for o in link_obs.drain(..) {
            sync.observe(o, now);
        }

        // ---------- triggers & generators ----------
        triggers.tick(&snap, &musical, now, &mut sched);
        seqs.tick(&snap, now, &mut sched, &mut seq_fired);
        seq_fired.clear();
        if now - ctl_fb_at > 30_000_000 && !cfg.controllers.is_empty() {
            ctl_fb_at = now;
            let pos = snap.beat_position + (now - snap.at_ns) as f64 * snap.bpm / 60e9;
            let bpb = snap.beats_per_bar.max(1) as i64;
            let origin = snap.beat_number - snap.beat_in_bar as i64;
            ctl_fb = sc_control::FeedbackState {
                beat_phase: pos.rem_euclid(1.0),
                beat_in_bar: (pos.floor() as i64 - origin).rem_euclid(bpb) as u8,
                running: snap.bpm > 1.0
                    && matches!(
                        snap.status,
                        sc_types::SyncStatus::Locked
                            | sc_types::SyncStatus::Freewheel
                            | sc_types::SyncStatus::Acquiring
                    ),
                any_armed: cfg.outputs.iter().any(|o| outputs.is_armed(&o.id)),
                seqs: seqs.status(&snap, now),
            };
        }
        ctl.tick(
            now,
            &snap,
            &ctl_fb,
            &mut sched,
            &cmd_tx,
            &log,
            &mut ctl_learned,
        );
        for (id, l) in ctl_learned.drain(..) {
            if let Some(c) = cfg.controllers.iter_mut().find(|c| c.id == id) {
                c.learned = l;
            }
        }
        if let Some(g) = stage_gen.as_mut() {
            g.tick(&snap, &musical, now, &mut sched);
        }

        // ---------- loaded tracks + show ----------
        let present: Vec<u8> = dj.players.keys().copied().collect();
        slots.retain(|dev, _| {
            let keep = dj.players.get(dev).is_some_and(|p| p.has_status);
            if !keep {
                show.remove_player(*dev, &snap, now, &mut sched);
                tracks_dirty = true;
            }
            keep
        });
        for (&dev, pl) in &dj.players {
            if !pl.has_status {
                continue;
            }
            let key = pl
                .track_id
                .filter(|_| pl.track_type == 1)
                .map(|id| TrackKey {
                    source_player: pl.track_device,
                    slot: pl.track_slot,
                    id,
                });
            let slot = slots.entry(dev).or_default();
            if slot.key != key {
                *slot = PlayerSlot {
                    key,
                    state: if key.is_some() { "loading" } else { "none" },
                    ..Default::default()
                };
                tracks_dirty = true;
            }
            if let (Some(k), Some(svc)) = (key, track_service.as_ref()) {
                let retry_ns = 5_000_000_000 * (1 << slot.attempts.min(4));
                let due = slot.last_req_ns == 0 || now - slot.last_req_ns > retry_ns;
                if slot.data.is_none() && slot.attempts < 6 && due {
                    match dj.players.get(&k.source_player).and_then(|p| p.ip) {
                        Some(ip) => {
                            svc.request(FetchRequest {
                                key: k,
                                ip,
                                present: present.clone(),
                            });
                            slot.last_req_ns = now;
                            slot.attempts += 1;
                        }
                        None if slot.state != "error" => {
                            slot.state = "error";
                            slot.error = Some(format!(
                                "media owner (device {}) not on the network",
                                k.source_player
                            ));
                        }
                        None => {}
                    }
                }
            }
            let input = sc_show::PlayerInput {
                player: dev,
                track: slot.data.clone(),
                beat: pl.track_beat,
                beat_at_ns: pl.track_beat_at_ns,
                playing: pl.playing,
                on_air: pl.on_air.unwrap_or(false),
                master: dj.master == Some(dev),
                bpm: pl.effective_bpm,
            };
            let fp = (
                slot.data.as_ref().map(|d| Arc::as_ptr(d) as usize),
                input.beat,
                input.playing,
                input.on_air,
                input.master,
            );
            if slot.last_input != Some(fp) {
                slot.last_input = Some(fp);
                show.update(&input, &snap, now, &mut sched);
            }
        }
        if tracks_dirty {
            tracks_dirty = false;
            let mut t = shared.tracks.lock();
            t.clear();
            for (&dev, p) in &slots {
                if let Some(d) = &p.data {
                    t.insert(dev, d.clone());
                }
            }
        }
        show.drain_fired(&mut show_fired);
        for f in show_fired.drain(..) {
            show_total += 1;
            if show_log.len() >= 100 {
                show_log.pop_front();
            }
            show_log.push_back(f);
        }
        if let Some(g) = midi_gen.as_mut() {
            g.tick(&snap, now, &mut sched);
        }
        if let Some(g) = state_gen.as_mut() {
            g.tick(&snap, now, &mut sched);
        }
        if let Some(g) = dmx_gen.as_mut() {
            g.tick(&snap, now, &mut sched);
        }
        let watched = monitor.watched(now);
        for s in sched.drain(..) {
            let keep = !matches!(s.msg, OutMsg::Dmx { .. } | OutMsg::DmxRuns { .. });
            if !watched && !keep {
                outputs.send(&s.output, s.due_ns, s.msg);
                continue;
            }
            let ok = outputs.send(&s.output, s.due_ns, s.msg.clone());
            if watched {
                monitor.record_out(&s.output, s.due_ns, &s.msg, &s.rule_id, ok);
            }
            if keep {
                last_sent.insert(s.rule_id, (s.output, s.due_ns, s.msg, ok));
            }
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
                last_sent: last_sent
                    .iter()
                    .map(|(rule, (output, due, msg, ok))| {
                        let (kind, address, args) = crate::monitor::describe(msg);
                        (
                            rule.clone(),
                            SentView {
                                output: output.clone(),
                                kind,
                                address,
                                args,
                                ok: *ok,
                                age_ms: (now as f64 - *due as f64) / 1e6,
                            },
                        )
                    })
                    .collect(),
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
                players: player_views(&dj, &slots, &show),
                show: ShowStatus {
                    cues: cfg.show.cues.len(),
                    phrase_triggers: cfg.show.phrase_triggers.len(),
                    track_triggers: cfg.show.track_triggers.len(),
                    fired_total: show_total,
                    recent: show_log.iter().rev().take(50).cloned().collect(),
                    library_tracks: shared.library.read().len(),
                    library_path: cfg.library_path.as_ref().map(|p| p.display().to_string()),
                },
                sequencers: seqs.status(&snap, now),
                controllers: ctl.status(),
                link: link.view(),
                stage: match &stage_gen {
                    Some(g) => StageStatus {
                        enabled: true,
                        cue: g.player.current().map(str::to_string),
                        pending: g.player.pending().map(|p| p.cue.clone()),
                        pending_at_beats: g.player.pending().map(|p| p.at_beats),
                        energy: g.energy_override.unwrap_or(g.energy.value()),
                        energy_override: g.energy_override.is_some(),
                        levels: g
                            .last_frame
                            .cells
                            .iter()
                            .map(|(k, c)| (k.clone(), c.level))
                            .collect(),
                    },
                    None => StageStatus::default(),
                },
            };
            *shared.status.lock() = Some(st);
        }
    }
}

/// The stage generator for these settings, or none while the show is off.
fn build_stage(
    st: &crate::config::StageSettings,
    outputs: &[sc_output::OutputConfig],
) -> Option<StageGenerator> {
    if !st.enabled {
        return None;
    }
    let targets = st.outputs();
    let latency_ms = outputs
        .iter()
        .filter(|o| targets.contains(&o.id.as_str()))
        .map(|o| o.latency_ms)
        .fold(0.0, f64::max);
    let mut g = StageGenerator::new(
        st.map.clone(),
        st.show.clone(),
        StageOutputs {
            dmx: st.dmx_outputs.clone(),
            slices: st.slice_output.clone().map(|o| (o, st.slice_osc.clone())),
            latency_ms,
        },
    );
    if let Some(r) = st.rate_hz {
        g.rate_hz = r;
    }
    Some(g)
}

/// (track data pointer, beat, playing, on air, master)
type InputFingerprint = (Option<usize>, Option<u32>, bool, bool, bool);

/// Per-player bookkeeping of the loaded track.
#[derive(Default)]
struct PlayerSlot {
    key: Option<TrackKey>,
    /// As fetched from the player (before library merge).
    raw: Option<sc_track::TrackData>,
    data: Option<Arc<sc_track::TrackData>>,
    state: &'static str,
    error: Option<String>,
    last_req_ns: MonoNs,
    attempts: u32,
    last_input: Option<InputFingerprint>,
}

fn player_views(
    dj: &DjLinkState,
    slots: &std::collections::BTreeMap<u8, PlayerSlot>,
    show: &sc_show::ShowEngine,
) -> Vec<PlayerTrackView> {
    let views = show.views();
    dj.players
        .values()
        .map(|pl| {
            let slot = slots.get(&pl.device);
            let d = slot.and_then(|s| s.data.as_deref());
            let beat = pl.track_beat;
            let grid = d.and_then(|d| d.grid.as_ref());
            PlayerTrackView {
                player: pl.device,
                name: pl.name.clone(),
                playing: pl.playing,
                master: dj.master == Some(pl.device),
                on_air: pl.on_air,
                bpm: pl.effective_bpm,
                pitch: pl.pitch,
                source_player: pl.track_device,
                slot: pl.track_slot,
                track_id: pl.track_id,
                metadata: if !pl.has_status {
                    "no_status"
                } else {
                    slot.map_or("none", |s| s.state)
                },
                error: slot.and_then(|s| s.error.clone()),
                title: d.map(|d| d.meta.title.clone()).unwrap_or_default(),
                artist: d.map(|d| d.meta.artist.clone()).unwrap_or_default(),
                key: d.map(|d| d.meta.key.clone()).unwrap_or_default(),
                duration_s: d.map_or(0, |d| d.meta.duration_s),
                tempo: d.map_or(0.0, |d| d.meta.tempo),
                signature: d.map(|d| d.meta.signature()),
                data_source: d.map(|d| d.source.clone()).unwrap_or_default(),
                track_beat: beat,
                bar: beat.and_then(|b| grid?.bar_of(b)),
                position_ms: beat.and_then(|b| grid?.time_ms(b)),
                phrase: beat.and_then(|b| Some(d?.phrase_at(b)?.kind.clone())),
                active_cues: views
                    .iter()
                    .find(|v| v.player == pl.device)
                    .map(|v| v.active_cues.clone())
                    .unwrap_or_default(),
                cues: d.map_or(0, |d| d.cues.len()),
                phrases: d.map_or(0, |d| d.phrases.len()),
                has_grid: grid.is_some(),
                has_waveform: d.is_some_and(|d| d.waveform.is_some()),
            }
        })
        .collect()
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
        // handled in the core loop
        // Handled in the core loop, which owns the show and the stage generator.
        Command::SetShow(_)
        | Command::LibraryChanged
        | Command::RefreshTracks
        | Command::SetSequencers(_)
        | Command::Seq(_)
        | Command::SeqToggle(_)
        | Command::ToggleArmAll
        | Command::SetControllers(_)
        | Command::SetLink(_)
        | Command::ControllerLearn { .. }
        | Command::ControllerCancelLearn
        | Command::ControllerIdentify { .. }
        | Command::SetStage(_)
        | Command::StageGo(_)
        | Command::StageEnergy(_) => {}
    }
}
