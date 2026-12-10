//! Hardware controllers (APC40 mkII, APC mini mk2, Launchpad X, Launch
//! Control XL, generic): MIDI I/O, reconnect, LED refresh, learn.
//!
//! Runs inside the core loop: incoming bytes arrive through a channel (MIDI
//! callback thread), LED messages leave through one writer thread per
//! controller, so a slow USB/SysEx write can never stall the clock.

use crate::engine::Command;
use crate::logbuf::LogBuffer;
use crossbeam_channel::{Receiver, Sender, unbounded};
use sc_control::{
    ControlCommand, ControlEngine, ControlEvent, ControllerSetup, Effect, FeedbackState,
};
use sc_events::Scheduled;
use sc_types::{ClockSnapshot, MonoNs};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};

/// Status of one controller for the UI.
#[derive(Debug, Clone, Serialize, Default)]
pub struct ControllerView {
    pub id: String,
    pub input_connected: bool,
    pub output_connected: bool,
    pub error: Option<String>,
    /// Waiting for a control to be touched (learn), with the control id.
    pub learning: Option<Option<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LearnedView {
    pub controller: String,
    pub control: Option<String>,
    pub input: sc_control::profiles::MidiIn,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ControllersStatus {
    pub controllers: Vec<ControllerView>,
    /// Last messages received (newest first) – shows which button was touched.
    pub recent: Vec<ControlEvent>,
    /// Result of the last learn.
    pub learned: Option<LearnedView>,
}

#[derive(Default)]
struct Io {
    #[cfg(feature = "midi")]
    input: Option<midir::MidiInputConnection<()>>,
    out: Option<Sender<Vec<u8>>>,
    error: Option<String>,
    fresh: bool,
}

pub struct ControllerHub {
    engine: ControlEngine,
    setups: Vec<ControllerSetup>,
    io: HashMap<String, Io>,
    #[cfg_attr(not(feature = "midi"), allow(dead_code))]
    tx: Sender<(String, Vec<u8>)>,
    rx: Receiver<(String, Vec<u8>)>,
    last_try: MonoNs,
    last_led: MonoNs,
    recent: VecDeque<ControlEvent>,
    learned: Option<LearnedView>,
    effects: Vec<Effect>,
    events: Vec<ControlEvent>,
    leds: Vec<(String, Vec<u8>)>,
    /// What each controller with a screen shows (Launch Control 3 / XL 3).
    screens: HashMap<String, sc_control::display::Screen>,
}

impl ControllerHub {
    pub fn new(setups: Vec<ControllerSetup>) -> Self {
        let (tx, rx) = unbounded();
        Self {
            engine: ControlEngine::new(setups.clone()),
            setups,
            io: HashMap::new(),
            tx,
            rx,
            last_try: i64::MIN / 2,
            last_led: 0,
            recent: VecDeque::new(),
            learned: None,
            effects: Vec::new(),
            events: Vec::new(),
            leds: Vec::new(),
            screens: HashMap::new(),
        }
    }

    /// Replace the configuration. Ports that changed are reopened.
    pub fn set(&mut self, setups: Vec<ControllerSetup>, log: &LogBuffer) {
        let drop: Vec<String> = self
            .setups
            .iter()
            .filter(|old| {
                !setups.iter().any(|n| {
                    n.id == old.id
                        && n.in_port == old.in_port
                        && n.out_port == old.out_port
                        && n.profile == old.profile
                        && n.enabled
                })
            })
            .map(|o| o.id.clone())
            .collect();
        for id in drop {
            self.close(&id, log);
        }
        self.engine.set(setups.clone());
        self.setups = setups;
        self.last_try = i64::MIN / 2;
        for io in self.io.values_mut() {
            io.fresh = true; // repaint all LEDs
        }
    }

    pub fn setups(&self) -> &[ControllerSetup] {
        &self.setups
    }

    fn close(&mut self, id: &str, log: &LogBuffer) {
        self.screens.remove(id);
        if let Some(io) = self.io.remove(id) {
            if let (Some(out), Some(s)) = (&io.out, self.setups.iter().find(|s| s.id == id)) {
                let mut off = Vec::new();
                self.engine.all_off(id, &mut off);
                off.extend(sc_control::led::exit_messages(&s.profile));
                for m in off {
                    let _ = out.send(m);
                }
            }
            log.info("controller", format!("{id}: disconnected"));
        }
    }

    pub fn shutdown(&mut self, log: &LogBuffer) {
        let ids: Vec<String> = self.io.keys().cloned().collect();
        for id in ids {
            self.close(&id, log);
        }
    }

    pub fn learn(&mut self, controller: &str, control: Option<String>) -> bool {
        self.learned = None;
        self.engine.learn(controller, control)
    }

    pub fn cancel_learn(&mut self) {
        self.engine.cancel_learn();
    }

    pub fn identify(&mut self, controller: &str, control: &str, now: MonoNs) -> bool {
        self.engine.identify(controller, control, now)
    }

    /// Learned inputs to persist into the configuration.
    pub fn learned_inputs(
        &self,
        controller: &str,
    ) -> Option<std::collections::BTreeMap<String, sc_control::profiles::MidiIn>> {
        self.engine.learned(controller)
    }

    /// One core tick: connect, handle input, refresh LEDs (30 Hz).
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        now: MonoNs,
        snap: &ClockSnapshot,
        fb: &FeedbackState,
        sched: &mut Vec<Scheduled>,
        cmd: &Sender<Command>,
        log: &LogBuffer,
        learned_cfg: &mut Vec<(
            String,
            std::collections::BTreeMap<String, sc_control::profiles::MidiIn>,
        )>,
    ) {
        if self.setups.is_empty() {
            return;
        }
        if now - self.last_try > 2_000_000_000 {
            self.last_try = now;
            self.connect(log);
        }
        while let Ok((id, bytes)) = self.rx.try_recv() {
            self.engine
                .handle(&id, &bytes, snap, now, &mut self.effects, &mut self.events);
        }
        for e in self.events.drain(..) {
            if self.recent.len() >= 20 {
                self.recent.pop_back();
            }
            self.recent.push_front(e);
        }
        for e in self.effects.drain(..) {
            match e {
                Effect::Send(s) => sched.push(s),
                Effect::Command(c) => {
                    if let Some(c) = map_command(c) {
                        let _ = cmd.send(c);
                    }
                }
                Effect::Learned {
                    controller,
                    control,
                    input,
                } => {
                    log.info(
                        "controller",
                        format!(
                            "{controller}: learned {input:?}{}",
                            control
                                .as_ref()
                                .map(|c| format!(" for {c}"))
                                .unwrap_or_default()
                        ),
                    );
                    if control.is_some()
                        && let Some(l) = self.engine.learned(&controller)
                    {
                        if let Some(s) = self.setups.iter_mut().find(|s| s.id == controller) {
                            s.learned = l.clone();
                        }
                        learned_cfg.push((controller.clone(), l));
                    }
                    self.learned = Some(LearnedView {
                        controller,
                        control,
                        input,
                    });
                }
            }
        }
        if now - self.last_led > 33_000_000 {
            self.last_led = now;
            let force = self.io.values().any(|i| i.fresh);
            self.engine.leds(fb, now, force, &mut self.leds);
            for (id, m) in self.leds.drain(..) {
                if let Some(out) = self.io.get(&id).and_then(|i| i.out.as_ref()) {
                    let _ = out.send(m);
                }
            }
            // The screen: tempo, source, bar.beat and sync state, only what
            // changed (a reconnected device gets everything again).
            let lines = sc_control::display::clock_lines(snap);
            for st in self.setups.iter().filter(|s| s.enabled) {
                let Some(dev) = sc_control::display::device(&st.profile) else {
                    continue;
                };
                let Some(io) = self.io.get(&st.id) else {
                    continue;
                };
                let Some(out) = io.out.as_ref() else {
                    continue;
                };
                let screen = self.screens.entry(st.id.clone()).or_default();
                if io.fresh {
                    screen.reset();
                }
                let mut msgs = Vec::new();
                screen.update(dev, &lines, &mut msgs);
                for m in msgs {
                    let _ = out.send(m);
                }
            }
            for io in self.io.values_mut() {
                io.fresh = false;
            }
        }
    }

    #[cfg(feature = "midi")]
    fn connect(&mut self, log: &LogBuffer) {
        for s in self.setups.clone() {
            if !s.enabled {
                continue;
            }
            let io = self.io.entry(s.id.clone()).or_default();
            if io.input.is_none() && !s.in_port.is_empty() {
                let (tx, id) = (self.tx.clone(), s.id.clone());
                match open_input(&s.in_port, move |b| {
                    let _ = tx.send((id.clone(), b.to_vec()));
                }) {
                    Ok(c) => {
                        io.input = Some(c);
                        io.error = None;
                        log.info(
                            "controller",
                            format!("{}: input '{}' connected", s.id, s.in_port),
                        );
                    }
                    Err(e) => {
                        if io.error.as_deref() != Some(&e) {
                            log.warn("controller", format!("{}: {e}", s.id));
                        }
                        io.error = Some(e);
                    }
                }
            }
            if io.out.is_none() {
                let port = if s.out_port.is_empty() {
                    s.in_port.clone()
                } else {
                    s.out_port.clone()
                };
                match sc_output::midi::open(&port, false) {
                    Ok(mut conn) => {
                        let (tx, rx) = unbounded::<Vec<u8>>();
                        let name = format!("sc-ctl-{}", s.id);
                        let _ = std::thread::Builder::new().name(name).spawn(move || {
                            while let Ok(m) = rx.recv() {
                                if conn.send(&m).is_err() {
                                    break;
                                }
                            }
                        });
                        for m in sc_control::led::init_messages(&s.profile) {
                            let _ = tx.send(m);
                        }
                        io.out = Some(tx);
                        io.fresh = true;
                        log.info(
                            "controller",
                            format!("{}: LED output '{port}' connected", s.id),
                        );
                    }
                    Err(e) => {
                        if io.error.is_none() {
                            io.error = Some(e);
                        }
                    }
                }
            }
        }
    }

    #[cfg(not(feature = "midi"))]
    fn connect(&mut self, _log: &LogBuffer) {
        for s in &self.setups {
            self.io.entry(s.id.clone()).or_default().error =
                Some("built without MIDI support".into());
        }
    }

    pub fn status(&self) -> ControllersStatus {
        let learning: HashMap<String, Option<String>> =
            self.engine.learning().into_iter().collect();
        ControllersStatus {
            controllers: self
                .setups
                .iter()
                .map(|s| {
                    let io = self.io.get(&s.id);
                    ControllerView {
                        id: s.id.clone(),
                        #[cfg(feature = "midi")]
                        input_connected: io.is_some_and(|i| i.input.is_some()),
                        #[cfg(not(feature = "midi"))]
                        input_connected: false,
                        output_connected: io.is_some_and(|i| i.out.is_some()),
                        error: io.and_then(|i| i.error.clone()),
                        learning: learning.get(&s.id).cloned(),
                    }
                })
                .collect(),
            recent: self.recent.iter().cloned().collect(),
            learned: self.learned.clone(),
        }
    }
}

#[cfg(feature = "midi")]
fn open_input(
    port: &str,
    mut f: impl FnMut(&[u8]) + Send + 'static,
) -> Result<midir::MidiInputConnection<()>, String> {
    use midir::{Ignore, MidiInput};
    let mut m = MidiInput::new("SYNC CORE controller").map_err(|e| e.to_string())?;
    m.ignore(Ignore::TimeAndActiveSense);
    let want = port.to_lowercase();
    let p = m
        .ports()
        .into_iter()
        .find(|p| {
            m.port_name(p)
                .map(|n| n.to_lowercase().contains(&want))
                .unwrap_or(false)
        })
        .ok_or_else(|| format!("MIDI input '{port}' not found"))?;
    m.connect(&p, "sync-core-controller", move |_, b, _| f(b), ())
        .map_err(|e| e.to_string())
}

/// Controller command → engine command.
pub fn map_command(c: ControlCommand) -> Option<Command> {
    use sc_seq::{Launch, SeqCommand};
    Some(match c {
        ControlCommand::Tap => Command::Tap,
        ControlCommand::BeatNow => Command::BeatNow,
        ControlCommand::DownbeatNow => Command::DownbeatNow,
        ControlCommand::HalveTempo => Command::HalveTempo,
        ControlCommand::DoubleTempo => Command::DoubleTempo,
        ControlCommand::NudgeMs { ms } => Command::NudgeMs(ms),
        ControlCommand::ArmAll => Command::ArmAll(true),
        ControlCommand::DisarmAll => Command::ArmAll(false),
        ControlCommand::ToggleArmAll => Command::ToggleArmAll,
        ControlCommand::ClockStop => Command::ClockStop,
        ControlCommand::ClockResume => Command::ClockResume,
        ControlCommand::TestRule { id } => Command::TestRule(id),
        ControlCommand::SeqStart { id } => Command::Seq(SeqCommand::Start {
            id,
            launch: Launch::Bar,
        }),
        ControlCommand::SeqStop { id } => Command::Seq(SeqCommand::Stop { id }),
        ControlCommand::SeqToggle { id } => Command::SeqToggle(id),
        ControlCommand::SeqJump { id, pattern } => Command::Seq(SeqCommand::Jump {
            id,
            pattern,
            launch: Launch::PatternEnd,
        }),
        ControlCommand::SeqStopAll => Command::Seq(SeqCommand::StopAll),
    })
}
