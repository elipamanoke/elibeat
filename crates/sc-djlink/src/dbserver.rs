//! Client for the players' **dbserver** (TCP, usually port 1051): track
//! metadata, beat grid, cue points and preview waveform of the track a player
//! has loaded – the data Beat Link Trigger shows, fetched directly by SYNC CORE.
//!
//! ## Protocol facts used (and where they come from)
//!
//! Written from scratch. Protocol facts were cross-checked against the
//! MIT-licensed `prodjlink-rs` 0.2 (port query, framing, metadata request) and
//! — as a *fact reference only*, no code copied — the GPL `prolink-proto` 0.5
//! documentation, which is derived from packet captures of real players.
//!
//! | Fact | Value |
//! |---|---|
//! | port query | TCP 12523, send `00 00 00 0f "RemoteDBServer" 00`, answer u16 BE port |
//! | preamble | `11 00 00 00 01`, sent by **both** sides before any message |
//! | field tags | `0f` u8, `10` u16 BE, `11` u32 BE, `14` blob (u32 BE length), `26` UTF-16BE string (u32 BE length in **characters incl. NUL**) |
//! | message | `11 87 23 49 ae` magic, `11` txid, `10` type, `0f` arg count (≤ 12), `14 00 00 00 0c` + 12 argument tags (`06` number, `02` string, `03` blob), arguments |
//! | omitted blob | a blob argument whose preceding numeric argument is 0 is **absent** from the wire |
//! | setup | txid `0xfffffffe`; `INTRODUCE 0x0000 [device]` → `SUCCESS 0x4000 [0x0000, server device]` |
//! | descriptor (arg 0) | `D<<24 \| M<<16 \| S<<8 \| T` – requesting device, menu (1 main, 8 binary), slot, track type (1 rekordbox) |
//! | menu request | `→ SUCCESS [kind, count]` (`count = 0xffffffff`: not found), then `RENDER 0x3000 [desc, offset, limit, 0, total, 0]` → `0x4001` header, `0x4101` items, `0x4201` footer; batches ≤ 64 |
//! | menu item | arg1 id/number, arg3 label 1, arg5 label 2, arg6 item type, arg7 flags, arg8 artwork id |
//! | metadata `0x2002` | 13 items: title 0x04, artist 0x07, album 0x02, duration 0x0b (seconds in arg1), tempo 0x0d (BPM×100 in arg1), comment 0x23, key 0x0f, rating 0x0a, colour 0x13, genre 0x06, date added 0x2e, bitrate 0x10, label 0x0e |
//! | beat grid `0x2204` → `0x4602` | blob at arg 3: 20-byte prefix, then 16-byte LE entries `u16 beat-in-bar, u16 tempo×100, u32 time ms, 8×ff` |
//! | cue points `0x2104` → `0x4702` | first blob: 0x24-byte records `u16 order, u16 hot cue (0 = memory), u32, u32, u32 frame (150/s)`; second blob: LE `(u32 time ms, u32 loop ms)` pairs |
//! | waveform preview `0x2004` → `0x4402` | request `[desc, 3, track id, 0, (omitted blob)]`; blob: 400 × (height, whiteness) + 100-byte tiny waveform |
//! | analysis tag `0x2c04` → `0x4f02` | **unverified**: request `[desc, track id, tag fourcc, file extension]` with both four-character codes read as little-endian u32 (`"PSSI"` → `0x49535350`, `"EXT\0"` → `0x00545845`); reply blob at arg 3 = the raw tag as stored in the file. Message types confirmed by `prolink-proto`; the argument layout is from memory of the open-source literature and could not be cross-checked here |
//!
//! ## Requesting device number
//!
//! Players only answer requests whose descriptor names a device number 1–4.
//! SYNC CORE therefore uses a number in 1–4 that is **not** present on the
//! network (see [`choose_requesting_device`]); with four real players present
//! it borrows the number of a player other than the one being asked. This is
//! the documented practice of the open-source tools; it is **not yet verified
//! against hardware in this repository**.

use sc_track::{BeatGrid, Cue, CueKind, GridBeat, TrackMeta, WaveformPreview};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::time::Duration;

