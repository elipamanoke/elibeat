//! Track metadata service: fetches the loaded track of every player from the
//! player whose media it came from (dbserver), merges it with the imported
//! rekordbox library (phrases, and grid/cues if the player did not deliver
//! them) and hands the result to the core loop.
//!
//! Runs on its own thread so TCP round trips never touch the 1 kHz core.

use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::RwLock;
use sc_djlink::dbserver::{DbClient, choose_requesting_device};
use sc_rekordbox::Library;
use sc_track::TrackData;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

/// Identifies a loaded track: the player that owns the media, the slot and
/// the rekordbox id on that medium.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
pub struct TrackKey {
    pub source_player: u8,
    pub slot: u8,
    pub id: u32,
}

pub struct FetchRequest {
    pub key: TrackKey,
    pub ip: IpAddr,
    /// Device numbers currently on the network.
    pub present: Vec<u8>,
}

pub struct Fetched {
    pub key: TrackKey,
    pub result: Result<TrackData, String>,
    pub elapsed_ms: f64,
}

/// Merge library knowledge into data fetched from a player.
pub fn enrich(mut d: TrackData, lib: &Library) -> TrackData {
    if let Some(l) = lib.find(&d.meta) {
        if d.phrases.is_empty() {
            d.phrases = l.phrases.clone();
            d.mood = l.mood;
        }
        if d.grid.is_none() {
            d.grid = l.grid.clone();
        }
        // Library cues carry comments and colours (PCO2); the player's
        // cue reply does not.
        if !l.cues.is_empty() {
            d.cues = l.cues.clone();
        }
        if d.waveform.is_none() {
            d.waveform = l.waveform.clone();
        }
        d.source = format!("{}+library", d.source);
    }
    d
}

pub struct TrackService {
    tx: Sender<FetchRequest>,
}

impl TrackService {
    pub fn start(query_port: u16, out: impl Fn(Fetched) -> bool + Send + 'static) -> Self {
        let (tx, rx) = unbounded::<FetchRequest>();
        std::thread::Builder::new()
            .name("sc-tracks".into())
            .spawn(move || run(rx, query_port, out))
            .expect("spawn track service");
        Self { tx }
    }

    pub fn request(&self, r: FetchRequest) {
        let _ = self.tx.send(r);
    }
}

fn run(rx: Receiver<FetchRequest>, query_port: u16, out: impl Fn(Fetched) -> bool) {
    let timeout = Duration::from_secs(3);
    let mut clients: HashMap<IpAddr, DbClient> = HashMap::new();
    while let Ok(first) = rx.recv() {
        // Coalesce: a burst of requests for the same key is fetched once.
        let mut batch = vec![first];
        while let Ok(r) = rx.try_recv() {
            batch.retain(|b| b.key != r.key);
            batch.push(r);
        }
        for r in batch {
            let t0 = std::time::Instant::now();
            let mut result = Err(String::new());
            for attempt in 0..2 {
                let c = match clients.entry(r.ip) {
                    std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
                    std::collections::hash_map::Entry::Vacant(v) => {
                        let dev = choose_requesting_device(&r.present, r.key.source_player);
                        match DbClient::connect_via(r.ip, query_port, dev, timeout) {
                            Ok(c) => v.insert(c),
                            Err(e) => {
                                result = Err(format!("connect {}: {e}", r.ip));
                                break;
                            }
                        }
                    }
                };
                match c.track_data(r.key.slot, r.key.id) {
                    Ok(d) => {
                        result = Ok(d);
                        break;
                    }
                    Err(e) => {
                        // stale connection: reconnect once
                        clients.remove(&r.ip);
                        result = Err(format!("track {}: {e}", r.key.id));
                        if attempt == 1 {
                            break;
                        }
                    }
                }
            }
            let done = Fetched {
                key: r.key,
                result,
                elapsed_ms: t0.elapsed().as_secs_f64() * 1e3,
            };
            if !out(done) {
                return;
            }
        }
    }
}

/// Library shared between the core (lookups) and importer threads.
pub type SharedLibrary = Arc<RwLock<Library>>;
