//! A minimal dbserver **simulator**: answers the port query, the
//! introduction, metadata menus, beat grid, cue points and preview waveform
//! for a fixed set of tracks. Used by the DJ Link simulator (`sync-core
//! djlink-sim`) and the tests; built from the same protocol facts as
//! [`crate::dbserver`], so it proves the client is self-consistent, **not**
//! that it matches hardware.

use crate::dbserver::{Field, Message, PREAMBLE, SETUP_TXID, item, kind};
use sc_track::TrackData;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

pub struct MockDbServer {
    pub port_query_addr: SocketAddr,
    pub db_addr: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl MockDbServer {
    /// Bind both listeners on `ip` with ephemeral ports.
    pub fn start(
        ip: std::net::IpAddr,
        device: u8,
        tracks: HashMap<u32, TrackData>,
    ) -> std::io::Result<Self> {
        Self::start_on(ip, 0, device, tracks)
    }

    /// Bind the port-query listener on `query_port` (12523 to be found by a
    /// real client) and the dbserver on an ephemeral port.
    pub fn start_on(
        ip: std::net::IpAddr,
        query_port: u16,
        device: u8,
        tracks: HashMap<u32, TrackData>,
    ) -> std::io::Result<Self> {
        let q = TcpListener::bind((ip, query_port))?;
        let db = TcpListener::bind((ip, 0))?;
        let port_query_addr = q.local_addr()?;
        let db_addr = db.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let tracks = Arc::new(tracks);
        let db_port = db_addr.port();
        for l in [&q, &db] {
            l.set_nonblocking(true)?;
        }
        {
            let stop = stop.clone();
            thread::Builder::new()
                .name("mock-dbserver-query".into())
                .spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        match q.accept() {
                            Ok((mut s, _)) => {
                                let _ = s.set_nonblocking(false);
                                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                                let mut b = [0u8; 19];
                                if s.read_exact(&mut b).is_ok() {
                                    let _ = s.write_all(&db_port.to_be_bytes());
                                }
                            }
                            Err(_) => thread::sleep(Duration::from_millis(5)),
                        }
                    }
                })?;
        }
        {
            let stop = stop.clone();
            thread::Builder::new()
                .name("mock-dbserver".into())
                .spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        match db.accept() {
                            Ok((s, _)) => {
                                let tracks = tracks.clone();
                                thread::spawn(move || {
                                    let _ = serve(s, device, &tracks);
                                });
                            }
                            Err(_) => thread::sleep(Duration::from_millis(5)),
                        }
                    }
                })?;
        }
        Ok(Self {
            port_query_addr,
            db_addr,
            stop,
        })
    }
}

impl Drop for MockDbServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn item_msg(txid: u32, number: u32, label: &str, item_type: u32) -> Message {
    let bytes = |s: &str| ((s.encode_utf16().count() + 1) * 2) as u32;
    Message::new(
        txid,
        kind::MENU_ITEM,
        vec![
            Field::U32(0),
            Field::U32(number),
            Field::U32(bytes(label)),
            Field::Str(label.into()),
            Field::U32(bytes("")),
            Field::Str(String::new()),
            Field::U32(item_type),
            Field::U32(0),
            Field::U32(0),
            Field::U32(0),
            Field::U32(0),
            Field::U32(0),
        ],
    )
}

fn metadata_items(t: &TrackData) -> Vec<(u32, String, u32)> {
    let m = &t.meta;
    vec![
        (1, m.title.clone(), item::TITLE),
        (1, m.artist.clone(), item::ARTIST),
        (1, m.album.clone(), item::ALBUM),
        (m.duration_s, String::new(), item::DURATION),
        ((m.tempo * 100.0).round() as u32, String::new(), item::TEMPO),
        (0, m.comment.clone(), item::COMMENT),
        (1, m.key.clone(), item::KEY),
        (0, String::new(), item::RATING),
        (0, String::new(), item::COLOR),
        (1, m.genre.clone(), item::GENRE),
        (1, String::new(), item::DATE_ADDED),
        (1, String::new(), item::BITRATE),
        (1, m.label.clone(), item::LABEL),
    ]
}

