// Player window (loaded tracks with waveform, phrases, cues, playhead) and
// the show editor (library import, track-bound cues, phrase and track
// triggers). Everything here only edits data; timing happens in the engine.
import { useEffect, useMemo, useState } from "react";
import { api } from "../api";
import type {
  Action, EngineConfig, EngineStatus, ImportReport, PhraseTrigger, PlayerFilter, PlayerTrackView, Show, ShowCue, TrackData, TrackMeta, TrackTrigger,
} from "../types";
import { signatureOf } from "../types";

const PHRASE_COLOR: Record<string, string> = {
  intro: "#3d6fb6", up: "#c0583a", down: "#7a4fb0", chorus: "#d6a32a", outro: "#3d6fb6", bridge: "#3aa38a",
};
const phraseColor = (k: string) => PHRASE_COLOR[k] ?? (k.startsWith("verse") ? "#4a8f4a" : "#555");
const EMPTY_SHOW: Show = { cues: [], phrase_triggers: [], track_triggers: [] };

function durationMs(t: TrackData): number {
  const last = t.grid?.beats[t.grid.beats.length - 1]?.time_ms ?? 0;
  return Math.max(t.meta.duration_s * 1000, last, 1);
}
function beatMs(t: TrackData, beat: number): number | null {
  const b = t.grid?.beats;
  if (!b?.length) return null;
  if (beat >= 1 && beat <= b.length) return b[beat - 1].time_ms;
  const period = b.length > 1 ? b[1].time_ms - b[0].time_ms : 500;
  return beat < 1 ? b[0].time_ms + (beat - 1) * period : b[b.length - 1].time_ms + (beat - b.length) * period;
}
function beatAtMs(t: TrackData, ms: number): number {
  const b = t.grid?.beats ?? [];
  let lo = 0, hi = b.length;
  while (lo < hi) {
    const m = (lo + hi) >> 1;
    if (b[m].time_ms <= ms) lo = m + 1; else hi = m;
  }
  return Math.max(1, lo);
}
const fmtTime = (ms: number) => `${Math.floor(ms / 60000)}:${String(Math.floor((ms % 60000) / 1000)).padStart(2, "0")}`;

/** Waveform + phrase bands + rekordbox cues + show cues + playhead. */
export function TrackStrip({ track, positionMs, showCues = [], activeCues = [], onPick, height = 74 }: {
  track: TrackData; positionMs?: number | null; showCues?: ShowCue[]; activeCues?: string[];
  onPick?: (beat: number, what: { phrase?: TrackData["phrases"][number]; cueMs?: number }) => void; height?: number;
}) {
  const W = 800, H = height, band = 12;
  const dur = durationMs(track);
  const x = (ms: number) => (ms / dur) * W;
  const wf = track.waveform?.heights ?? [];
  const mid = band + (H - band) / 2;
  return (
    <svg className="strip" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none"
      onClick={(e) => {
        if (!onPick) return;
        const r = (e.currentTarget as SVGSVGElement).getBoundingClientRect();
        const ms = ((e.clientX - r.left) / r.width) * dur;
        const beat = beatAtMs(track, ms);
        const phrase = track.phrases.find((p) => beat >= p.start_beat && beat < p.end_beat);
        onPick(beat, { phrase });
      }}>
      <rect x={0} y={0} width={W} height={H} fill="#0d1014" />
      {track.phrases.map((p, i) => {
        const a = beatMs(track, p.start_beat), b = beatMs(track, p.end_beat);
        if (a == null || b == null) return null;
        return (
          <g key={i}>
            <rect x={x(a)} y={0} width={Math.max(1, x(b) - x(a))} height={band} fill={phraseColor(p.kind)} opacity={0.85} />
            <text x={x(a) + 3} y={9} fontSize={8} fill="#fff">{p.kind}</text>
          </g>
        );
      })}
      {wf.map((h, i) => {
        const hh = (h / 31) * ((H - band) / 2 - 2);
        const col = track.waveform?.whiteness?.[i] ?? 3;
        return <rect key={i} x={(i / wf.length) * W} y={mid - hh} width={W / wf.length + 0.3} height={hh * 2} fill={`hsl(205, 70%, ${35 + col * 6}%)`} />;
      })}
      {showCues.map((c) => {
        const a = beatMs(track, c.start_beat), b = beatMs(track, c.end_beat);
        if (a == null || b == null) return null;
        const on = activeCues.includes(c.id);
        return (
          <g key={c.id}>
            <rect x={x(a)} y={band} width={Math.max(2, x(b) - x(a))} height={H - band} fill={on ? "#ff5a28" : "#ffffff"} opacity={on ? 0.35 : 0.12} stroke={on ? "#ff5a28" : "#888"} strokeWidth={0.6} />
            <text x={x(a) + 2} y={H - 3} fontSize={8} fill={on ? "#ffb39b" : "#ccc"}>{c.name}</text>
          </g>
        );
      })}
      {track.cues.map((c, i) => (
        <g key={i} onClick={(e) => { if (onPick) { e.stopPropagation(); onPick(beatAtMs(track, c.time_ms), { cueMs: c.time_ms }); } }} style={{ cursor: onPick ? "pointer" : undefined }}>
          <line x1={x(c.time_ms)} x2={x(c.time_ms)} y1={band} y2={H} stroke={c.color ? `rgb(${c.color.join(",")})` : c.hot_cue ? "#2ecc71" : "#e74c3c"} strokeWidth={1.5} />
          <text x={x(c.time_ms) + 2} y={band + 9} fontSize={8} fill="#ddd">{c.hot_cue ? String.fromCharCode(64 + c.hot_cue) : "M"}{c.comment ? ` ${c.comment}` : ""}</text>
        </g>
      ))}
      {positionMs != null && <line x1={x(positionMs)} x2={x(positionMs)} y1={0} y2={H} stroke="#fff" strokeWidth={2} />}
    </svg>
  );
}

