//! Live TCNet listener (feature `tcnet`).

use crate::{LayerInput, ShowKontrolConfig, TcnetMapper};
use crossbeam_channel::Sender;
use sc_types::{MusicalEvent, SourceObservation};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;
use tcnet::{ApplicationConfig, LayerState, NodeType, TCNetClient};

#[derive(Debug, Clone)]
pub enum TcnetUpdate {
    Observation(SourceObservation),
    Event(MusicalEvent),
    /// Number of TCNet nodes seen and whether a DJ controller view is attached.
    Nodes {
        count: usize,
        attached: bool,
    },
}

pub struct ShowKontrolListener {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

fn to_input(i: usize, l: &tcnet::LayerSnapshot) -> LayerInput {
    let playing = matches!(l.state, LayerState::Playing | LayerState::Looping);
    LayerInput {
        layer: i as u8,
        playing,
        bpm: l.bpm.as_f32() as f64,
        beat_number: l.beat_number,
        beat_marker: l.beat_marker,
        sync_master: l.sync_master,
        on_air: l.is_on_air(),
        track_id: l.track_id,
    }
}

impl ShowKontrolListener {
    /// Join TCNet as a passive slave node and poll layer state at 500 Hz.
    pub fn start(cfg: ShowKontrolConfig, tx: Sender<TcnetUpdate>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let handle = std::thread::Builder::new()
            .name("sc-tcnet".into())
            .spawn(move || {
                sc_time::set_timing_thread();
                let nc = ApplicationConfig {
                    node_type: NodeType::Slave,
                    ..Default::default()
                };
                let mut client = TCNetClient::new(nc);
                let mut mapper = TcnetMapper::new(cfg);
                let mut view = None;
                let (mut obs, mut ev) = (Vec::new(), Vec::new());
                let mut last_nodes = 0u64;
                while !s.load(Ordering::Relaxed) {
                    let now = sc_time::now_ns();
                    if view.is_none() {
                        view = client.get_any_controller_view();
                    }
                    if now as u64 - last_nodes > 1_000_000_000 {
                        last_nodes = now as u64;
                        let _ = tx.send(TcnetUpdate::Nodes {
                            count: client.active_nodes().len(),
                            attached: view.is_some(),
                        });
                    }
                    if let Some(v) = view.as_mut() {
                        let layers: Vec<LayerInput> = v
                            .get_layers()
                            .iter()
                            .enumerate()
                            .map(|(i, l)| to_input(i, l))
                            .collect();
                        obs.clear();
                        ev.clear();
                        mapper.update(&layers, now, &mut obs, &mut ev);
                        for o in obs.drain(..) {
                            let _ = tx.send(TcnetUpdate::Observation(o));
                        }
                        for e in ev.drain(..) {
                            let _ = tx.send(TcnetUpdate::Event(e));
                        }
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            })
            .expect("spawn tcnet thread");
        Self {
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for ShowKontrolListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