fn serve(mut s: TcpStream, device: u8, tracks: &HashMap<u32, TrackData>) -> std::io::Result<()> {
    // Windows and macOS hand out accepted sockets in the listener's
    // non-blocking mode (Linux does not); this connection must block.
    s.set_nonblocking(false)?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    s.set_nodelay(true)?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut got_preamble = false;
    let mut pending: Option<Vec<(u32, String, u32)>> = None;
    s.write_all(&PREAMBLE)?;
    loop {
        if !got_preamble && buf.len() >= 5 {
            buf.drain(..5);
            got_preamble = true;
        }
        let msg = if got_preamble {
            match Message::decode(&buf) {
                Ok((m, used)) => {
                    buf.drain(..used);
                    Some(m)
                }
                Err(crate::dbserver::DbError::Truncated) => None,
                Err(_) => return Ok(()),
            }
        } else {
            None
        };
        let Some(m) = msg else {
            let n = s.read(&mut chunk)?;
            if n == 0 {
                return Ok(());
            }
            buf.extend_from_slice(&chunk[..n]);
            continue;
        };
        let track = |i: usize| m.number(i).and_then(|id| tracks.get(&id));
        let reply: Vec<Message> = match m.kind {
            kind::INTRODUCE => vec![Message::new(
                SETUP_TXID,
                kind::SUCCESS,
                vec![Field::U32(0), Field::U32(device as u32)],
            )],
            kind::DISCONNECT => return Ok(()),
            kind::GET_METADATA => match track(1) {
                Some(t) => {
                    let items = metadata_items(t);
                    let n = items.len() as u32;
                    pending = Some(items);
                    vec![Message::new(
                        m.txid,
                        kind::SUCCESS,
                        vec![Field::U32(kind::GET_METADATA as u32), Field::U32(n)],
                    )]
                }
                None => vec![Message::new(
                    m.txid,
                    kind::SUCCESS,
                    vec![
                        Field::U32(kind::GET_METADATA as u32),
                        Field::U32(crate::dbserver::NOT_FOUND),
                    ],
                )],
            },
            kind::RENDER_MENU => {
                let off = m.number(1).unwrap_or(0) as usize;
                let lim = m.number(2).unwrap_or(0) as usize;
                let mut out = vec![Message::new(m.txid, kind::MENU_HEADER, vec![])];
                if let Some(items) = &pending {
                    for (num, label, ty) in items.iter().skip(off).take(lim) {
                        out.push(item_msg(m.txid, *num, label, *ty));
                    }
                }
                out.push(Message::new(m.txid, kind::MENU_FOOTER, vec![]));
                out
            }
            kind::GET_BEAT_GRID => {
                let blob = track(1)
                    .and_then(|t| t.grid.as_ref())
                    .map(|g| {
                        let mut b = Vec::with_capacity(20 + g.len() * 16);
                        for w in [
                            0x0008_0000u32,
                            g.len() as u32,
                            (g.len() * 16) as u32,
                            1,
                            0x0600_0000,
                        ] {
                            b.extend_from_slice(&w.to_le_bytes());
                        }
                        for e in &g.beats {
                            b.extend_from_slice(&(e.beat_in_bar as u16).to_le_bytes());
                            b.extend_from_slice(&e.tempo_x100.to_le_bytes());
                            b.extend_from_slice(&e.time_ms.to_le_bytes());
                            b.extend_from_slice(&[0xff; 8]);
                        }
                        b
                    })
                    .unwrap_or_default();
                vec![binary(m.txid, kind::BEAT_GRID, m.kind, blob)]
            }
            kind::GET_CUE_POINTS => {
                let mut records = Vec::new();
                let mut times = Vec::new();
                if let Some(t) = track(1) {
                    let mut cues = t.cues.clone();
                    cues.sort_by_key(|c| c.time_ms);
                    for (i, c) in cues.iter().enumerate() {
                        records.extend_from_slice(&(i as u16).to_le_bytes());
                        records.extend_from_slice(&(c.hot_cue as u16).to_le_bytes());
                        records.extend_from_slice(&[0; 8]);
                        records.extend_from_slice(&(c.time_ms * 150 / 1000).to_le_bytes());
                        records.extend_from_slice(&[0; 20]);
                        times.extend_from_slice(&c.time_ms.to_le_bytes());
                        times.extend_from_slice(&c.loop_end_ms.unwrap_or(0).to_le_bytes());
                    }
                }
                let n = (records.len() / 0x24) as u32;
                vec![Message::new(
                    m.txid,
                    kind::CUE_POINTS,
                    vec![
                        Field::U32(m.kind as u32),
                        Field::U32(0),
                        Field::U32(records.len() as u32),
                        Field::Blob(records),
                        Field::U32(n),
                        Field::U32(times.len() as u32),
                        Field::Blob(times),
                    ],
                )]
            }
            kind::GET_WAVEFORM_PREVIEW => {
                let blob = track(2)
                    .and_then(|t| t.waveform.as_ref())
                    .map(|w| {
                        let mut b = Vec::with_capacity(900);
                        for i in 0..400 {
                            b.push(w.heights.get(i).copied().unwrap_or(0));
                            b.push(w.whiteness.get(i).copied().unwrap_or(0));
                        }
                        b.extend_from_slice(&[0; 100]);
                        b
                    })
                    .unwrap_or_default();
                vec![binary(m.txid, kind::WAVEFORM_PREVIEW, m.kind, blob)]
            }
            kind::GET_ANALYSIS_TAG => {
                let want_pssi = m.number(2) == Some(u32::from_le_bytes(*b"PSSI"))
                    && m.number(3) == Some(u32::from_le_bytes(*b"EXT\0"));
                let blob = track(1)
                    .filter(|t| want_pssi && !t.phrases.is_empty())
                    .map(|t| {
                        let mood = t.mood.unwrap_or(sc_track::PhraseMood::High);
                        let ph: Vec<(u16, u16, u16)> = t
                            .phrases
                            .iter()
                            .map(|p| {
                                (
                                    p.start_beat as u16,
                                    sc_rekordbox::anlz::phrase_code(mood, &p.kind),
                                    p.fill_start_beat.unwrap_or(0) as u16,
                                )
                            })
                            .collect();
                        let mood_code = match mood {
                            sc_track::PhraseMood::High => 1,
                            sc_track::PhraseMood::Mid => 2,
                            sc_track::PhraseMood::Low => 3,
                        };
                        let end = t.phrases.last().map_or(0, |p| p.end_beat) as u16;
                        sc_rekordbox::anlz::build::Builder::new()
                            .pssi(mood_code, end, &ph, true)
                            .raw_tags()
                    })
                    .unwrap_or_default();
                vec![binary(m.txid, kind::ANALYSIS_TAG, m.kind, blob)]
            }
            kind::MENU_CLOSE => vec![],
            _ => vec![Message::new(m.txid, kind::ERROR, vec![])],
        };
        let mut out = Vec::new();
        for r in reply {
            out.extend(r.encode());
        }
        if !out.is_empty() {
            s.write_all(&out)?;
        }
    }
}