/** Track data of a player, refetched when the loaded track changes. */
function usePlayerTrack(p: PlayerTrackView): TrackData | null {
  const [t, setT] = useState<TrackData | null>(null);
  useEffect(() => {
    let alive = true;
    if (p.metadata !== "ok") { setT(null); return; }
    api.track(p.player).then((d) => alive && setT(d)).catch(() => {});
    return () => { alive = false; };
  }, [p.player, p.signature, p.metadata, p.data_source]);
  return t;
}

function PlayerCard({ p, show }: { p: PlayerTrackView; show: Show }) {
  const t = usePlayerTrack(p);
  const cues = useMemo(() => show.cues.filter((c) => c.track === p.signature), [show, p.signature]);
  return (
    <section className={`card player ${p.master ? "master" : ""}`}>
      <div className="phead">
        <b className="pnum">{p.player}</b>
        <div className="ptitle">
          <div>{p.title || (p.track_id ? `track ${p.track_id}` : "no track")}</div>
          <small>{p.artist}{p.key && ` · ${p.key}`}{p.duration_s > 0 && ` · ${fmtTime(p.duration_s * 1000)}`}</small>
        </div>
        <div className="pflags">
          {p.master && <em className="badge">MASTER</em>}
          {p.on_air && <em className="badge warn">ON AIR</em>}
          <span>{p.playing ? "▶" : "❚❚"}</span>
        </div>
      </div>
      <div className="kv">
        <span>BPM <b>{p.bpm.toFixed(2)}</b></span>
        <span>Pitch <b>{((p.pitch - 1) * 100).toFixed(2)} %</b></span>
        <span>Beat <b>{p.track_beat ?? "–"}</b></span>
        <span>Bar <b>{p.bar ?? "–"}</b></span>
        <span>Time <b>{p.position_ms != null ? fmtTime(p.position_ms) : "–"}</b></span>
        <span>Phrase <b style={{ color: p.phrase ? phraseColor(p.phrase) : undefined }}>{p.phrase ?? "–"}</b></span>
      </div>
      {t ? <TrackStrip track={t} positionMs={p.position_ms} showCues={cues} activeCues={p.active_cues} />
        : <p className="hint">{
          p.metadata === "no_status" ? "Passive mode: enable DJ Link announce mode (Settings) to receive track and position."
            : p.metadata === "loading" ? "Loading track data from the player…"
              : p.metadata === "error" ? `Track data unavailable: ${p.error}` : "No rekordbox track loaded."}</p>}
      <small className="hint">source: player {p.source_player} slot {p.slot === 2 ? "SD" : p.slot === 3 ? "USB" : p.slot} · data {p.data_source || "–"} · {p.cues} cues · {p.phrases} phrases
        {p.active_cues.length > 0 && <> · <span className="warn">active: {p.active_cues.join(", ")}</span></>}</small>
    </section>
  );
}

