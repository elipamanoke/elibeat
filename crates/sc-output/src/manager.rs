//! Output workers with time-ordered scheduling, arming and statistics.

use crate::message::OutMsg;
use crate::stats::LatencyStats;
use crate::{artnet, osc, sacn};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use parking_lot::Mutex;
use sc_types::MonoNs;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OutputKind {
    Osc {
        host: String,
        port: u16,
    },
    Midi {
        port: String,
        #[serde(default)]
        virtual_port: bool,
    },
    ArtNet {
        host: String,
        universe: u16,
    },
    Sacn {
        universe: u16,
        #[serde(default)]
        unicast: Option<String>,
        #[serde(default = "default_prio")]
        priority: u8,
    },
}
fn default_prio() -> u8 {
    100
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputConfig {
    pub id: String,
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Latency of the receiving system to compensate, ms (messages are sent this much earlier).
    #[serde(default)]
    pub latency_ms: f64,
    /// Zero DMX universes when disarmed.
    #[serde(default = "yes")]
    pub zero_on_disarm: bool,
    pub kind: OutputKind,
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
pub struct OutputStatus {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub enabled: bool,
    pub armed: bool,
    pub connected: bool,
    pub error: Option<String>,
    pub sent: u64,
    pub dropped_disarmed: u64,
    pub dropped_late: u64,
    pub errors: u64,
    pub timing: LatencyStats,
}

#[derive(Default)]
struct Shared {
    armed: AtomicBool,
    connected: AtomicBool,
    sent: AtomicU64,
    dropped_disarmed: AtomicU64,
    dropped_late: AtomicU64,
    errors: AtomicU64,
    error: Mutex<Option<String>>,
    timing: Mutex<LatencyStats>,
}

enum Cmd {
    Send { due: MonoNs, seq: u64, msg: OutMsg },
    Disarm,
    Shutdown,
}

struct Worker {
    cfg: OutputConfig,
    tx: Sender<Cmd>,
    shared: Arc<Shared>,
    handle: Option<JoinHandle<()>>,
}

/// Owns all output workers.
pub struct OutputManager {
    workers: Vec<Worker>,
    seq: AtomicU64,
    /// Messages later than this are dropped instead of sent.
    pub max_late_ns: MonoNs,
}

impl Default for OutputManager {
    fn default() -> Self {
        Self {
            workers: Vec::new(),
            seq: AtomicU64::new(0),
            max_late_ns: 50_000_000,
        }
    }
}

impl OutputManager {
    pub fn new(configs: &[OutputConfig]) -> Self {
        let mut m = Self::default();
        for c in configs {
            m.add(c.clone());
        }
        m
    }

    pub fn add(&mut self, cfg: OutputConfig) {
        let (tx, rx) = crossbeam_channel::unbounded();
        let shared = Arc::new(Shared::default());
        let (c, s, late) = (cfg.clone(), shared.clone(), self.max_late_ns);
        let handle = if cfg.enabled {
            Some(
                std::thread::Builder::new()
                    .name(format!("sc-out-{}", cfg.id))
                    .spawn(move || worker_loop(c, rx, s, late))
                    .expect("spawn output worker"),
            )
        } else {
            None
        };
        self.workers.push(Worker {
            cfg,
            tx,
            shared,
            handle,
        });
    }

    pub fn ids(&self) -> Vec<String> {
        self.workers.iter().map(|w| w.cfg.id.clone()).collect()
    }

    pub fn config(&self, id: &str) -> Option<&OutputConfig> {
        self.workers.iter().find(|w| w.cfg.id == id).map(|w| &w.cfg)
    }

    /// Schedule `msg` on output `id` for monotonic time `due`.
    pub fn send(&self, id: &str, due: MonoNs, msg: OutMsg) -> bool {
        let Some(w) = self.workers.iter().find(|w| w.cfg.id == id) else {
            return false;
        };
        if !w.shared.armed.load(Ordering::Relaxed) {
            w.shared.dropped_disarmed.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        w.tx.send(Cmd::Send { due, seq, msg }).is_ok()
    }

    pub fn arm(&self, id: &str, armed: bool) {
        for w in self.workers.iter().filter(|w| w.cfg.id == id || id == "*") {
            let was = w.shared.armed.swap(armed, Ordering::SeqCst);
            if was && !armed {
                let _ = w.tx.send(Cmd::Disarm);
            }
        }
    }

    pub fn is_armed(&self, id: &str) -> bool {
        self.workers
            .iter()
            .any(|w| w.cfg.id == id && w.shared.armed.load(Ordering::Relaxed))
    }

    pub fn status(&self) -> Vec<OutputStatus> {
        self.workers
            .iter()
            .map(|w| {
                let s = &w.shared;
                OutputStatus {
                    id: w.cfg.id.clone(),
                    name: w.cfg.name.clone(),
                    kind: match &w.cfg.kind {
                        OutputKind::Osc { host, port } => format!("OSC {host}:{port}"),
                        OutputKind::Midi { port, .. } => format!("MIDI {port}"),
                        OutputKind::ArtNet { host, universe } => {
                            format!("Art-Net {host} U{universe}")
                        }
                        OutputKind::Sacn { universe, .. } => format!("sACN U{universe}"),
                    },
                    enabled: w.cfg.enabled,
                    armed: s.armed.load(Ordering::Relaxed),
                    connected: s.connected.load(Ordering::Relaxed),
                    error: s.error.lock().clone(),
                    sent: s.sent.load(Ordering::Relaxed),
                    dropped_disarmed: s.dropped_disarmed.load(Ordering::Relaxed),
                    dropped_late: s.dropped_late.load(Ordering::Relaxed),
                    errors: s.errors.load(Ordering::Relaxed),
                    timing: s.timing.lock().clone(),
                }
            })
            .collect()
    }
}

impl Drop for OutputManager {
    fn drop(&mut self) {
        for w in &self.workers {
            let _ = w.tx.send(Cmd::Shutdown);
        }
        for w in &mut self.workers {
            if let Some(h) = w.handle.take() {
                let _ = h.join();
            }
        }
    }
}

// ---------------------------------------------------------------------------

enum Sink {
    Udp {
        sock: UdpSocket,
        dst: SocketAddr,
    },
    #[cfg(feature = "midi")]
    Midi(midir::MidiOutputConnection),
    None,
}

struct Dmx {
    data: [u8; 512],
    seq: u8,
    dirty: bool,
    last_tx: MonoNs,
    sacn: Option<(u16, u8, [u8; 16])>,
    artnet_universe: u16,
}

fn resolve(host: &str, port: u16) -> Result<SocketAddr, String> {
    (host, port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or_else(|| format!("cannot resolve {host}"))
}

fn open_sink(kind: &OutputKind) -> Result<(Sink, Option<Dmx>), String> {
    let udp = |dst: SocketAddr| -> Result<Sink, String> {
        let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
        sock.set_broadcast(true).map_err(|e| e.to_string())?;
        Ok(Sink::Udp { sock, dst })
    };
    let dmx = |sacn, artnet_universe| Dmx {
        data: [0; 512],
        seq: 0,
        dirty: true,
        last_tx: 0,
        sacn,
        artnet_universe,
    };
    match kind {
        OutputKind::Osc { host, port } => Ok((udp(resolve(host, *port)?)?, None)),
        OutputKind::ArtNet { host, universe } => Ok((
            udp(resolve(host, artnet::PORT)?)?,
            Some(dmx(None, *universe)),
        )),
        OutputKind::Sacn {
            universe,
            unicast,
            priority,
        } => {
            let dst = match unicast {
                Some(h) => resolve(h, sacn::PORT)?,
                None => SocketAddr::from((sacn::multicast_addr(*universe), sacn::PORT)),
            };
            // CID: stable per process start (UUID-like random from the time base).
            let seed = sc_time::now_ns() as u128 ^ (std::process::id() as u128) << 64;
            let cid = seed.to_be_bytes();
            Ok((udp(dst)?, Some(dmx(Some((*universe, *priority, cid)), 0))))
        }
        #[cfg(feature = "midi")]
        OutputKind::Midi { port, virtual_port } => {
            Ok((Sink::Midi(crate::midi::open(port, *virtual_port)?), None))
        }
        #[cfg(not(feature = "midi"))]
        OutputKind::Midi { .. } => Err("built without MIDI support".into()),
    }
}

fn put_dmx(d: &mut Dmx, channel: u16, values: &[u8]) {
    let start = (channel as usize).clamp(1, 512) - 1;
    let n = values.len().min(512 - start);
    d.data[start..start + n].copy_from_slice(&values[..n]);
    d.dirty = true;
}

fn flush_dmx(sink: &Sink, d: &mut Dmx, buf: &mut Vec<u8>, now: MonoNs) -> std::io::Result<()> {
    if let Sink::Udp { sock, dst } = sink {
        d.seq = d.seq.wrapping_add(1).max(1);
        match d.sacn {
            Some((u, p, cid)) => sacn::encode(buf, &cid, "SYNC CORE", p, u, d.seq, &d.data),
            None => artnet::encode_dmx(buf, d.artnet_universe, d.seq, &d.data),
        }
        sock.send_to(buf, dst)?;
    }
    d.dirty = false;
    d.last_tx = now;
    Ok(())
}

fn worker_loop(cfg: OutputConfig, rx: Receiver<Cmd>, sh: Arc<Shared>, max_late: MonoNs) {
    sc_time::set_timing_thread();
    let latency = (cfg.latency_ms * 1e6) as MonoNs;
    let spin = sc_time::WAIT_SLACK;
    let mut heap: BinaryHeap<Reverse<(MonoNs, u64)>> = BinaryHeap::new();
    let mut pending: std::collections::HashMap<u64, OutMsg> = std::collections::HashMap::new();
    let mut buf = Vec::with_capacity(700);
    let mut midi_buf: Vec<u8> = Vec::with_capacity(16);
    let mut sink = Sink::None;
    let mut dmx: Option<Dmx> = None;
    let mut next_retry: MonoNs = 0;
    loop {
        let now = sc_time::now_ns();
        if matches!(sink, Sink::None) && now >= next_retry {
            match open_sink(&cfg.kind) {
                Ok((s, d)) => {
                    sink = s;
                    if dmx.is_none() {
                        dmx = d;
                    }
                    sh.connected.store(true, Ordering::Relaxed);
                    *sh.error.lock() = None;
                }
                Err(e) => {
                    sh.connected.store(false, Ordering::Relaxed);
                    *sh.error.lock() = Some(e);
                    next_retry = now + 2_000_000_000; // automatic reconnect
                }
            }
        }
        let next_due = heap.peek().map(|Reverse((d, _))| *d - latency);
        let wait = next_due
            .map(|d| d - now - spin.as_nanos() as i64)
            .unwrap_or(100_000_000)
            .clamp(0, 100_000_000);
        // Block in shrinking steps: an OS wait overshoots (coarse timer tick on
        // Windows, coalescing on macOS), and the next step corrects it.
        match rx.recv_timeout(sc_time::sleep_step(Duration::from_nanos(wait as u64))) {
            Ok(Cmd::Send { due, seq, msg }) => {
                heap.push(Reverse((due, seq)));
                pending.insert(seq, msg);
            }
            Ok(Cmd::Disarm) => {
                heap.clear();
                pending.clear();
                #[cfg(feature = "midi")]
                if let Sink::Midi(c) = &mut sink {
                    let _ = c.send(&[0xfc]);
                    for ch in 0..16u8 {
                        let _ = c.send(&[0xb0 | ch, 123, 0]); // all notes off
                    }
                }
                if let Some(d) = dmx.as_mut()
                    && cfg.zero_on_disarm
                {
                    d.data = [0; 512];
                    let _ = flush_dmx(&sink, d, &mut buf, sc_time::now_ns());
                }
            }
            Ok(Cmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        // Send everything that is due (within the spin margin).
        while let Some(&Reverse((due, seq))) = heap.peek() {
            let send_at = due - latency;
            if send_at - sc_time::now_ns() > spin.as_nanos() as i64 {
                break;
            }
            heap.pop();
            let Some(msg) = pending.remove(&seq) else {
                continue;
            };
            // std sleeps are high-resolution on every platform; only the final 1 ms spins.
            sc_time::sleep_until_precise(send_at, Duration::from_micros(1000));
            let t = sc_time::now_ns();
            if t - send_at > max_late {
                sh.dropped_late.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            if !sh.armed.load(Ordering::Relaxed) {
                sh.dropped_disarmed.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            let res: Result<(), String> = match (&mut sink, &msg) {
                (Sink::Udp { sock, dst }, OutMsg::Osc { address, args }) if dmx.is_none() => {
                    osc::encode(address, args).and_then(|b| {
                        sock.send_to(&b, *dst)
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    })
                }
                (_, OutMsg::Dmx { channel, values }) if dmx.is_some() => {
                    let d = dmx.as_mut().unwrap();
                    put_dmx(d, *channel, values);
                    flush_dmx(&sink, d, &mut buf, t).map_err(|e| e.to_string())
                }
                (_, OutMsg::DmxRuns { runs }) if dmx.is_some() => {
                    let d = dmx.as_mut().unwrap();
                    for r in runs {
                        put_dmx(d, r.channel, &r.values);
                    }
                    flush_dmx(&sink, d, &mut buf, t).map_err(|e| e.to_string())
                }
                #[cfg(feature = "midi")]
                (Sink::Midi(c), OutMsg::Midi(m)) => {
                    m.encode(&mut midi_buf);
                    c.send(&midi_buf).map_err(|e| e.to_string())
                }
                (Sink::None, _) => Err("output not connected".into()),
                _ => Err(format!(
                    "message type not supported by this output: {msg:?}"
                )),
            };
            match res {
                Ok(()) => {
                    sh.sent.fetch_add(1, Ordering::Relaxed);
                    sh.timing.lock().record(t - send_at);
                }
                Err(e) => {
                    sh.errors.fetch_add(1, Ordering::Relaxed);
                    *sh.error.lock() = Some(e);
                }
            }
        }
        // DMX keep-alive: receivers drop sources that go silent; refresh at ≥ 1 Hz.
        if let Some(d) = dmx.as_mut() {
            let now = sc_time::now_ns();
            if sh.armed.load(Ordering::Relaxed) && (d.dirty || now - d.last_tx > 1_000_000_000) {
                let _ = flush_dmx(&sink, d, &mut buf, now);
            }
        }
        let _ = &mut midi_buf;
    }
}