fn binary(txid: u32, k: u16, req: u16, blob: Vec<u8>) -> Message {
    Message::new(
        txid,
        k,
        vec![
            Field::U32(req as u32),
            Field::U32(0),
            Field::U32(blob.len() as u32),
            Field::Blob(blob),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbserver::DbClient;
    use sc_track::{BeatGrid, Cue, CueKind, GridBeat, TrackMeta, WaveformPreview};

    pub fn demo_track(id: u32) -> TrackData {
        TrackData {
            meta: TrackMeta {
                rekordbox_id: id,
                title: "Nachtfahrt (Extended Mix)".into(),
                artist: "Ëli & Co".into(),
                album: "Test".into(),
                genre: "Techno".into(),
                key: "8A".into(),
                duration_s: 372,
                tempo: 128.0,
                ..Default::default()
            },
            grid: Some(BeatGrid::new(
                (0..700)
                    .map(|i| GridBeat {
                        beat_in_bar: (i % 4 + 1) as u8,
                        tempo_x100: 12800,
                        time_ms: 120 + (i as f64 * 468.75) as u32,
                    })
                    .collect(),
            )),
            cues: vec![
                Cue {
                    kind: CueKind::Hot,
                    hot_cue: 1,
                    time_ms: 30_120,
                    loop_end_ms: None,
                    comment: String::new(),
                    color: None,
                },
                Cue {
                    kind: CueKind::Memory,
                    hot_cue: 0,
                    time_ms: 120,
                    loop_end_ms: None,
                    comment: String::new(),
                    color: None,
                },
                Cue {
                    kind: CueKind::Loop,
                    hot_cue: 2,
                    time_ms: 60_000,
                    loop_end_ms: Some(61_875),
                    comment: String::new(),
                    color: None,
                },
            ],
            phrases: vec![
                sc_track::Phrase {
                    start_beat: 1,
                    end_beat: 65,
                    kind: "intro".into(),
                    fill_start_beat: None,
                },
                sc_track::Phrase {
                    start_beat: 65,
                    end_beat: 193,
                    kind: "chorus".into(),
                    fill_start_beat: Some(185),
                },
            ],
            mood: Some(sc_track::PhraseMood::High),
            waveform: Some(WaveformPreview {
                heights: (0..400).map(|i| (i % 32) as u8).collect(),
                whiteness: (0..400).map(|i| (i % 8) as u8).collect(),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn client_against_mock() {
        let ip: std::net::IpAddr = "127.0.0.1".parse().unwrap();
        let mut tracks = HashMap::new();
        tracks.insert(77, demo_track(77));
        let srv = MockDbServer::start(ip, 2, tracks).unwrap();
        let to = Duration::from_secs(2);
        let port = DbClient::query_port_at(srv.port_query_addr, to).unwrap();
        assert_eq!(port, srv.db_addr.port());
        let mut c = DbClient::connect_at(srv.db_addr, 3, to).unwrap();
        assert_eq!(c.server_device, 2);
        let d = c.track_data(3, 77).unwrap();
        let want = demo_track(77);
        assert_eq!(d.meta.title, want.meta.title);
        assert_eq!(d.meta.artist, want.meta.artist);
        assert_eq!(d.meta.key, "8A");
        assert_eq!(d.meta.duration_s, 372);
        assert_eq!(d.meta.tempo, 128.0);
        assert_eq!(d.meta.signature(), want.meta.signature());
        let g = d.grid.unwrap();
        assert_eq!(g.len(), 700);
        assert_eq!(g.time_ms(3), want.grid.as_ref().unwrap().time_ms(3));
        assert_eq!(d.cues.len(), 3);
        assert_eq!(d.cues[0].kind, CueKind::Memory);
        assert_eq!(d.cues[1].hot_cue, 1);
        assert_eq!(d.cues[2].loop_end_ms, Some(61_875));
        assert_eq!(d.waveform.unwrap().heights, want.waveform.unwrap().heights);
        assert_eq!(d.phrases, want.phrases, "PSSI via analysis-tag request");
        assert_eq!(d.mood, want.mood);
        // unknown track
        assert!(c.metadata(3, 999).is_err());
        // connection still usable after a not-found
        assert_eq!(c.metadata(3, 77).unwrap().title, want.meta.title);
        c.disconnect();
    }
}
