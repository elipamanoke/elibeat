//! # sc-rekordbox – rekordbox export import
//!
//! Reads a rekordbox USB/SD export (the medium a DJ puts into the CDJs):
//!
//! * `PIONEER/rekordbox/export.pdb` via the MIT-licensed
//!   [`rekordbox-pdb`](https://crates.io/crates/rekordbox-pdb) crate
//!   (titles, artists, keys, tempo, duration, analysis-file paths);
//! * the per-track analysis files `ANLZnnnn.DAT` / `.EXT` via [`anlz`]
//!   (beat grid, memory/hot cues and loops, song-structure phrases,
//!   preview waveform).
//!
//! The result is a [`Library`] of [`sc_track::TrackData`], stored as JSON by
//! SYNC CORE. At show time a track a player loads is matched to the library by
//! its **signature** (artist, title, duration – taken from the player's
//! dbserver), so the library stays valid when the DJ re-exports to another
//! stick and rekordbox ids change.
//!
//! **Not supported:** rekordbox 7 "Device Library Plus" (`exportLibrary.db`,
//! an encrypted SQLite database) – export in the classic format as well.

pub mod anlz;

use sc_track::{TrackData, TrackMeta};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("no export.pdb found under {0}")]
    NoExport(PathBuf),
    #[error("export.pdb: {0}")]
    Pdb(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

/// Locate `export.pdb` for a medium root (or accept the file itself).
pub fn find_export(root: &Path) -> Option<PathBuf> {
    if root.is_file() {
        return Some(root.to_path_buf());
    }
    [
        "PIONEER/rekordbox/export.pdb",
        ".PIONEER/rekordbox/export.pdb",
    ]
    .iter()
    .map(|p| root.join(p))
    .find(|p| p.is_file())
}

/// Medium root for an `export.pdb` path (…/PIONEER/rekordbox/export.pdb).
fn medium_root(pdb: &Path, given: &Path) -> PathBuf {
    if given.is_dir() {
        return given.to_path_buf();
    }
    pdb.parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

fn resolve_anlz(root: &Path, analyze_path: &str) -> Vec<PathBuf> {
    let rel = analyze_path.trim_start_matches('/');
    let mut candidates = vec![root.join(rel)];
    // Exports differ in whether the folder is "PIONEER" or ".PIONEER".
    if let Some(r) = rel.strip_prefix('.') {
        candidates.push(root.join(r));
    } else {
        candidates.push(root.join(format!(".{rel}")));
    }
    candidates
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportReport {
    pub export: PathBuf,
    pub tracks: usize,
    pub with_grid: usize,
    pub with_cues: usize,
    pub with_phrases: usize,
    pub missing_analysis: usize,
    pub warnings: Vec<String>,
}

/// Read a medium's export into track data.
pub fn import_export(root: &Path) -> Result<(Vec<TrackData>, ImportReport), ImportError> {
    let pdb = find_export(root).ok_or_else(|| ImportError::NoExport(root.to_path_buf()))?;
    let base = medium_root(&pdb, root);
    let db =
        rekordbox_pdb::Database::from_file(&pdb).map_err(|e| ImportError::Pdb(e.to_string()))?;
    let artists: HashMap<u32, &str> = db.artists.iter().map(|a| (a.id, a.name.as_str())).collect();
    let albums: HashMap<u32, &str> = db.albums.iter().map(|a| (a.id, a.name.as_str())).collect();
    let keys: HashMap<u32, &str> = db.keys.iter().map(|k| (k.id, k.name.as_str())).collect();
    let genres: HashMap<u32, &str> = db.genres.iter().map(|g| (g.id, g.name.as_str())).collect();
    let labels: HashMap<u32, &str> = db.labels.iter().map(|l| (l.id, l.name.as_str())).collect();
    let mut rep = ImportReport {
        export: pdb.clone(),
        ..Default::default()
    };
    let mut out = Vec::with_capacity(db.tracks.len());
    for t in &db.tracks {
        let s =
            |m: &HashMap<u32, &str>, id: u32| m.get(&id).copied().unwrap_or_default().to_string();
        let meta = TrackMeta {
            rekordbox_id: t.id,
            title: t.title().to_string(),
            artist: s(&artists, t.artist_id),
            album: s(&albums, t.album_id),
            genre: s(&genres, t.genre_id),
            label: s(&labels, t.label_id),
            comment: t.comment().to_string(),
            key: s(&keys, t.key_id),
            duration_s: t.duration as u32,
            tempo: t.tempo as f64 / 100.0,
            path: t.file_path().to_string(),
        };
        let mut data = anlz::AnlzData::default();
        let ap = t.analyze_path();
        let mut found = false;
        if !ap.is_empty() {
            for ext in ["DAT", "EXT"] {
                let p = if ext == "DAT" {
                    ap.to_string()
                } else {
                    ap.trim_end_matches("DAT").to_string() + "EXT"
                };
                if let Some(file) = resolve_anlz(&base, &p).into_iter().find(|f| f.is_file()) {
                    found = true;
                    match std::fs::read(&file)
                        .map_err(|e| e.to_string())
                        .and_then(|b| anlz::parse(&b).map_err(|e| e.to_string()))
                    {
                        Ok(d) => data.merge(d),
                        Err(e) => rep.warnings.push(format!("{}: {e}", file.display())),
                    }
                }
            }
        }
        if !found {
            rep.missing_analysis += 1;
        }
        let td = TrackData {
            meta,
            cues: data.cues(),
            grid: data.grid,
            phrases: data.phrases,
            mood: data.mood,
            waveform: data.waveform,
            source: "usb-export".into(),
        };
        rep.with_grid += td.grid.is_some() as usize;
        rep.with_cues += (!td.cues.is_empty()) as usize;
        rep.with_phrases += (!td.phrases.is_empty()) as usize;
        out.push(td);
    }
    rep.tracks = out.len();
    Ok((out, rep))
}

/// SYNC CORE's own track library (JSON file), keyed by signature.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Library {
    pub tracks: Vec<TrackData>,
    #[serde(skip)]
    index: HashMap<String, usize>,
}

impl Library {
    pub fn load(path: &Path) -> Result<Self, ImportError> {
        let mut l: Library = serde_json::from_slice(&std::fs::read(path)?)?;
        l.reindex();
        Ok(l)
    }

    pub fn save(&self, path: &Path) -> Result<(), ImportError> {
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    fn reindex(&mut self) {
        self.index.clear();
        for (i, t) in self.tracks.iter_mut().enumerate() {
            if let Some(g) = t.grid.as_mut() {
                g.index();
            }
            self.index.insert(t.meta.signature(), i);
        }
    }

    /// Add or replace tracks (by signature). Returns (added, updated).
    pub fn merge(&mut self, tracks: Vec<TrackData>) -> (usize, usize) {
        let (mut added, mut updated) = (0, 0);
        for t in tracks {
            let sig = t.meta.signature();
            match self.index.get(&sig) {
                Some(&i) => {
                    self.tracks[i] = t;
                    updated += 1;
                }
                None => {
                    self.index.insert(sig, self.tracks.len());
                    self.tracks.push(t);
                    added += 1;
                }
            }
        }
        (added, updated)
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Find a track by signature; tolerates ±1 s duration rounding.
    pub fn find(&self, meta: &TrackMeta) -> Option<&TrackData> {
        for d in [0i64, -1, 1] {
            let dur = (meta.duration_s as i64 + d).max(0) as u32;
            let sig = sc_track::signature(&meta.title, &meta.artist, dur);
            if let Some(&i) = self.index.get(&sig) {
                return self.tracks.get(i);
            }
        }
        None
    }

    pub fn find_signature(&self, sig: &str) -> Option<&TrackData> {
        self.index.get(sig).and_then(|&i| self.tracks.get(i))
    }
}
