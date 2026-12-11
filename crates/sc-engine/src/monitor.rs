//! Message monitor: what SYNC CORE sends, and OSC that arrives on a UDP port.
//!
//! * **Sent:** every message the core hands to an output, with the rule or
//!   sequencer lane it came from and whether the output took it (an output
//!   that is not armed drops it). Recorded only while someone is watching
//!   (a [`Monitor::poll`] in the last few seconds), so an unwatched monitor
//!   costs the clock nothing but an atomic load per tick.
//! * **Received:** a UDP port this process binds and decodes as OSC. Only
//!   packets sent to that port arrive here: traffic between two other
//!   programs (SYNC CORE to Resolume, a desk to Resolume) is not visible
//!   without packet capture. Point a program's OSC *output* at the port to see
//!   what it reports, e.g. Resolume's OSC output (Preferences → OSC).

use parking_lot::Mutex;
use sc_output::{MidiMsg, OscArg, OutMsg};
use sc_types::MonoNs;
use serde::Serialize;
use std::collections::VecDeque;
use std::net::UdpSocket;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

/// How long after the last poll the monitor keeps recording sent messages.
const WATCH_NS: MonoNs = 3_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Dir {
    Out,
    In,
}

#[derive(Debug, Clone, Serialize)]
pub struct MonitorEntry {
    pub seq: u64,
    /// Milliseconds since the monitor was created: the due time for a sent
    /// message, the arrival time for a received one.
    pub t_ms: f64,
    pub dir: Dir,
    /// Output id (sent) or sender address `ip:port` (received).
    pub peer: String,
    /// `osc`, `midi` or `dmx`.
    pub kind: &'static str,
    /// OSC address; for MIDI and DMX a short description.
    pub address: String,
    pub args: String,
    /// Rule id or `seq:<sequencer>:<lane>` (sent), empty (received).
    pub origin: String,
    /// False when the output did not take the message (not armed, unknown).
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ListenInfo {
    pub port: u16,
    pub packets: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MonitorPage {
    /// Pass as `since` on the next poll.
    pub next: u64,
    pub entries: Vec<MonitorEntry>,
    pub listen: Option<ListenInfo>,
}

struct Listener {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    info: Arc<Mutex<ListenInfo>>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

pub struct Monitor {
    ring: Mutex<(VecDeque<MonitorEntry>, u64)>,
    cap: usize,
    t0: MonoNs,
    watched_until: AtomicI64,
    listener: Mutex<Option<Listener>>,
}

impl Monitor {
    pub fn new(cap: usize) -> Self {
        Self {
            ring: Mutex::new((VecDeque::with_capacity(cap), 0)),
            cap,
            t0: sc_time::now_ns(),
            watched_until: AtomicI64::new(0),
            listener: Mutex::new(None),
        }
    }

    /// True while a UI polled recently; sent messages are recorded only then.
    pub fn watched(&self, now: MonoNs) -> bool {
        now < self.watched_until.load(Ordering::Relaxed)
    }

    fn push(&self, mut e: MonitorEntry) {
        let mut g = self.ring.lock();
        g.1 += 1;
        e.seq = g.1;
        if g.0.len() == self.cap {
            g.0.pop_front();
        }
        g.0.push_back(e);
    }

    fn ms(&self, t: MonoNs) -> f64 {
        (t as f64 - self.t0 as f64) / 1e6
    }

    /// Record one message handed to output `output`.
    pub fn record_out(&self, output: &str, due: MonoNs, msg: &OutMsg, origin: &str, ok: bool) {
        let (kind, address, args) = describe(msg);
        self.push(MonitorEntry {
            seq: 0,
            t_ms: self.ms(due),
            dir: Dir::Out,
            peer: output.to_string(),
            kind,
            address,
            args,
            origin: origin.to_string(),
            ok,
        });
    }

    /// Entries newer than `since`, and the listener state. Keeps the monitor
    /// recording sent messages for a few more seconds.
    pub fn poll(&self, since: u64) -> MonitorPage {
        self.watched_until
            .store(sc_time::now_ns() + WATCH_NS, Ordering::Relaxed);
        let g = self.ring.lock();
        let entries: Vec<MonitorEntry> = g.0.iter().filter(|e| e.seq > since).cloned().collect();
        let next = g.1;
        drop(g);
        let listen = self.listener.lock().as_ref().map(|l| l.info.lock().clone());
        MonitorPage {
            next,
            entries,
            listen,
        }
    }

    pub fn clear(&self) {
        self.ring.lock().0.clear();
    }

    /// Receive OSC on UDP `port` (all interfaces), or stop with `None`.
    pub fn listen(self: &Arc<Self>, port: Option<u16>) -> Result<(), String> {
        // Stop the old listener first so the port can be bound again.
        *self.listener.lock() = None;
        let Some(port) = port else { return Ok(()) };
        let sock = UdpSocket::bind(("0.0.0.0", port)).map_err(|e| {
            format!(
                "UDP port {port}: {e}. Another program probably receives on it \
                 (Resolume listens on its OSC input port); pick a free port and \
                 send to that one."
            )
        })?;
        sock.set_read_timeout(Some(Duration::from_millis(200)))
            .map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let info = Arc::new(Mutex::new(ListenInfo {
            port,
            ..Default::default()
        }));
        let (me, st, inf) = (self.clone(), stop.clone(), info.clone());
        let handle = std::thread::Builder::new()
            .name("sc-osc-monitor".into())
            .spawn(move || {
                let mut buf = vec![0u8; 65_536];
                while !st.load(Ordering::Relaxed) {
                    let (n, from) = match sock.recv_from(&mut buf) {
                        Ok(x) => x,
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) =>
                        {
                            continue;
                        }
                        Err(e) => {
                            inf.lock().error = Some(e.to_string());
                            continue;
                        }
                    };
                    inf.lock().packets += 1;
                    let now = me.ms(sc_time::now_ns());
                    let peer = from.to_string();
                    match rosc::decoder::decode_udp(&buf[..n]) {
                        Ok((_, p)) => {
                            let mut msgs = Vec::new();
                            flatten(p, &mut msgs);
                            for m in msgs {
                                me.push(MonitorEntry {
                                    seq: 0,
                                    t_ms: now,
                                    dir: Dir::In,
                                    peer: peer.clone(),
                                    kind: "osc",
                                    address: m.addr,
                                    args: m.args.iter().map(fmt_rosc).collect::<Vec<_>>().join(" "),
                                    origin: String::new(),
                                    ok: true,
                                });
                            }
                        }
                        Err(e) => me.push(MonitorEntry {
                            seq: 0,
                            t_ms: now,
                            dir: Dir::In,
                            peer,
                            kind: "osc",
                            address: format!("(not OSC, {n} bytes)"),
                            args: format!("{e:?}"),
                            origin: String::new(),
                            ok: false,
                        }),
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        *self.listener.lock() = Some(Listener {
            stop,
            handle: Some(handle),
            info,
        });
        Ok(())
    }
}

fn flatten(p: rosc::OscPacket, out: &mut Vec<rosc::OscMessage>) {
    match p {
        rosc::OscPacket::Message(m) => out.push(m),
        rosc::OscPacket::Bundle(b) => {
            for x in b.content {
                flatten(x, out);
            }
        }
    }
}

fn fmt_rosc(a: &rosc::OscType) -> String {
    use rosc::OscType as T;
    match a {
        T::Int(i) => i.to_string(),
        T::Long(i) => i.to_string(),
        T::Float(f) => format!("{f:.3}"),
        T::Double(f) => format!("{f:.3}"),
        T::String(s) => format!("\"{s}\""),
        T::Bool(b) => b.to_string(),
        T::Nil => "nil".into(),
        T::Inf => "inf".into(),
        T::Blob(b) => format!("blob[{}]", b.len()),
        other => format!("{other:?}"),
    }
}

fn fmt_arg(a: &OscArg) -> String {
    match a {
        OscArg::Int(i) => i.to_string(),
        OscArg::Float(f) => format!("{f:.3}"),
        OscArg::Str(s) => format!("\"{s}\""),
        OscArg::Bool(b) => b.to_string(),
    }
}

/// Kind, address (or description) and arguments of a message, for display.
pub fn describe(m: &OutMsg) -> (&'static str, String, String) {
    match m {
        OutMsg::Osc { address, args } => (
            "osc",
            address.clone(),
            args.iter().map(fmt_arg).collect::<Vec<_>>().join(" "),
        ),
        OutMsg::Midi(mm) => ("midi", midi_text(mm), String::new()),
        OutMsg::Dmx { channel, values } => (
            "dmx",
            format!(
                "ch {channel}…{}",
                *channel as usize + values.len().max(1) - 1
            ),
            format!("{} values", values.len()),
        ),
        OutMsg::DmxRuns { runs } => (
            "dmx",
            format!("{} runs", runs.len()),
            format!(
                "{} values",
                runs.iter().map(|r| r.values.len()).sum::<usize>()
            ),
        ),
    }
}

fn midi_text(m: &MidiMsg) -> String {
    match *m {
        MidiMsg::NoteOn { ch, note, vel } => format!("note on ch{ch} {note} vel {vel}"),
        MidiMsg::NoteOff { ch, note } => format!("note off ch{ch} {note}"),
        MidiMsg::Cc { ch, cc, val } => format!("cc ch{ch} {cc} = {val}"),
        MidiMsg::ProgramChange { ch, program } => format!("program ch{ch} {program}"),
        ref other => format!("{other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sent_messages_are_paged_by_sequence() {
        let m = Monitor::new(3);
        let osc = |a: &str| OutMsg::Osc {
            address: a.into(),
            args: vec![OscArg::Int(1)],
        };
        m.record_out("resolume", 0, &osc("/a"), "seq:s:l1", true);
        m.record_out("resolume", 0, &osc("/b"), "seq:s:l2", false);
        let p = m.poll(0);
        assert_eq!(p.next, 2);
        assert_eq!(
            p.entries
                .iter()
                .map(|e| (e.address.as_str(), e.ok, e.args.as_str()))
                .collect::<Vec<_>>(),
            vec![("/a", true, "1"), ("/b", false, "1")]
        );
        // Only newer entries on the next poll; the ring keeps the last `cap`.
        for a in ["/c", "/d", "/e"] {
            m.record_out("resolume", 0, &osc(a), "r", true);
        }
        let q = m.poll(p.next);
        assert_eq!(
            q.entries
                .iter()
                .map(|e| e.address.as_str())
                .collect::<Vec<_>>(),
            ["/c", "/d", "/e"]
        );
        assert_eq!(m.poll(0).entries.len(), 3);
    }

    #[test]
    fn polling_switches_recording_on_for_a_while() {
        let m = Monitor::new(10);
        let now = sc_time::now_ns();
        assert!(!m.watched(now));
        m.poll(0);
        assert!(m.watched(sc_time::now_ns()));
        assert!(!m.watched(sc_time::now_ns() + WATCH_NS + 1));
    }

    #[test]
    fn osc_sent_to_the_listen_port_shows_up_as_received() {
        let m = Arc::new(Monitor::new(100));
        // Find a free port, release it, listen on it.
        let port = UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        m.listen(Some(port)).unwrap();
        let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
        let bytes =
            sc_output::osc::encode("/composition/layers/1/clips/4/connect", &[OscArg::Int(1)])
                .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let got = loop {
            tx.send_to(&bytes, ("127.0.0.1", port)).unwrap();
            std::thread::sleep(Duration::from_millis(50));
            let p = m.poll(0);
            if let Some(e) = p.entries.iter().find(|e| e.dir == Dir::In) {
                break (e.address.clone(), e.args.clone(), p.listen.unwrap().packets);
            }
            assert!(std::time::Instant::now() < deadline, "nothing received");
        };
        assert_eq!(got.0, "/composition/layers/1/clips/4/connect");
        assert_eq!(got.1, "1");
        assert!(got.2 >= 1);
        // A second listener on the same port is refused with a reason.
        let other = Arc::new(Monitor::new(10));
        let e = other.listen(Some(port)).unwrap_err();
        assert!(e.contains(&port.to_string()), "{e}");
        // Stopping frees the port.
        m.listen(None).unwrap();
        other.listen(Some(port)).unwrap();
    }
}