pub const MAGIC: u32 = 0x8723_49ae;
pub const PORT_QUERY_PORT: u16 = 12523;
pub const DEFAULT_PORT: u16 = 1051;
pub const PORT_QUERY: [u8; 19] = [
    0x00, 0x00, 0x00, 0x0f, b'R', b'e', b'm', b'o', b't', b'e', b'D', b'B', b'S', b'e', b'r', b'v',
    b'e', b'r', 0x00,
];
pub const PREAMBLE: [u8; 5] = [0x11, 0x00, 0x00, 0x00, 0x01];
pub const SETUP_TXID: u32 = 0xffff_fffe;
pub const FIRST_TXID: u32 = 0x0380_0001;
pub const NOT_FOUND: u32 = 0xffff_ffff;
pub const MAX_BATCH: u32 = 64;
const MAX_ARGS: usize = 12;
const MAX_BLOB: usize = 16 * 1024 * 1024;
const MAX_STRING_CHARS: usize = 64 * 1024;

pub mod kind {
    pub const INTRODUCE: u16 = 0x0000;
    pub const MENU_CLOSE: u16 = 0x0001;
    pub const DISCONNECT: u16 = 0x0100;
    pub const GET_METADATA: u16 = 0x2002;
    pub const GET_WAVEFORM_PREVIEW: u16 = 0x2004;
    pub const GET_CUE_POINTS: u16 = 0x2104;
    pub const GET_BEAT_GRID: u16 = 0x2204;
    pub const GET_ANALYSIS_TAG: u16 = 0x2c04;
    pub const ANALYSIS_TAG: u16 = 0x4f02;
    pub const RENDER_MENU: u16 = 0x3000;
    pub const SUCCESS: u16 = 0x4000;
    pub const MENU_HEADER: u16 = 0x4001;
    pub const ERROR: u16 = 0x4003;
    pub const MENU_ITEM: u16 = 0x4101;
    pub const MENU_FOOTER: u16 = 0x4201;
    pub const WAVEFORM_PREVIEW: u16 = 0x4402;
    pub const BEAT_GRID: u16 = 0x4602;
    pub const CUE_POINTS: u16 = 0x4702;
}

pub mod item {
    pub const ALBUM: u32 = 0x02;
    pub const TITLE: u32 = 0x04;
    pub const GENRE: u32 = 0x06;
    pub const ARTIST: u32 = 0x07;
    pub const RATING: u32 = 0x0a;
    pub const DURATION: u32 = 0x0b;
    pub const TEMPO: u32 = 0x0d;
    pub const LABEL: u32 = 0x0e;
    pub const KEY: u32 = 0x0f;
    pub const BITRATE: u32 = 0x10;
    pub const COLOR: u32 = 0x13;
    pub const COMMENT: u32 = 0x23;
    pub const DATE_ADDED: u32 = 0x2e;
}

pub const MENU_MAIN: u8 = 0x01;
pub const MENU_BINARY: u8 = 0x08;
pub const TRACK_TYPE_REKORDBOX: u8 = 0x01;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("truncated message")]
    Truncated,
    #[error("protocol: {0}")]
    Protocol(String),
    #[error("player refused: {0}")]
    Refused(String),
}

pub type Result<T> = std::result::Result<T, DbError>;

// ---------------------------------------------------------------- fields ---

#[derive(Debug, Clone, PartialEq)]
pub enum Field {
    U8(u8),
    U16(u16),
    U32(u32),
    Blob(Vec<u8>),
    Str(String),
}

