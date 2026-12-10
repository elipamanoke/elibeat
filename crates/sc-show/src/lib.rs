//! # sc-show – track-bound show programming
//!
//! The functions DJs use Beat Link Trigger for, built into SYNC CORE:
//!
//! * **Show cues** – a beat range of one specific track (bound by
//!   [`sc_track::TrackMeta::signature`]) with actions on
//!   *entered* (playhead moved into the range), *started* (playing inside it),
//!   *beat* (every beat played inside it), *ended* (stopped playing or left
//!   while playing) and *exited*.
//! * **Phrase triggers** – react to rekordbox song-structure phrases
//!   (intro, up, down, chorus, verse, bridge, outro) and phrase fill-ins on
//!   any track that has phrase analysis.
//! * **Track triggers** – react to a matching track being loaded, starting,
//!   stopping or being unloaded.
//!
//! All three can be restricted to a player, to the tempo master, or to
//! players that are on air. Actions are the same [`Action`]s as clock rules
//! (OSC, MIDI, DMX) and may use player templates
//! ([`sc_events::ArgValue::TrackTitle`], `PhraseKind`, …).
//!
//! The engine is driven by [`PlayerInput`]s (one per player, built from DJ
//! Link status + the track data of the loaded track) and is purely
//! deterministic: no I/O, no clocks of its own. Events are stamped with the
//! receive time of the beat packet that advanced the player
//! (`beat_at_ns`), otherwise with `now`.

use sc_events::Action;
use sc_events::{PlayerCtx, Scheduled, expand_with};
use sc_track::TrackData;
use sc_types::{ClockSnapshot, MonoNs};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "type", content = "player", rename_all = "snake_case")]
pub enum PlayerFilter {
    #[default]
    Any,
    /// Only the current tempo master.
    Master,
    /// Only players whose channel is on air (needs a DJM that reports it).
    OnAir,
    /// Only this player number.
    Player(u8),
}