export function PlayersPanel({ status, config }: { status: EngineStatus; config: EngineConfig | null }) {
  const show = config?.show ?? EMPTY_SHOW;
  const players = status.players;
  return (
    <div>
      {!config?.djlink.announce && !players.some((p) => p.metadata === "ok") && (
        <p className="warn">DJ Link announce mode is off: players only send tempo and beat. Track metadata, positions and show cues need announce mode (Settings → Pro DJ Link).</p>
      )}
      {players.length === 0 && <p className="hint">No players on the network.</p>}
      <div className="players">
        {players.map((p) => <PlayerCard key={p.player} p={p} show={show} />)}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- editor ---

const newId = (prefix: string) => `${prefix}_${Date.now().toString(36)}${Math.floor(Math.random() * 1e4)}`;

function quickAction(kind: string, output: string, a: string, b: number, c: number): Action {
  switch (kind) {
    case "midi_note": return { type: "midi_note", output, channel: b, note: c, velocity: 127, length_ms: 50 };
    case "midi_cc": return { type: "midi_cc", output, channel: b, cc: c, value: { type: "int", value: 127 } };
    case "dmx": return { type: "dmx", output, channel: b, value: { type: "int", value: c }, release_ms: null, release_value: 0 };
    default: return { type: "osc", output, address: a || "/sync-core/cue", args: [{ type: "int", value: 1 }] };
  }
}

export function ActionBuilder({ outputs, onAdd }: { outputs: string[]; onAdd: (a: Action) => void }) {
  const [kind, setKind] = useState("osc");
  const [out, setOut] = useState(outputs[0] ?? "");
  const [addr, setAddr] = useState("/composition/columns/1/connect");
  const [b, setB] = useState(1);
  const [c, setC] = useState(60);
  useEffect(() => { if (!outputs.includes(out)) setOut(outputs[0] ?? ""); }, [outputs, out]);
  // Without an output there is nothing to send to, so + ACTION cannot work.
  if (!outputs.length)
    return <p className="hint warn">No output yet. Add one under Settings → Outputs (for Resolume: the "Resolume Arena" preset or + OSC with port 7000), then APPLY &amp; SAVE.</p>;
  const add = () => out && onAdd(quickAction(kind, out, addr, b, c));
  return (
    <div className="target">
      <select value={kind} onChange={(e) => setKind(e.target.value)}>
        <option value="osc">OSC</option><option value="midi_note">MIDI note</option><option value="midi_cc">MIDI CC</option><option value="dmx">DMX</option>
      </select>
      <select value={out} onChange={(e) => setOut(e.target.value)}>{outputs.map((o) => <option key={o}>{o}</option>)}</select>
      {kind === "osc" ? <input value={addr} onChange={(e) => setAddr(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") add(); }} title="OSC address; press Enter or + ACTION to add it" style={{ width: 220 }} />
        : <>
          <input type="number" value={b} onChange={(e) => setB(+e.target.value)} title={kind === "dmx" ? "DMX channel" : "MIDI channel 1–16"} style={{ width: 60 }} />
          <input type="number" value={c} onChange={(e) => setC(+e.target.value)} title={kind === "midi_note" ? "note" : kind === "midi_cc" ? "controller" : "value"} style={{ width: 60 }} />
        </>}
      <button disabled={!out} onClick={add}>+ ACTION</button>
    </div>
  );
}

export const describeActions = (as: Action[]) => as.map((a) => `${a.type}→${a.output}${a.address ? ` ${a.address}` : ""}${a.note != null ? ` n${a.note}` : ""}`).join(", ") || "–";
const filterLabel = (f: PlayerFilter) => (f.type === "player" ? `player ${f.player}` : f.type.replace("_", " "));

function JsonEditor<T>({ value, onApply, onClose }: { value: T; onApply: (v: T) => void; onClose: () => void }) {
  const [txt, setTxt] = useState(JSON.stringify(value, null, 2));
  const [err, setErr] = useState<string | null>(null);
  return (
    <div className="editor">
      <textarea value={txt} onChange={(e) => setTxt(e.target.value)} spellCheck={false} />
      {err && <p className="err">{err}</p>}
      <div className="buttons">
        <button onClick={() => { try { onApply(JSON.parse(txt)); onClose(); } catch (e) { setErr(String(e)); } }}>APPLY</button>
        <button onClick={onClose}>CANCEL</button>
      </div>
    </div>
  );
}

export function ShowPanel({ status, config, onReload }: { status: EngineStatus; config: EngineConfig | null; onReload: () => void }) {
  const [show, setShow] = useState<Show>(EMPTY_SHOW);
  const [dirty, setDirty] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const [path, setPath] = useState("");
  const [report, setReport] = useState<ImportReport | null>(null);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<TrackMeta[]>([]);
  const [sel, setSel] = useState<TrackData | null>(null);
  const [draft, setDraft] = useState<{ name: string; start: number; end: number; filter: PlayerFilter; event: keyof ShowCue; actions: Action[] }>({ name: "Cue", start: 1, end: 17, filter: { type: "any" }, event: "started", actions: [] });
  const [json, setJson] = useState<null | "cue" | "phrase" | "track">(null);
  const [editCue, setEditCue] = useState<ShowCue | null>(null);
  const outputs = (config?.outputs ?? []).map((o) => o.id);

  useEffect(() => { if (!dirty) setShow(config?.show ?? EMPTY_SHOW); }, [config, dirty]);
  useEffect(() => {
    const id = setTimeout(() => api.librarySearch(query).then(setResults).catch(() => setResults([])), 200);
    return () => clearTimeout(id);
  }, [query, status.show.library_tracks]);

  const sig = sel ? signatureOf(sel.meta) : null;
  const trackCues = show.cues.filter((c) => c.track === sig);
  const update = (s: Show) => { setShow(s); setDirty(true); };
  const save = async () => {
    try { await api.saveShow(show); setDirty(false); setMsg("Show saved and active."); onReload(); }
    catch (e) { setMsg(`Not saved: ${e}`); }
  };
  const pick = async (m: TrackMeta) => {
    const s = signatureOf(m);
    const loaded = status.players.find((p) => p.signature === s);
    const t = (loaded && (await api.track(loaded.player))) || (await api.libraryTrack(s));
    setSel(t ?? { meta: m, grid: null, cues: [], phrases: [], mood: null, waveform: null, source: "" });
  };
  const loadedMetas: TrackMeta[] = status.players.filter((p) => p.metadata === "ok").map((p) => ({ rekordbox_id: p.track_id ?? 0, title: p.title, artist: p.artist, album: "", genre: "", label: "", comment: "", key: p.key, duration_s: p.duration_s, tempo: p.tempo, path: "" }));
  const addCue = () => {
    if (!sig) return;
    const c: ShowCue = { id: newId("cue"), name: draft.name, enabled: true, track: sig, start_beat: draft.start, end_beat: Math.max(draft.end, draft.start + 1), filter: draft.filter, entered: [], started: [], beat: [], ended: [], exited: [] };
    (c[draft.event] as Action[]).push(...draft.actions);
    update({ ...show, cues: [...show.cues, c] });
    setDraft({ ...draft, actions: [] });
  };

  return (
    <div className="showgrid">
      <section className="card">
        <h3>Library <small>{status.show.library_tracks} tracks · {status.show.library_path ?? "not saved (no library path)"}</small></h3>
        <div className="target">
          <input value={path} onChange={(e) => setPath(e.target.value)} placeholder="USB stick root, e.g. /Volumes/DJ or E:\" style={{ flex: 1 }} />
          <button disabled={!path} onClick={async () => { setMsg("Importing…"); try { const r = await api.importLibrary(path); setReport(r); setMsg(null); } catch (e) { setMsg(`Import failed: ${e}`); } }}>IMPORT</button>
        </div>
        {report && <p className="hint">{report.tracks} tracks · {report.with_grid} with grid · {report.with_cues} with cues · {report.with_phrases} with phrases · {report.missing_analysis} without analysis files{report.warnings.length > 0 && ` · ${report.warnings.length} warnings (see log)`}</p>}
        <p className="hint">The import reads export.pdb and the ANLZ files of the stick the DJ plays from. Phrases come from the stick or, if the player supplies them, live. Tracks are matched by artist, title and duration, so cues survive re-exports.</p>
        <h4>Loaded on players</h4>
        <ul className="tracklist">
          {loadedMetas.map((m) => <li key={signatureOf(m)} className={signatureOf(m) === sig ? "sel" : ""} onClick={() => pick(m)}>{m.artist} — {m.title}</li>)}
          {loadedMetas.length === 0 && <li className="hint">none</li>}
        </ul>
        <h4>Search library</h4>
        <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="title or artist" style={{ width: "100%" }} />
        <ul className="tracklist">
          {results.map((m) => {
            const s = signatureOf(m);
            const n = show.cues.filter((c) => c.track === s).length;
            return <li key={s} className={s === sig ? "sel" : ""} onClick={() => pick(m)}>{m.artist} — {m.title} <small>{m.key} {m.tempo.toFixed(1)}</small>{n > 0 && <em className="badge">{n} cue{n === 1 ? "" : "s"}</em>}</li>;
          })}
        </ul>
      </section>

      <section className="card">
        <h3>Track cues {sel && <small>{sel.meta.artist} — {sel.meta.title}</small>}
          <span className="spacer" />
          <button className={dirty ? "danger" : ""} onClick={save} disabled={!dirty}>{dirty ? "SAVE SHOW" : "SAVED"}</button>
        </h3>
        {msg && <p className="warn">{msg}</p>}
        {!sel && <p className="hint">Pick a track on the left. Click into the waveform, a phrase or a rekordbox cue to set the cue range.</p>}
        {sel && (
          <>
            {sel.grid ? <TrackStrip track={sel} showCues={trackCues} height={90}
              onPick={(beat, w) => setDraft((d) => (w.phrase ? { ...d, name: w.phrase.kind, start: w.phrase.start_beat, end: w.phrase.end_beat } : { ...d, start: beat, end: beat + 16 }))} />
              : <p className="warn">No beat grid for this track (not loaded on a player and not in the library) – cues can still be defined by beat number.</p>}
            <div className="cueform">
              <label>Name <input value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} /></label>
              <label>Start beat <input type="number" min={1} value={draft.start} onChange={(e) => setDraft({ ...draft, start: +e.target.value })} /></label>
              <label>End beat (excl.) <input type="number" min={2} value={draft.end} onChange={(e) => setDraft({ ...draft, end: +e.target.value })} /></label>
              <label>Players
                <select value={draft.filter.type === "player" ? `p${draft.filter.player}` : draft.filter.type} onChange={(e) => {
                  const v = e.target.value;
                  setDraft({ ...draft, filter: v.startsWith("p") && v !== "player" ? { type: "player", player: +v.slice(1) } : ({ type: v } as PlayerFilter) });
                }}>
                  <option value="any">any player</option><option value="on_air">on air</option><option value="master">tempo master</option>
                  {[1, 2, 3, 4, 5, 6].map((n) => <option key={n} value={`p${n}`}>player {n}</option>)}
                </select>
              </label>
              <label>When
                <select value={draft.event} onChange={(e) => setDraft({ ...draft, event: e.target.value as keyof ShowCue })}>
                  <option value="started">started (playing into the range)</option><option value="entered">entered (also when cueing)</option>
                  <option value="beat">every beat</option><option value="ended">ended</option><option value="exited">exited</option>
                </select>
              </label>
            </div>
            <ActionBuilder outputs={outputs} onAdd={(a) => setDraft({ ...draft, actions: [...draft.actions, a] })} />
            <p className="hint">Actions: {describeActions(draft.actions)}</p>
            <button onClick={addCue} disabled={!sig}>ADD CUE</button>
            <table className="tbl small">
              <thead><tr><th>On</th><th>Cue</th><th>Beats</th><th>Players</th><th>Actions</th><th /></tr></thead>
              <tbody>
                {trackCues.map((c) => (
                  <tr key={c.id}>
                    <td><input type="checkbox" checked={c.enabled} onChange={(e) => update({ ...show, cues: show.cues.map((x) => (x.id === c.id ? { ...x, enabled: e.target.checked } : x)) })} /></td>
                    <td>{c.name}</td>
                    <td className="num">{c.start_beat}–{c.end_beat - 1}</td>
                    <td>{filterLabel(c.filter)}</td>
                    <td>{(["entered", "started", "beat", "ended", "exited"] as const).filter((k) => c[k].length).map((k) => `${k}: ${describeActions(c[k])}`).join(" · ") || "–"}</td>
                    <td>
                      <button onClick={() => setEditCue(c)}>EDIT</button>
                      <button onClick={() => update({ ...show, cues: show.cues.filter((x) => x.id !== c.id) })}>✕</button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            {editCue && <JsonEditor value={editCue} onClose={() => setEditCue(null)} onApply={(v: ShowCue) => update({ ...show, cues: show.cues.map((x) => (x.id === v.id ? v : x)) })} />}
          </>
        )}
      </section>

      <section className="card">
        <h3>Phrase triggers <small>rekordbox song structure</small></h3>
        <table className="tbl small">
          <tbody>
            {show.phrase_triggers.map((t) => (
              <tr key={t.id}>
                <td><input type="checkbox" checked={t.enabled} onChange={(e) => update({ ...show, phrase_triggers: show.phrase_triggers.map((x) => (x.id === t.id ? { ...x, enabled: e.target.checked } : x)) })} /></td>
                <td>{t.name}</td><td>{t.kinds.join(", ") || "all phrases"}</td><td>{filterLabel(t.filter)}</td>
                <td>start: {describeActions(t.started)}{t.fill.length > 0 && ` · fill: ${describeActions(t.fill)}`}</td>
              </tr>
            ))}
          </tbody>
        </table>
        <div className="buttons">
          <button onClick={() => {
            const t: PhraseTrigger = { id: newId("phrase"), name: "Chorus on air", enabled: true, kinds: ["chorus"], filter: { type: "on_air" }, track: { type: "any" }, started: outputs[0] ? [quickAction("osc", outputs[0], "/sync-core/phrase", 0, 0)] : [], beat: [], fill: [], ended: [] };
            update({ ...show, phrase_triggers: [...show.phrase_triggers, t] });
          }}>+ PHRASE TRIGGER</button>
          <button onClick={() => setJson("phrase")}>EDIT JSON</button>
        </div>
        {json === "phrase" && <JsonEditor value={show.phrase_triggers} onClose={() => setJson(null)} onApply={(v: PhraseTrigger[]) => update({ ...show, phrase_triggers: v })} />}

        <h3>Track triggers <small>loaded / started / stopped / unloaded</small></h3>
        <table className="tbl small">
          <tbody>
            {show.track_triggers.map((t) => (
              <tr key={t.id}>
                <td><input type="checkbox" checked={t.enabled} onChange={(e) => update({ ...show, track_triggers: show.track_triggers.map((x) => (x.id === t.id ? { ...x, enabled: e.target.checked } : x)) })} /></td>
                <td>{t.name}</td><td>{t.track.type === "any" ? "any track" : `${t.track.type.replace("_", " ")} ${"value" in t.track ? t.track.value.slice(0, 30) : ""}`}</td><td>{filterLabel(t.filter)}</td>
                <td>{describeActions([...t.loaded, ...t.started])}</td>
              </tr>
            ))}
          </tbody>
        </table>
        <div className="buttons">
          <button onClick={() => {
            const t: TrackTrigger = { id: newId("track"), name: sel ? `Track: ${sel.meta.title}` : "Any track", enabled: true, filter: { type: "on_air" }, track: sig ? { type: "signature", value: sig } : { type: "any" }, loaded: [], started: outputs[0] ? [quickAction("osc", outputs[0], "/sync-core/track", 0, 0)] : [], stopped: [], unloaded: [] };
            update({ ...show, track_triggers: [...show.track_triggers, t] });
          }}>+ TRACK TRIGGER</button>
          <button onClick={() => setJson("track")}>EDIT JSON</button>
        </div>
        {json === "track" && <JsonEditor value={show.track_triggers} onClose={() => setJson(null)} onApply={(v: TrackTrigger[]) => update({ ...show, track_triggers: v })} />}
        <p className="hint">OSC arguments can use player templates: track_title, track_artist, track_beat, player_number, player_bpm, phrase_kind, cue_name (e.g. {`{"type":"track_title"}`}).</p>

        <h3>Fired <small>{status.show.fired_total} total</small></h3>
        <table className="tbl small">
          <tbody>
            {status.show.recent.map((f, i) => <tr key={i}><td>P{f.player}</td><td>{f.name}</td><td>{f.event}</td><td className="num">beat {f.beat}</td></tr>)}
          </tbody>
        </table>
      </section>
    </div>
  );
}