impl Field {
    fn arg_tag(&self) -> u8 {
        match self {
            Field::Str(_) => 0x02,
            Field::Blob(_) => 0x03,
            _ => 0x06,
        }
    }
    pub fn number(&self) -> Option<u32> {
        match self {
            Field::U8(v) => Some(*v as u32),
            Field::U16(v) => Some(*v as u32),
            Field::U32(v) => Some(*v),
            _ => None,
        }
    }
    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Field::U8(v) => {
                out.push(0x0f);
                out.push(*v);
            }
            Field::U16(v) => {
                out.push(0x10);
                out.extend_from_slice(&v.to_be_bytes());
            }
            Field::U32(v) => {
                out.push(0x11);
                out.extend_from_slice(&v.to_be_bytes());
            }
            Field::Blob(b) => {
                out.push(0x14);
                out.extend_from_slice(&(b.len() as u32).to_be_bytes());
                out.extend_from_slice(b);
            }
            Field::Str(s) => {
                let units: Vec<u16> = s.encode_utf16().collect();
                out.push(0x26);
                out.extend_from_slice(&((units.len() + 1) as u32).to_be_bytes());
                for u in units {
                    out.extend_from_slice(&u.to_be_bytes());
                }
                out.extend_from_slice(&[0, 0]);
            }
        }
    }
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or(DbError::Truncated)?;
        let s = self.buf.get(self.pos..end).ok_or(DbError::Truncated)?;
        self.pos = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn field(&mut self) -> Result<Field> {
        let tag = self.u8()?;
        Ok(match tag {
            0x0f => Field::U8(self.u8()?),
            0x10 => Field::U16(self.u16()?),
            0x11 => Field::U32(self.u32()?),
            0x14 => {
                let len = self.u32()? as usize;
                if len > MAX_BLOB {
                    return Err(DbError::Protocol(format!("blob of {len} bytes")));
                }
                Field::Blob(self.take(len)?.to_vec())
            }
            0x26 => {
                let chars = self.u32()? as usize;
                if chars > MAX_STRING_CHARS {
                    return Err(DbError::Protocol(format!("string of {chars} chars")));
                }
                let bytes = self.take(chars * 2)?;
                let mut units: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| u16::from_be_bytes([p[0], p[1]]))
                    .collect();
                // The count includes the terminator; real players do not
                // always write it as NUL, so drop the last unit by position.
                units.pop();
                Field::Str(String::from_utf16_lossy(&units))
            }
            t => return Err(DbError::Protocol(format!("unknown field tag {t:#04x}"))),
        })
    }
}

// --------------------------------------------------------------- message ---

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub txid: u32,
    pub kind: u16,
    pub args: Vec<Field>,
}

impl Message {
    pub fn new(txid: u32, kind: u16, args: Vec<Field>) -> Self {
        Self { txid, kind, args }
    }

