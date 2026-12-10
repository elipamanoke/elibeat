//! Simulated Pro DJ Link players: emit beat and status packets with precise
//! timing to a target address. Used by the test-suite and `sync-core djlink-sim`.

use crate::packets::{build_beat, build_status};
use serde::{Deserialize, Serialize};
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimPlayer {
    pub device: u8,
    pub bpm: f64,
    pub pitch: f64,
    pub master: bool,
    pub track_id: u32,
    /// Seconds after simulator start at which the player starts / stops.
    pub start_s: f64,
    pub stop_s: Option<f64>,
}

pub struct Simulator {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<u64>>,
}

impl Simulator {
    /// Send to `beat_dst` (port 50001 equivalent) and optional `status_dst`.
    pub fn start(
        players: Vec<SimPlayer>,
        beat_dst: SocketAddr,
        status_dst: Option<SocketAddr>,
        broadcast: bool,
    ) -> std::io::Result<Self> {
        let sock = UdpSocket::bind("0.0.0.0:0")?;
        sock.set_broadcast(broadcast)?;
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        let handle = std::thread::Builder::new()
            .name("sc-djlink-sim".into())
            .spawn(move || {
                sc_time::set_timing_thread();
                let t0 = sc_time::now_ns();
                // (next beat time, beat counter) per player
                let mut next: Vec<(i64, u32)> = players
                    .iter()
                    .map(|p| (t0 + (p.start_s * 1e9) as i64, 0))
                    .collect();
                let mut next_status = t0;
                let mut sent = 0u64;
                while !st.load(Ordering::Relaxed) {
                    let now = sc_time::now_ns();
                    let el = (now - t0) as f64 / 1e9;
                    if let Some(sd) = status_dst
                        && now >= next_status
                    {
                        for (i, p) in players.iter().enumerate() {
                            let playing = el >= p.start_s && p.stop_s.is_none_or(|s| el < s);
                            let b = next[i].1;
                            let pkt = build_status(
                                p.device,
                                &format!("SIM-{}", p.device),
                                playing,
                                p.master,
                                p.track_id,
                                p.bpm,
                                // beats played so far = current beat number (from 1)
                                b.max(1),
                                ((b.max(1) - 1) % 4) as u8 + 1,
                            );
                            let _ = sock.send_to(&pkt, sd);
                        }
                        next_status += 200_000_000;
                    }
                    let mut wake = next_status;
                    for (i, p) in players.iter().enumerate() {
                        let period = (60e9 / (p.bpm * p.pitch)) as i64;
                        let (t, b) = next[i];
                        let active = |t: i64| {
                            let s = (t - t0) as f64 / 1e9;
                            s >= p.start_s && p.stop_s.is_none_or(|x| s < x)
                        };
                        if now >= t {
                            if active(t) {
                                let pkt = build_beat(
                                    p.device,
                                    &format!("SIM-{}", p.device),
                                    p.bpm,
                                    p.pitch,
                                    (b % 4) as u8 + 1,
                                );
                                let _ = sock.send_to(&pkt, beat_dst);
                                sent += 1;
                            }
                            next[i] = (t + period, b + 1);
                        }
                        wake = wake.min(next[i].0);
                    }
                    sc_time::sleep_until_precise(
                        wake.min(sc_time::now_ns() + 50_000_000),
                        Duration::from_micros(800),
                    );
                }
                sent
            })?;
        Ok(Self {
            stop,
            handle: Some(handle),
        })
    }

    /// Stop and return the number of beat packets sent.
    pub fn stop(mut self) -> u64 {
        self.stop.store(true, Ordering::Relaxed);
        self.handle
            .take()
            .map(|h| h.join().unwrap_or(0))
            .unwrap_or(0)
    }
}

impl Drop for Simulator {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