impl PlayerFilter {
    fn ok(&self, p: &PlayerInput) -> bool {
        match self {
            PlayerFilter::Any => true,
            PlayerFilter::Master => p.master,
            PlayerFilter::OnAir => p.on_air,
            PlayerFilter::Player(n) => p.player == *n,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum TrackMatch {
    #[default]
    Any,
    /// Exact track signature (see `TrackMeta::signature`).
    Signature(String),
    /// Case-insensitive substring of the title.
    TitleContains(String),
    ArtistContains(String),
    GenreContains(String),
}

impl TrackMatch {
    fn ok(&self, t: &TrackData, sig: &str) -> bool {
        let has = |hay: &str, needle: &str| hay.to_lowercase().contains(&needle.to_lowercase());
        match self {
            TrackMatch::Any => true,
            TrackMatch::Signature(s) => s == sig,
            TrackMatch::TitleContains(s) => has(&t.meta.title, s),
            TrackMatch::ArtistContains(s) => has(&t.meta.artist, s),
            TrackMatch::GenreContains(s) => has(&t.meta.genre, s),
        }
    }
}

/// A cue bound to a beat range of one track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowCue {
    pub id: String,
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Track signature this cue belongs to.
    pub track: String,
    /// First beat (from 1, inclusive).
    pub start_beat: u32,
    /// End beat (exclusive).
    pub end_beat: u32,
    #[serde(default)]
    pub filter: PlayerFilter,
    #[serde(default)]
    pub entered: Vec<Action>,
    #[serde(default)]
    pub started: Vec<Action>,
    #[serde(default)]
    pub beat: Vec<Action>,
    #[serde(default)]
    pub ended: Vec<Action>,
    #[serde(default)]
    pub exited: Vec<Action>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhraseTrigger {
    pub id: String,
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Phrase kinds to react to ("intro", "up", "down", "chorus", "verse1",
    /// "bridge", "outro"; a prefix like "verse" matches all verses). Empty =
    /// every phrase.
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub filter: PlayerFilter,
    #[serde(default)]
    pub track: TrackMatch,
    /// Phrase begins while playing (or playback starts inside it).
    #[serde(default)]
    pub started: Vec<Action>,
    /// Every beat played inside the phrase.
    #[serde(default)]
    pub beat: Vec<Action>,
    /// The phrase's fill-in begins.
    #[serde(default)]
    pub fill: Vec<Action>,
    /// Playback leaves the phrase or stops.
    #[serde(default)]
    pub ended: Vec<Action>,
}

impl PhraseTrigger {
    fn matches_kind(&self, kind: &str) -> bool {
        self.kinds.is_empty() || self.kinds.iter().any(|k| kind.starts_with(k.as_str()))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackTrigger {
    pub id: String,
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub filter: PlayerFilter,
    #[serde(default)]
    pub track: TrackMatch,
    #[serde(default)]
    pub loaded: Vec<Action>,
    #[serde(default)]
    pub started: Vec<Action>,
    #[serde(default)]
    pub stopped: Vec<Action>,
    #[serde(default)]
    pub unloaded: Vec<Action>,
}

fn yes() -> bool {
    true
}

/// Everything a show consists of; stored in the engine configuration.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Show {
    #[serde(default)]
    pub cues: Vec<ShowCue>,
    #[serde(default)]
    pub phrase_triggers: Vec<PhraseTrigger>,
    #[serde(default)]
    pub track_triggers: Vec<TrackTrigger>,
}

impl Show {
    pub fn validate(&self) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        for id in self
            .cues
            .iter()
            .map(|c| &c.id)
            .chain(self.phrase_triggers.iter().map(|t| &t.id))
            .chain(self.track_triggers.iter().map(|t| &t.id))
        {
            if id.is_empty() || !ids.insert(id.clone()) {
                return Err(format!("show: empty or duplicate id '{id}'"));
            }
        }
        for c in &self.cues {
            if c.end_beat <= c.start_beat || c.start_beat == 0 {
                return Err(format!(
                    "show cue '{}': beats {}..{} invalid (from 1, end exclusive)",
                    c.id, c.start_beat, c.end_beat
                ));
            }
        }
        Ok(())
    }

    /// All output ids referenced by actions.
    pub fn outputs(&self) -> BTreeSet<String> {
        let mut s = BTreeSet::new();
        let mut add = |v: &[Action]| {
            for a in v {
                s.insert(a.output().to_string());
            }
        };
        for c in &self.cues {
            for v in [&c.entered, &c.started, &c.beat, &c.ended, &c.exited] {
                add(v);
            }
        }
        for t in &self.phrase_triggers {
            for v in [&t.started, &t.beat, &t.fill, &t.ended] {
                add(v);
            }
        }
        for t in &self.track_triggers {
            for v in [&t.loaded, &t.started, &t.stopped, &t.unloaded] {
                add(v);
            }
        }
        s
    }
}

/// State of one player as the show engine needs it.
#[derive(Debug, Clone, Default)]
pub struct PlayerInput {
    pub player: u8,
    pub track: Option<Arc<TrackData>>,
    /// Beat number within the track (from 1), if known.
    pub beat: Option<u32>,
    /// Receive time of the beat packet that produced `beat` (if it came from
    /// a beat packet rather than a status packet).
    pub beat_at_ns: Option<MonoNs>,
    pub playing: bool,
    pub on_air: bool,
    pub master: bool,
    pub bpm: f64,
}

/// One firing, for the UI log.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShowFired {
    pub at_ns: MonoNs,
    pub player: u8,
    pub id: String,
    pub name: String,
    /// "entered", "started", "beat", "ended", "exited", "fill", "loaded",
    /// "stopped", "unloaded".
    pub event: &'static str,
    pub beat: u32,
}

#[derive(Debug, Default, Clone)]
struct PState {
    sig: Option<String>,
    beat: Option<u32>,
    playing: bool,
    /// cue index → started?
    cues: BTreeMap<usize, bool>,
    phrase: Option<usize>,
    phrase_kind: String,
    /// Phrase triggers that fired "started" for the current phrase.
    phrase_active: BTreeSet<usize>,
    /// track triggers: index → started?
    tracks: BTreeMap<usize, bool>,
}

/// Per-player summary for the UI.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PlayerShowView {
    pub player: u8,
    pub signature: Option<String>,
    pub beat: Option<u32>,
    pub phrase: Option<String>,
    pub active_cues: Vec<String>,
}

pub struct ShowEngine {
    show: Show,
    players: BTreeMap<u8, PState>,
    /// Beats further apart than this are a jump (seek, hot cue, loop) and do
    /// not fire `beat` actions for the skipped beats.
    pub max_step: u32,
    fired: Vec<ShowFired>,
}

impl ShowEngine {
    pub fn new(show: Show) -> Self {
        Self {
            show,
            players: BTreeMap::new(),
            max_step: 1,
            fired: Vec::new(),
        }
    }

    pub fn show(&self) -> &Show {
        &self.show
    }

    /// Replace the show. Active cues of the old show are ended/exited first
    /// (their actions are emitted) so nothing stays "on".
    pub fn set_show(
        &mut self,
        show: Show,
        snap: &ClockSnapshot,
        now: MonoNs,
        out: &mut Vec<Scheduled>,
    ) {
        let players: Vec<u8> = self.players.keys().copied().collect();
        for p in players {
            let input = PlayerInput {
                player: p,
                ..Default::default()
            };
            self.update(&input, snap, now, out);
        }
        self.show = show;
        self.players.clear();
    }

    /// Drain firings since the last call.
    pub fn drain_fired(&mut self, out: &mut Vec<ShowFired>) {
        out.append(&mut self.fired);
    }

    pub fn views(&self) -> Vec<PlayerShowView> {
        self.players
            .iter()
            .map(|(&p, s)| PlayerShowView {
                player: p,
                signature: s.sig.clone(),
                beat: s.beat,
                phrase: None,
                active_cues: s
                    .cues
                    .keys()
                    .filter_map(|&i| self.show.cues.get(i).map(|c| c.id.clone()))
                    .collect(),
            })
            .collect()
    }

    /// A player disappeared from the network.
    pub fn remove_player(
        &mut self,
        player: u8,
        snap: &ClockSnapshot,
        now: MonoNs,
        out: &mut Vec<Scheduled>,
    ) {
        if self.players.contains_key(&player) {
            let input = PlayerInput {
                player,
                ..Default::default()
            };
            self.update(&input, snap, now, out);
            self.players.remove(&player);
        }
    }

    /// Process the current state of one player.
    pub fn update(
        &mut self,
        p: &PlayerInput,
        snap: &ClockSnapshot,
        now: MonoNs,
        out: &mut Vec<Scheduled>,
    ) {
        let mut st = self.players.remove(&p.player).unwrap_or_default();
        let at = p
            .beat_at_ns
            .filter(|&t| t <= now && now - t < 1_000_000_000)
            .unwrap_or(now);
        let track = p.track.as_deref();
        let sig = track.map(|t| t.meta.signature());
        let beat = p.beat.filter(|_| track.is_some());
        let mut ctx = PlayerCtx {
            player: p.player,
            title: track.map(|t| t.meta.title.clone()).unwrap_or_default(),
            artist: track.map(|t| t.meta.artist.clone()).unwrap_or_default(),
            track_beat: beat.unwrap_or(0),
            bpm: p.bpm,
            phrase: String::new(),
            cue: String::new(),
            velocity: 0.0,
        };
        // A beat "advanced by one" while playing: fire per-beat actions.
        let stepped = match (st.beat, beat) {
            (Some(a), Some(b)) => b > a && b - a <= self.max_step,
            _ => false,
        };
        let new_beat = beat.is_some() && beat != st.beat;
        let track_changed = st.sig != sig;
        let mut fire = |id: &str,
                        name: &str,
                        ev: &'static str,
                        acts: &[Action],
                        ctx: &mut PlayerCtx,
                        fired: &mut Vec<ShowFired>| {
            if acts.is_empty() && ev == "beat" {
                return;
            }
            ctx.cue = name.to_string();
            for a in acts {
                expand_with(a, snap, snap.beat_number, at, id, ctx, out);
            }
            fired.push(ShowFired {
                at_ns: at,
                player: p.player,
                id: id.to_string(),
                name: name.to_string(),
                event: ev,
                beat: ctx.track_beat,
            });
        };

        // ---------------------------------------------------------- cues ---
        let mut now_in: BTreeSet<usize> = BTreeSet::new();
        if let (Some(sig), Some(b)) = (&sig, beat) {
            for (i, c) in self.show.cues.iter().enumerate() {
                if c.enabled
                    && &c.track == sig
                    && c.filter.ok(p)
                    && b >= c.start_beat
                    && b < c.end_beat
                {
                    now_in.insert(i);
                }
            }
        }
        let was: Vec<(usize, bool)> = st.cues.iter().map(|(&i, &s)| (i, s)).collect();
        for (i, started) in was {
            if !now_in.contains(&i) || track_changed {
                if let Some(c) = self.show.cues.get(i) {
                    if started {
                        fire(&c.id, &c.name, "ended", &c.ended, &mut ctx, &mut self.fired);
                    }
                    fire(
                        &c.id,
                        &c.name,
                        "exited",
                        &c.exited,
                        &mut ctx,
                        &mut self.fired,
                    );
                }
                st.cues.remove(&i);
            }
        }
        for &i in &now_in {
            let c = &self.show.cues[i];
            match st.cues.get(&i).copied() {
                None => {
                    fire(
                        &c.id,
                        &c.name,
                        "entered",
                        &c.entered,
                        &mut ctx,
                        &mut self.fired,
                    );
                    if p.playing {
                        fire(
                            &c.id,
                            &c.name,
                            "started",
                            &c.started,
                            &mut ctx,
                            &mut self.fired,
                        );
                        fire(&c.id, &c.name, "beat", &c.beat, &mut ctx, &mut self.fired);
                    }
                    st.cues.insert(i, p.playing);
                }
                Some(started) => {
                    if p.playing && !started {
                        fire(
                            &c.id,
                            &c.name,
                            "started",
                            &c.started,
                            &mut ctx,
                            &mut self.fired,
                        );
                        st.cues.insert(i, true);
                    } else if !p.playing && started {
                        fire(&c.id, &c.name, "ended", &c.ended, &mut ctx, &mut self.fired);
                        st.cues.insert(i, false);
                    }
                    if p.playing && stepped {
                        fire(&c.id, &c.name, "beat", &c.beat, &mut ctx, &mut self.fired);
                    }
                }
            }
        }

        // ------------------------------------------------------- phrases ---
        let cur_phrase = match (track, beat) {
            (Some(t), Some(b)) => t
                .phrases
                .iter()
                .position(|ph| b >= ph.start_beat && b < ph.end_beat),
            _ => None,
        };
        ctx.phrase = cur_phrase
            .and_then(|i| track?.phrases.get(i))
            .map(|ph| ph.kind.clone())
            .unwrap_or_default();
        let phrase_changed = st.phrase != cur_phrase || track_changed;
        let active: Vec<usize> = st.phrase_active.iter().copied().collect();
        if !active.is_empty() {
            let saved = std::mem::replace(&mut ctx.phrase, st.phrase_kind.clone());
            for i in active {
                let Some(tr) = self.show.phrase_triggers.get(i) else {
                    st.phrase_active.remove(&i);
                    continue;
                };
                let still = !phrase_changed && p.playing && tr.enabled && tr.filter.ok(p);
                if !still {
                    fire(
                        &tr.id,
                        &tr.name,
                        "ended",
                        &tr.ended,
                        &mut ctx,
                        &mut self.fired,
                    );
                    st.phrase_active.remove(&i);
                }
            }
            ctx.phrase = saved;
        }
        if let (Some(t), Some(pi), true) = (track, cur_phrase, p.playing) {
            let sig = sig.as_deref().unwrap_or_default();
            let ph = &t.phrases[pi];
            for (i, tr) in self.show.phrase_triggers.iter().enumerate() {
                if !(tr.enabled
                    && tr.filter.ok(p)
                    && tr.track.ok(t, sig)
                    && tr.matches_kind(&ph.kind))
                {
                    continue;
                }
                let fresh = st.phrase_active.insert(i);
                if fresh {
                    fire(
                        &tr.id,
                        &tr.name,
                        "started",
                        &tr.started,
                        &mut ctx,
                        &mut self.fired,
                    );
                }
                if fresh || stepped {
                    fire(
                        &tr.id,
                        &tr.name,
                        "beat",
                        &tr.beat,
                        &mut ctx,
                        &mut self.fired,
                    );
                    if ph.fill_start_beat.is_some() && ph.fill_start_beat == beat && new_beat {
                        fire(
                            &tr.id,
                            &tr.name,
                            "fill",
                            &tr.fill,
                            &mut ctx,
                            &mut self.fired,
                        );
                    }
                }
            }
        }
        st.phrase = cur_phrase;
        st.phrase_kind = ctx.phrase.clone();

        // -------------------------------------------------------- tracks ---
        for (i, tr) in self.show.track_triggers.iter().enumerate() {
            let matches = tr.enabled
                && tr.filter.ok(p)
                && track.is_some_and(|t| tr.track.ok(t, sig.as_deref().unwrap_or_default()));
            let mut held = st.tracks.get(&i).copied();
            if let Some(started) = held
                && (track_changed || !matches)
            {
                if started {
                    fire(
                        &tr.id,
                        &tr.name,
                        "stopped",
                        &tr.stopped,
                        &mut ctx,
                        &mut self.fired,
                    );
                }
                fire(
                    &tr.id,
                    &tr.name,
                    "unloaded",
                    &tr.unloaded,
                    &mut ctx,
                    &mut self.fired,
                );
                st.tracks.remove(&i);
                held = None;
            }
            if !matches {
                continue;
            }
            match held {
                None => {
                    fire(
                        &tr.id,
                        &tr.name,
                        "loaded",
                        &tr.loaded,
                        &mut ctx,
                        &mut self.fired,
                    );
                    if p.playing {
                        fire(
                            &tr.id,
                            &tr.name,
                            "started",
                            &tr.started,
                            &mut ctx,
                            &mut self.fired,
                        );
                    }
                }
                Some(started) if started != p.playing => {
                    let (ev, acts) = if p.playing {
                        ("started", &tr.started)
                    } else {
                        ("stopped", &tr.stopped)
                    };
                    fire(&tr.id, &tr.name, ev, acts, &mut ctx, &mut self.fired);
                }
                _ => {}
            }
            st.tracks.insert(i, p.playing);
        }

        st.sig = sig;
        st.beat = beat;
        st.playing = p.playing;
        self.players.insert(p.player, st);
    }

    /// Phrase kind currently under each player's playhead (for the UI).
    pub fn phrase_of(&self, p: &PlayerInput) -> Option<String> {
        let t = p.track.as_deref()?;
        Some(t.phrase_at(p.beat?)?.kind.clone())
    }
}

#[cfg(test)]
mod tests;