    pub fn number(&self, i: usize) -> Option<u32> {
        self.args.get(i)?.number()
    }
    pub fn text(&self, i: usize) -> Option<&str> {
        match self.args.get(i)? {
            Field::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn blob(&self, i: usize) -> Option<&[u8]> {
        match self.args.get(i)? {
            Field::Blob(b) => Some(b),
            _ => None,
        }
    }
    pub fn blobs(&self) -> impl Iterator<Item = &[u8]> {
        self.args.iter().filter_map(|a| match a {
            Field::Blob(b) => Some(b.as_slice()),
            _ => None,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        Field::U32(MAGIC).write(&mut out);
        Field::U32(self.txid).write(&mut out);
        Field::U16(self.kind).write(&mut out);
        let n = self.args.len().min(MAX_ARGS);
        Field::U8(n as u8).write(&mut out);
        let mut tags = [0u8; MAX_ARGS];
        for (t, a) in tags.iter_mut().zip(&self.args) {
            *t = a.arg_tag();
        }
        Field::Blob(tags.to_vec()).write(&mut out);
        let mut prev = 1u32;
        for a in self.args.iter().take(n) {
            let omitted = matches!(a, Field::Blob(b) if b.is_empty()) && prev == 0;
            if !omitted {
                a.write(&mut out);
            }
            prev = if omitted { 1 } else { a.number().unwrap_or(1) };
        }
        out
    }

    /// Decode one message from the start of `buf`; returns it and the bytes
    /// consumed. [`DbError::Truncated`] means "wait for more data".
    pub fn decode(buf: &[u8]) -> Result<(Message, usize)> {
        let mut c = Cursor { buf, pos: 0 };
        let magic = c.field()?;
        if magic != Field::U32(MAGIC) {
            return Err(DbError::Protocol(format!("bad magic {magic:?}")));
        }
        let txid = match c.field()? {
            Field::U32(v) => v,
            f => return Err(DbError::Protocol(format!("txid {f:?}"))),
        };
        let kind = match c.field()? {
            Field::U16(v) => v,
            f => return Err(DbError::Protocol(format!("kind {f:?}"))),
        };
        let count = match c.field()? {
            Field::U8(v) => v as usize,
            f => return Err(DbError::Protocol(format!("count {f:?}"))),
        };
        if count > MAX_ARGS {
            return Err(DbError::Protocol(format!("{count} arguments")));
        }
        let tags = match c.field()? {
            Field::Blob(b) if b.len() == MAX_ARGS => b,
            f => return Err(DbError::Protocol(format!("arg tags {f:?}"))),
        };
        let mut args = Vec::with_capacity(count);
        let mut prev = 1u32;
        for &tag in tags.iter().take(count) {
            if tag == 0x03 && prev == 0 {
                args.push(Field::Blob(Vec::new()));
                prev = 1;
                continue;
            }
            let f = c.field()?;
            prev = f.number().unwrap_or(1);
            args.push(f);
        }
        Ok((Message { txid, kind, args }, c.pos))
    }
}

/// Descriptor argument `D<<24 | M<<16 | S<<8 | T`.
pub fn descriptor(requesting_device: u8, menu: u8, slot: u8, track_type: u8) -> u32 {
    (requesting_device as u32) << 24 | (menu as u32) << 16 | (slot as u32) << 8 | track_type as u32
}

/// Pick the device number to put in requests to `target`: the lowest of 1–4
/// not present on the network; else (four players present) any of 1–4 other
/// than `target`.
pub fn choose_requesting_device(present: &[u8], target: u8) -> u8 {
    (1..=4u8)
        .find(|n| !present.contains(n))
        .or_else(|| (1..=4u8).find(|&n| n != target))
        .unwrap_or(1)
}

// ------------------------------------------------------------- menu item ---

#[derive(Debug, Clone, PartialEq)]
pub struct MenuItem {
    pub number: u32,
    pub label1: String,
    pub label2: String,
    pub item_type: u32,
    pub artwork_id: u32,
}

impl MenuItem {
    pub fn from_message(m: &Message) -> Option<Self> {
        if m.kind != kind::MENU_ITEM {
            return None;
        }
        Some(Self {
            number: m.number(1)?,
            label1: m.text(3).unwrap_or_default().to_string(),
            label2: m.text(5).unwrap_or_default().to_string(),
            item_type: m.number(6)? & 0xffff,
            artwork_id: m.number(8).unwrap_or(0),
        })
    }
}

/// Assemble [`TrackMeta`] from metadata menu items (by item type, not order).
pub fn meta_from_items(rekordbox_id: u32, items: &[MenuItem]) -> TrackMeta {
    let mut m = TrackMeta {
        rekordbox_id,
        ..Default::default()
    };
    for it in items {
        match it.item_type {
            item::TITLE => m.title = it.label1.clone(),
            item::ARTIST => m.artist = it.label1.clone(),
            item::ALBUM => m.album = it.label1.clone(),
            item::GENRE => m.genre = it.label1.clone(),
            item::LABEL => m.label = it.label1.clone(),
            item::COMMENT => m.comment = it.label1.clone(),
            item::KEY => m.key = it.label1.clone(),
            item::DURATION => m.duration_s = it.number,
            item::TEMPO => m.tempo = it.number as f64 / 100.0,
            _ => {}
        }
    }
    m
}

// ------------------------------------------------------- binary payloads ---

/// Parse a `0x4602` beat-grid blob.
pub fn parse_beat_grid(blob: &[u8]) -> Option<BeatGrid> {
    let body = blob.get(20..)?;
    let beats: Vec<GridBeat> = body
        .as_chunks::<16>()
        .0
        .iter()
        .map(|e| GridBeat {
            beat_in_bar: u16::from_le_bytes([e[0], e[1]]) as u8,
            tempo_x100: u16::from_le_bytes([e[2], e[3]]),
            time_ms: u32::from_le_bytes([e[4], e[5], e[6], e[7]]),
        })
        .collect();
    if beats.is_empty() {
        None
    } else {
        Some(BeatGrid::new(beats))
    }
}

/// Parse a `0x4702` cue-point reply.
pub fn parse_cue_points(m: &Message) -> Vec<Cue> {
    let blobs: Vec<&[u8]> = m.blobs().collect();
    let Some(records) = blobs.first() else {
        return Vec::new();
    };
    let times = blobs.get(1).copied().unwrap_or_default();
    records
        .as_chunks::<0x24>()
        .0
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let hot = u16::from_le_bytes([r[2], r[3]]);
            let frame = u32::from_le_bytes([r[12], r[13], r[14], r[15]]);
            let (time_ms, loop_ms) = match times.get(i * 8..i * 8 + 8) {
                Some(t) => (
                    u32::from_le_bytes([t[0], t[1], t[2], t[3]]),
                    u32::from_le_bytes([t[4], t[5], t[6], t[7]]),
                ),
                None => ((frame as u64 * 1000 / 150) as u32, 0),
            };
            Cue {
                kind: if loop_ms > 0 {
                    CueKind::Loop
                } else if hot > 0 {
                    CueKind::Hot
                } else {
                    CueKind::Memory
                },
                hot_cue: hot.min(255) as u8,
                time_ms,
                loop_end_ms: (loop_ms > 0).then_some(loop_ms),
                comment: String::new(),
                color: None,
            }
        })
        .collect()
}

/// Parse a `0x4402` preview-waveform blob.
pub fn parse_waveform_preview(blob: &[u8]) -> Option<WaveformPreview> {
    if blob.len() < 800 {
        return None;
    }
    let mut w = WaveformPreview::default();
    for p in blob[..800].as_chunks::<2>().0 {
        w.heights.push(p[0] & 0x1f);
        w.whiteness.push(p[1] & 0x07);
    }
    Some(w)
}

// ---------------------------------------------------------------- client ---

pub struct DbClient {
    stream: TcpStream,
    buf: Vec<u8>,
    txid: u32,
    device: u8,
    pub server_device: u8,
}

impl DbClient {
    /// Ask `ip` which port its dbserver listens on.
    pub fn query_port(ip: IpAddr, timeout: Duration) -> Result<u16> {
        Self::query_port_at(SocketAddr::new(ip, PORT_QUERY_PORT), timeout)
    }

    pub fn query_port_at(addr: SocketAddr, timeout: Duration) -> Result<u16> {
        let mut s = TcpStream::connect_timeout(&addr, timeout)?;
        s.set_read_timeout(Some(timeout))?;
        s.set_write_timeout(Some(timeout))?;
        s.write_all(&PORT_QUERY)?;
        let mut a = [0u8; 2];
        s.read_exact(&mut a)?;
        match u16::from_be_bytes(a) {
            0 => Err(DbError::Refused("port query answered 0".into())),
            p => Ok(p),
        }
    }

    /// Port query, connect, preamble exchange, `INTRODUCE`.
    pub fn connect(ip: IpAddr, requesting_device: u8, timeout: Duration) -> Result<Self> {
        Self::connect_via(ip, PORT_QUERY_PORT, requesting_device, timeout)
    }

    /// As [`DbClient::connect`] with a non-standard port-query port
    /// (simulator / tests). Falls back to port 1051 if the query fails.
    pub fn connect_via(
        ip: IpAddr,
        query_port: u16,
        requesting_device: u8,
        timeout: Duration,
    ) -> Result<Self> {
        let port =
            Self::query_port_at(SocketAddr::new(ip, query_port), timeout).unwrap_or(DEFAULT_PORT);
        Self::connect_at(SocketAddr::new(ip, port), requesting_device, timeout)
    }

    pub fn connect_at(addr: SocketAddr, requesting_device: u8, timeout: Duration) -> Result<Self> {
        let stream = TcpStream::connect_timeout(&addr, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        stream.set_nodelay(true)?;
        let mut c = Self {
            stream,
            buf: Vec::with_capacity(16 * 1024),
            txid: FIRST_TXID,
            device: requesting_device,
            server_device: 0,
        };
        let mut hello = PREAMBLE.to_vec();
        hello.extend(
            Message::new(
                SETUP_TXID,
                kind::INTRODUCE,
                vec![Field::U32(requesting_device as u32)],
            )
            .encode(),
        );
        c.stream.write_all(&hello)?;
        while c.buf.len() < PREAMBLE.len() {
            c.fill()?;
        }
        if c.buf[..5] != PREAMBLE {
            return Err(DbError::Protocol("peer did not send the preamble".into()));
        }
        c.buf.drain(..5);
        let reply = c.recv()?;
        if reply.txid != SETUP_TXID || reply.kind != kind::SUCCESS {
            return Err(DbError::Refused(format!("introduce answered {reply:?}")));
        }
        c.server_device = reply.number(1).unwrap_or(0) as u8;
        Ok(c)
    }

    fn fill(&mut self) -> Result<()> {
        let mut chunk = [0u8; 8192];
        let n = self.stream.read(&mut chunk)?;
        if n == 0 {
            return Err(DbError::Io(std::io::ErrorKind::UnexpectedEof.into()));
        }
        self.buf.extend_from_slice(&chunk[..n]);
        Ok(())
    }

    fn recv(&mut self) -> Result<Message> {
        loop {
            match Message::decode(&self.buf) {
                Ok((m, used)) => {
                    self.buf.drain(..used);
                    return Ok(m);
                }
                Err(DbError::Truncated) => self.fill()?,
                Err(e) => return Err(e),
            }
        }
    }

    fn next_txid(&mut self) -> u32 {
        let t = self.txid;
        self.txid = self.txid.wrapping_add(1);
        t
    }

    fn request(&mut self, kind_: u16, args: Vec<Field>) -> Result<Message> {
        let txid = self.next_txid();
        self.stream
            .write_all(&Message::new(txid, kind_, args).encode())?;
        let reply = self.recv()?;
        if reply.txid != txid {
            return Err(DbError::Protocol(format!(
                "reply txid {:#x} for request {txid:#x}",
                reply.txid
            )));
        }
        if reply.kind == kind::ERROR {
            return Err(DbError::Refused(format!("{kind_:#06x} answered ERROR")));
        }
        Ok(reply)
    }

    /// Issue a menu request and page through its rows.
    pub fn menu(&mut self, kind_: u16, desc: u32, extra: &[u32]) -> Result<Vec<MenuItem>> {
        let mut args = vec![Field::U32(desc)];
        args.extend(extra.iter().map(|&v| Field::U32(v)));
        let reply = self.request(kind_, args)?;
        if reply.kind != kind::SUCCESS {
            return Err(DbError::Refused(format!(
                "{kind_:#06x} answered {:#06x}",
                reply.kind
            )));
        }
        let count = reply.number(1).unwrap_or(0);
        if count == NOT_FOUND || count == 0 {
            return Ok(Vec::new());
        }
        let mut items = Vec::with_capacity(count as usize);
        let mut offset = 0;
        while offset < count {
            let limit = MAX_BATCH.min(count - offset);
            let txid = self.next_txid();
            let render = Message::new(
                txid,
                kind::RENDER_MENU,
                vec![
                    Field::U32(desc),
                    Field::U32(offset),
                    Field::U32(limit),
                    Field::U32(0),
                    Field::U32(count),
                    Field::U32(0),
                ],
            );
            self.stream.write_all(&render.encode())?;
            loop {
                let m = self.recv()?;
                if m.txid != txid {
                    return Err(DbError::Protocol("render reply out of sequence".into()));
                }
                match m.kind {
                    kind::MENU_HEADER => {}
                    kind::MENU_FOOTER => break,
                    kind::MENU_ITEM => items.extend(MenuItem::from_message(&m)),
                    kind::ERROR => return Err(DbError::Refused("render refused".into())),
                    _ => {}
                }
            }
            offset += limit;
        }
        Ok(items)
    }

    pub fn metadata(&mut self, slot: u8, track_id: u32) -> Result<TrackMeta> {
        let d = descriptor(self.device, MENU_MAIN, slot, TRACK_TYPE_REKORDBOX);
        let items = self.menu(kind::GET_METADATA, d, &[track_id])?;
        if items.is_empty() {
            return Err(DbError::Refused(format!(
                "no metadata for track {track_id}"
            )));
        }
        Ok(meta_from_items(track_id, &items))
    }

    pub fn beat_grid(&mut self, slot: u8, track_id: u32) -> Result<Option<BeatGrid>> {
        let d = descriptor(self.device, MENU_BINARY, slot, TRACK_TYPE_REKORDBOX);
        let r = self.request(
            kind::GET_BEAT_GRID,
            vec![Field::U32(d), Field::U32(track_id)],
        )?;
        Ok(r.blob(3)
            .or_else(|| r.blobs().next())
            .and_then(parse_beat_grid))
    }

    pub fn cue_points(&mut self, slot: u8, track_id: u32) -> Result<Vec<Cue>> {
        let d = descriptor(self.device, MENU_BINARY, slot, TRACK_TYPE_REKORDBOX);
        let r = self.request(
            kind::GET_CUE_POINTS,
            vec![Field::U32(d), Field::U32(track_id)],
        )?;
        Ok(parse_cue_points(&r))
    }

    pub fn waveform_preview(&mut self, slot: u8, track_id: u32) -> Result<Option<WaveformPreview>> {
        let d = descriptor(self.device, MENU_BINARY, slot, TRACK_TYPE_REKORDBOX);
        let r = self.request(
            kind::GET_WAVEFORM_PREVIEW,
            vec![
                Field::U32(d),
                Field::U32(3),
                Field::U32(track_id),
                Field::U32(0),
                Field::Blob(Vec::new()),
            ],
        )?;
        Ok(r.blob(3)
            .or_else(|| r.blobs().find(|b| !b.is_empty()))
            .and_then(parse_waveform_preview))
    }

    /// Raw analysis tag (e.g. `PSSI` from the `EXT` file). **Unverified
    /// argument layout** – see the module table. `Ok(None)` if the player
    /// has no such tag.
    pub fn analysis_tag(
        &mut self,
        slot: u8,
        track_id: u32,
        tag: &[u8; 4],
        ext: &[u8; 3],
    ) -> Result<Option<Vec<u8>>> {
        let d = descriptor(self.device, MENU_BINARY, slot, TRACK_TYPE_REKORDBOX);
        let ext4 = [ext[0], ext[1], ext[2], 0];
        let r = self.request(
            kind::GET_ANALYSIS_TAG,
            vec![
                Field::U32(d),
                Field::U32(track_id),
                Field::U32(u32::from_le_bytes(*tag)),
                Field::U32(u32::from_le_bytes(ext4)),
            ],
        )?;
        Ok(r.blob(3)
            .or_else(|| r.blobs().find(|b| !b.is_empty()))
            .filter(|b| !b.is_empty())
            .map(<[u8]>::to_vec))
    }

    /// Song-structure phrases via the analysis-tag request (best effort).
    pub fn phrases(
        &mut self,
        slot: u8,
        track_id: u32,
    ) -> Result<Option<(sc_track::PhraseMood, Vec<sc_track::Phrase>)>> {
        let Some(blob) = self.analysis_tag(slot, track_id, b"PSSI", b"EXT")? else {
            return Ok(None);
        };
        Ok(sc_rekordbox::anlz::parse_blob(&blob)
            .and_then(|d| Some((d.mood?, d.phrases)).filter(|(_, p)| !p.is_empty())))
    }

    /// Everything the show engine needs about one loaded track. Metadata is
    /// required; grid, cues, waveform and phrases are best effort.
    pub fn track_data(&mut self, slot: u8, track_id: u32) -> Result<sc_track::TrackData> {
        let meta = self.metadata(slot, track_id)?;
        let grid = self.beat_grid(slot, track_id).ok().flatten();
        let cues = self.cue_points(slot, track_id).unwrap_or_default();
        let waveform = self.waveform_preview(slot, track_id).ok().flatten();
        let (mood, phrases) = match self.phrases(slot, track_id) {
            Ok(Some((m, p))) => (Some(m), p),
            _ => (None, Vec::new()),
        };
        Ok(sc_track::TrackData {
            meta,
            grid,
            cues,
            waveform,
            phrases,
            mood,
            source: "dbserver".into(),
        })
    }

    pub fn disconnect(mut self) {
        let _ = self
            .stream
            .write_all(&Message::new(SETUP_TXID, kind::DISCONNECT, vec![]).encode());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_query_bytes() {
        assert_eq!(&PORT_QUERY[4..18], b"RemoteDBServer");
        assert_eq!(PORT_QUERY[3] as usize, 15);
    }

    #[test]
    fn introduce_encoding_is_exact() {
        let m = Message::new(SETUP_TXID, kind::INTRODUCE, vec![Field::U32(3)]);
        let bytes = m.encode();
        let expected: Vec<u8> = [
            &[0x11, 0x87, 0x23, 0x49, 0xae][..],
            &[0x11, 0xff, 0xff, 0xff, 0xfe],
            &[0x10, 0x00, 0x00],
            &[0x0f, 0x01],
            &[
                0x14, 0x00, 0x00, 0x00, 0x0c, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
            &[0x11, 0x00, 0x00, 0x00, 0x03],
        ]
        .concat();
        assert_eq!(bytes, expected);
        let (back, used) = Message::decode(&bytes).unwrap();
        assert_eq!(used, bytes.len());
        assert_eq!(back, m);
    }

    #[test]
    fn strings_count_characters_with_nul() {
        let m = Message::new(1, kind::MENU_ITEM, vec![Field::Str("abc".into())]);
        let b = m.encode();
        let tail = &b[b.len() - 13..];
        assert_eq!(tail, &[0x26, 0, 0, 0, 4, 0, b'a', 0, b'b', 0, b'c', 0, 0]);
        assert_eq!(Message::decode(&b).unwrap().0, m);
    }

    #[test]
    fn zero_length_blob_after_zero_is_omitted() {
        let m = Message::new(
            7,
            kind::GET_WAVEFORM_PREVIEW,
            vec![
                Field::U32(1),
                Field::U32(3),
                Field::U32(42),
                Field::U32(0),
                Field::Blob(Vec::new()),
            ],
        );
        let b = m.encode();
        // header 32 bytes + four u32 fields; no blob field on the wire
        assert_eq!(b.len(), 5 + 5 + 3 + 2 + 17 + 4 * 5);
        assert_eq!(b[14], 0x05, "five arguments declared");
        assert_eq!(b[24], 0x03, "fifth argument tag is blob");
        let (back, used) = Message::decode(&b).unwrap();
        assert_eq!(used, b.len());
        assert_eq!(back, m);
    }

    #[test]
    fn truncated_is_reported() {
        let b = Message::new(1, kind::SUCCESS, vec![Field::U32(1), Field::U32(2)]).encode();
        for cut in 0..b.len() {
            assert!(matches!(
                Message::decode(&b[..cut]),
                Err(DbError::Truncated)
            ));
        }
    }

    #[test]
    fn descriptor_layout() {
        assert_eq!(descriptor(5, 1, 3, 1), 0x0501_0301);
    }

    #[test]
    fn requesting_device_choice() {
        assert_eq!(choose_requesting_device(&[1, 2], 1), 3);
        assert_eq!(choose_requesting_device(&[1, 2, 3, 4], 1), 2);
        assert_eq!(choose_requesting_device(&[2, 3, 4, 5, 6], 2), 1);
    }

    #[test]
    fn beat_grid_blob() {
        let mut blob = vec![0u8; 20];
        for (i, t) in [(1u16, 500u32), (2, 1000), (3, 1500)] {
            blob.extend_from_slice(&i.to_le_bytes());
            blob.extend_from_slice(&12000u16.to_le_bytes());
            blob.extend_from_slice(&t.to_le_bytes());
            blob.extend_from_slice(&[0xff; 8]);
        }
        let g = parse_beat_grid(&blob).unwrap();
        assert_eq!(g.len(), 3);
        assert_eq!(g.time_ms(2), Some(1000));
        assert_eq!(g.tempo_at(1), Some(120.0));
        assert_eq!(g.beats[2].beat_in_bar, 3);
    }
}
