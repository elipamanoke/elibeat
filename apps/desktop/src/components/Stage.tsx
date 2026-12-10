// Stage tab: the rig standing tonight.
//
// Three things happen here, in the order a night is prepared:
//  1. load the Advanced Output file Resolume wrote, and see every slice at once
//  2. put the slices and the lamps where they actually hang in the room
//  3. write chases over named groups, in bars and beats
//
// Everything on this page is geometry and naming. Nothing here sends anything,
// so a wrong click cannot change the output; the patterns are driven by the
// engine once they are armed.
import { useCallback, useEffect, useMemo, useState } from "react";
import { api } from "../api";
import type {
  ApplyReport, Pattern, Placement, Room, StageElement, StageFile, StageGroup, StageMap, StageTarget, Step, StepUnit,
} from "../types";
import { EMPTY_STAGE, GROUP_ORDERS, groupMembers, isPhysical, isPlaced, roomCenter, screenOf, stepAt } from "../types";

const ORDER_LABEL: Record<string, string> = {
  left_to_right: "links → rechts", right_to_left: "rechts → links",
  top_to_bottom: "oben → unten", bottom_to_top: "unten → oben",
  front_to_back: "vorn → hinten", back_to_front: "hinten → vorn",
  around: "im Kreis", file_order: "Dateireihenfolge",
};
const num = (v: string, fallback = 0) => (Number.isFinite(parseFloat(v)) ? parseFloat(v) : fallback);
const m = (v: number) => `${v.toFixed(2)} m`;

/** Slice map: every slice as its region of the composition canvas. */
function CanvasMap({ map, selected, onSelect, showFeeds }: {
  map: StageMap; selected: string | null; onSelect: (id: string) => void; showFeeds: boolean;
}) {
  const [cw, ch] = map.canvas ?? [1920, 1080];
  const area = (e: StageElement) => e.bounds.w * e.bounds.h;
  // Biggest first, so a full-canvas slice (a stream feed, usually) sits behind
  // the walls instead of swallowing every click on them.
  const slices = map.elements
    .filter((e) => e.kind.kind === "video_slice" && (showFeeds || isPhysical(e)))
    .sort((a, b) => area(b) - area(a));
  if (!slices.length) return <p className="hint">Keine Slices geladen.</p>;
  return (
    <svg className="strip" viewBox={`0 0 ${cw} ${ch}`}
      style={{ width: "100%", height: "auto", maxHeight: 260, background: "#0d1014" }}>
      {slices.map((e) => {
        const on = e.id === selected;
        const feed = !isPhysical(e);
        return (
          <g key={e.id} onClick={() => onSelect(e.id)} style={{ cursor: "pointer" }}>
            <rect
              x={e.bounds.x} y={e.bounds.y} width={e.bounds.w} height={e.bounds.h}
              fill={feed ? "#1b2027" : on ? "#2f5d8a" : "#24384d"}
              stroke={on ? "#8fc3f0" : feed ? "#39424d" : "#4a7ba8"}
              strokeWidth={on ? 10 : 5} strokeDasharray={feed ? "28 18" : undefined}
            />
            <text x={e.bounds.x + 24} y={e.bounds.y + 86} fill={feed ? "#7d8794" : "#dce6f0"} fontSize={64}>
              {screenOf(e)}
            </text>
            <text x={e.bounds.x + 24} y={e.bounds.y + 160} fill="#8b95a1" fontSize={44}>
              {e.bounds.w} × {e.bounds.h}{e.kind.kind === "video_slice" && e.kind.warped ? " · warp" : ""}
            </text>
          </g>
        );
      })}
    </svg>
  );
}

/** Room plan from above: x across, y into the depth. */
function RoomPlan({ map, selected, onSelect }: {
  map: StageMap; selected: string | null; onSelect: (id: string) => void;
}) {
  const room: Room = map.room ?? { width: 12, depth: 18, height: 4 };
  const pad = 1;
  const W = room.width + pad * 2;
  const D = room.depth + pad * 2;
  const placed = map.elements.filter(isPlaced);
  return (
    <svg className="strip" viewBox={`0 0 ${W} ${D}`}
      style={{ width: "100%", height: 320, background: "#0d1014" }}>
      <rect x={pad} y={pad} width={room.width} height={room.depth} fill="#121720" stroke="#39424d" strokeWidth={0.06} />
      <text x={pad + 0.2} y={pad + 0.6} fill="#5d6773" fontSize={0.5}>Bühnenseite</text>
      {placed.map((e) => {
        const on = e.id === selected;
        const col = e.kind.kind === "fixture" ? (on ? "#f0d48f" : "#c9a227") : on ? "#8fc3f0" : "#4a7ba8";
        if (e.placement.placement === "surface") {
          const p = e.placement;
          return (
            <g key={e.id} onClick={() => onSelect(e.id)} style={{ cursor: "pointer" }}>
              <line x1={pad + p.from.x} y1={pad + p.from.y} x2={pad + p.to.x} y2={pad + p.to.y}
                stroke={col} strokeWidth={on ? 0.3 : 0.18} strokeLinecap="round" />
              <text x={pad + (p.from.x + p.to.x) / 2} y={pad + (p.from.y + p.to.y) / 2 - 0.3}
                fill="#aab4c0" fontSize={0.42} textAnchor="middle">{screenOf(e) ?? e.label}</text>
            </g>
          );
        }
        const c = roomCenter(e)!;
        return (
          <g key={e.id} onClick={() => onSelect(e.id)} style={{ cursor: "pointer" }}>
            <circle cx={pad + c.x} cy={pad + c.y} r={on ? 0.26 : 0.17} fill={col} />
          </g>
        );
      })}
    </svg>
  );
}

/** Placement editor for one element. */
function PlacementForm({ element, room, onChange }: {
  element: StageElement; room: Room | null; onChange: (p: Placement) => void;
}) {
  const p = element.placement;
  const isFixture = element.kind.kind === "fixture";
  const r = room ?? { width: 12, depth: 18, height: 4 };
  if (p.placement === "unplaced") {
    return (
      <div className="row">
        <span className="hint">Noch nicht im Raum platziert.</span>
        <button onClick={() => onChange({ placement: "point", at: { x: r.width / 2, y: r.depth / 2, z: 3 } })}>
          als Punkt setzen
        </button>
        {!isFixture && (["Bühne", "hinten", "links", "rechts"] as const).map((w) => (
          <button key={w} title={`Fläche über die ganze ${w === "Bühne" ? "Bühnenwand" : `Wand ${w}`}`}
            onClick={() => {
              const line =
                w === "Bühne" ? { from: { x: 0, y: 0 }, to: { x: r.width, y: 0 } }
                : w === "hinten" ? { from: { x: 0, y: r.depth }, to: { x: r.width, y: r.depth } }
                : w === "links" ? { from: { x: 0, y: r.depth }, to: { x: 0, y: 0 } }
                : { from: { x: r.width, y: 0 }, to: { x: r.width, y: r.depth } };
              onChange({ placement: "surface", ...line, z_bottom: 1, z_top: 3.4 });
            }}>
            Wand {w}
          </button>
        ))}
      </div>
    );
  }
  if (p.placement === "point") {
    return (
      <div className="row">
        {(["x", "y", "z"] as const).map((k) => (
          <label key={k}>{k}
            <input type="number" step={0.1} value={p.at[k]}
              onChange={(ev) => onChange({ placement: "point", at: { ...p.at, [k]: num(ev.target.value) } })} />
          </label>
        ))}
        <button onClick={() => onChange({ placement: "unplaced" })}>entfernen</button>
      </div>
    );
  }
  return (
    <div className="row">
      <label>von x<input type="number" step={0.1} value={p.from.x}
        onChange={(ev) => onChange({ ...p, from: { ...p.from, x: num(ev.target.value) } })} /></label>
      <label>von y<input type="number" step={0.1} value={p.from.y}
        onChange={(ev) => onChange({ ...p, from: { ...p.from, y: num(ev.target.value) } })} /></label>
      <label>bis x<input type="number" step={0.1} value={p.to.x}
        onChange={(ev) => onChange({ ...p, to: { ...p.to, x: num(ev.target.value) } })} /></label>
      <label>bis y<input type="number" step={0.1} value={p.to.y}
        onChange={(ev) => onChange({ ...p, to: { ...p.to, y: num(ev.target.value) } })} /></label>
      <label>Unterkante z<input type="number" step={0.1} value={p.z_bottom}
        onChange={(ev) => onChange({ ...p, z_bottom: num(ev.target.value) })} /></label>
      <label>Oberkante z<input type="number" step={0.1} value={p.z_top}
        onChange={(ev) => onChange({ ...p, z_top: num(ev.target.value) })} /></label>
      <span className="hint">Höhe {m(p.z_top - p.z_bottom)}</span>
      <button onClick={() => onChange({ placement: "unplaced" })}>entfernen</button>
    </div>
  );
}

/** Step grid: rows are groups, columns are steps. */
function StepGrid({ pattern, groups, onChange, active }: {
  pattern: Pattern; groups: StageGroup[]; onChange: (p: Pattern) => void; active: number | null;
}) {
  const has = (s: Step, name: string) => s.targets.some((t) => t.target === "group" && t.name === name);
  const toggle = (i: number, name: string) => {
    const steps = pattern.steps.map((s, j) => {
      if (j !== i) return s;
      const targets: StageTarget[] = has(s, name)
        ? s.targets.filter((t) => !(t.target === "group" && t.name === name))
        : [...s.targets, { target: "group", name }];
      return { ...s, targets, level: targets.length ? Math.max(s.level, 1) : 0 };
    });
    onChange({ ...pattern, steps });
  };
  return (
    <table className="stepgrid">
      <thead>
        <tr>
          <th />
          {pattern.steps.map((_, i) => <th key={i} className={i === active ? "now" : undefined}>{i + 1}</th>)}
        </tr>
      </thead>
      <tbody>
        {groups.map((g) => (
          <tr key={g.name}>
            <th>{g.name}</th>
            {pattern.steps.map((s, i) => (
              <td key={i}>
                <button className={`cell${has(s, g.name) ? " on" : ""}${i === active ? " now" : ""}`} onClick={() => toggle(i, g.name)}
                  title={`Step ${i + 1} · ${g.name}`} />
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

const unitLabel = (u: StepUnit) =>
  u.unit === "bar" ? `${u.count} Takt(e)` : u.unit === "beat" ? `${u.count} Beat(s)` : `1/${u.per_beat} Beat`;

export function StagePanel({ beats }: { beats: number | null }) {
  const [map, setMap] = useState<StageMap>(EMPTY_STAGE);
  const [files, setFiles] = useState<StageFile[]>([]);
  const [profiles, setProfiles] = useState<string[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [profileName, setProfileName] = useState("");
  const [series, setSeries] = useState("");
  const [report, setReport] = useState<ApplyReport | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [patternId, setPatternId] = useState<string | null>(null);
  const [showFeeds, setShowFeeds] = useState(true);

  // A map may come from an older profile or an older engine, so every list is
  // defaulted: a missing field must not take the page down mid-show.
  const norm = (m: StageMap): StageMap => ({
    ...EMPTY_STAGE, ...m,
    elements: m.elements ?? [], groups: m.groups ?? [], patterns: m.patterns ?? [],
  });

  const refresh = useCallback(async () => {
    const [m2, f, p] = await Promise.all([api.stageGet(), api.stageFiles(), api.stageProfiles()]);
    setMap(norm(m2));
    setFiles(f);
    setProfiles(p);
  }, []);
  useEffect(() => { refresh().catch((e) => setNote(String(e))); }, [refresh]);

  const push = useCallback(async (next: StageMap) => {
    setMap(next);
    try { await api.stageSet(next); } catch (e) { setNote(String(e)); }
  }, []);

  const el = map.elements.find((e) => e.id === selected) ?? null;
  // Which step the engine's clock is on right now, so the grid shows the chase
  // running even before anything is armed.
  const pattern = map.patterns.find((p) => p.id === patternId) ?? map.patterns[0] ?? null;
  const unplaced = map.elements.filter((e) => !isPlaced(e));

  const counts = useMemo(() => ({
    slices: map.elements.filter((e) => e.kind.kind === "video_slice").length,
    fixtures: map.elements.filter((e) => e.kind.kind === "fixture").length,
  }), [map.elements]);

  const setRoom = (patch: Partial<Room>) => {
    const r = { ...(map.room ?? { width: 12, depth: 18, height: 4 }), ...patch };
    push({ ...map, room: r });
  };
  const place = (p: Placement) => {
    if (!el) return;
    push({ ...map, elements: map.elements.map((e) => (e.id === el.id ? { ...e, placement: p } : e)) });
  };
  const addPattern = (kind: "sweep" | "pulse") => {
    const g = map.groups[0];
    if (!g) return;
    const members = groupMembers(map, g);
    const steps: Step[] =
      kind === "sweep"
        ? members.map((x) => ({ targets: [{ target: "element", id: x.id }] as StageTarget[], level: 1 }))
        : [{ targets: [{ target: "group", name: g.name }] as StageTarget[], level: 1 }, { targets: [], level: 0 }];
    const id = `${kind}-${map.patterns.length + 1}`;
    const p: Pattern = {
      id, name: `${kind === "sweep" ? "Sweep" : "Pulse"} ${g.name}`,
      step_unit: { unit: "beat", count: 1 }, steps, direction: "forward", speed: 1, delay_ms: 0,
    };
    setPatternId(id);
    push({ ...map, patterns: [...map.patterns, p] });
  };
  const editPattern = (p: Pattern) =>
    push({ ...map, patterns: map.patterns.map((q) => (q.id === p.id ? p : q)) });

  return (
    <div className="stage">
      <section className="card span2">
        <h3>Aufbau</h3>
        <div className="row">
          <label>Advanced Output
            <select defaultValue="" onChange={async (e) => {
              if (!e.target.value) return;
              try {
                const m2 = norm(await api.stageLoadFile(e.target.value));
                setMap(m2);
                setNote(`${m2.elements.filter((x) => x.kind.kind === "video_slice").length} Slices geladen`);
              } catch (err) { setNote(String(err)); }
            }}>
              <option value="">Datei wählen…</option>
              {files.map((f) => <option key={f.path} value={f.path}>{f.name}{f.live ? " (live)" : ""}</option>)}
            </select>
          </label>
          {!files.length && <span className="hint">Keine Resolume-Dateien im Dokumente-Ordner gefunden.</span>}
          <span className="spacer" />
          <span className="kv"><b>Quelle</b> {map.source ?? "–"}</span>
          <span className="kv"><b>Canvas</b> {map.canvas ? `${map.canvas[0]} × ${map.canvas[1]}` : "–"}</span>
          <span className="kv"><b>Slices</b> {counts.slices}</span>
          <span className="kv"><b>Lampen</b> {counts.fixtures}</span>
          <label className="chk">
            <input type="checkbox" checked={showFeeds} onChange={(e) => setShowFeeds(e.target.checked)} />
            Zuspielungen zeigen
          </label>
        </div>
        {note && <p className="hint">{note}</p>}
        <CanvasMap map={map} selected={selected} onSelect={setSelected} showFeeds={showFeeds} />
        <p className="hint">
          Gestrichelt = Zuspielung (Virtual, Syphon, NDI), landet nicht im Raum. Die Datei sagt nur, welchen
          Bildausschnitt eine Slice zeigt, nicht welcher Layer darin zu sehen ist.
        </p>
      </section>

      <section className="card">
        <h3>Raum</h3>
        <div className="row">
          <label>Breite<input type="number" step={0.1} value={map.room?.width ?? 12}
            onChange={(e) => setRoom({ width: num(e.target.value, 12) })} /></label>
          <label>Tiefe<input type="number" step={0.1} value={map.room?.depth ?? 18}
            onChange={(e) => setRoom({ depth: num(e.target.value, 18) })} /></label>
          <label>Höhe<input type="number" step={0.1} value={map.room?.height ?? 4}
            onChange={(e) => setRoom({ height: num(e.target.value, 4) })} /></label>
          <span className="hint">Meter</span>
        </div>
        <RoomPlan map={map} selected={selected} onSelect={setSelected} />
        {el ? (
          <>
            <div className="row">
              <b>{el.label}</b>
              {el.kind.kind === "fixture" && (
                <span className="kv"><b>DMX</b> {el.kind.universe}.{el.kind.address} ({el.kind.channels} ch)</span>
              )}
              <label>Laufzeit ms
                <input type="number" step={1} value={el.latency_ms}
                  onChange={(e) => push({ ...map, elements: map.elements.map((x) => x.id === el.id ? { ...x, latency_ms: num(e.target.value) } : x) })} />
              </label>
            </div>
            <PlacementForm element={el} room={map.room} onChange={place} />
          </>
        ) : <p className="hint">Element in der Karte oder im Plan auswählen.</p>}
        {unplaced.length > 0 && (
          <p className="hint">Noch ohne Platz im Raum: {unplaced.map((e) => e.label).join(", ")}</p>
        )}
      </section>

      <section className="card">
        <h3>Gruppen</h3>
        <table className="groups">
          <thead><tr><th>Name</th><th>Auswahl</th><th>Reihenfolge</th><th>zyklisch</th><th>Mitglieder</th></tr></thead>
          <tbody>
            {map.groups.map((g) => {
              const members = groupMembers(map, g);
              return (
                <tr key={g.name}>
                  <th>{g.name}</th>
                  <td className="hint">{g.selector.by}{"name" in g.selector ? ` ${g.selector.name}` : ""}</td>
                  <td>
                    <select value={g.order} onChange={(e) =>
                      push({ ...map, groups: map.groups.map((x) => x.name === g.name ? { ...x, order: e.target.value as StageGroup["order"] } : x) })}>
                      {GROUP_ORDERS.map((o) => <option key={o} value={o}>{ORDER_LABEL[o]}</option>)}
                    </select>
                  </td>
                  <td>
                    <input type="checkbox" checked={g.cyclic} onChange={(e) =>
                      push({ ...map, groups: map.groups.map((x) => x.name === g.name ? { ...x, cyclic: e.target.checked } : x) })} />
                  </td>
                  <td title={members.map((x) => x.label).join(" · ")}>
                    {members.length} <span className="hint">{members.map((x) => screenOf(x) ?? x.label).join(" → ")}</span>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
        <p className="hint">
          Gruppen suchen ihre Mitglieder bei jedem Laden neu, deshalb überlebt ein Name wie "linke Wand" den Umbau.
          Zyklisch ist für Ringe wie die Säule: der Sweep schließt ohne Lücke.
        </p>
      </section>

      <section className="card span2">
        <h3>Patterns</h3>
        <div className="row">
          <select value={pattern?.id ?? ""} onChange={(e) => setPatternId(e.target.value)}>
            {map.patterns.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            {!map.patterns.length && <option value="">noch keins</option>}
          </select>
          <button onClick={() => addPattern("sweep")} disabled={!map.groups.length}>Sweep anlegen</button>
          <button onClick={() => addPattern("pulse")} disabled={!map.groups.length}>Pulse anlegen</button>
          {pattern && (
            <>
              <span className="spacer" />
              <label>Schritt
                <select value={pattern.step_unit.unit === "subdivision" ? `s${pattern.step_unit.per_beat}` : `${pattern.step_unit.unit}${pattern.step_unit.count}`}
                  onChange={(e) => {
                    const v = e.target.value;
                    const u: StepUnit = v.startsWith("s")
                      ? { unit: "subdivision", per_beat: num(v.slice(1), 4) }
                      : v.startsWith("bar") ? { unit: "bar", count: num(v.slice(3), 1) } : { unit: "beat", count: num(v.slice(4), 1) };
                    editPattern({ ...pattern, step_unit: u });
                  }}>
                  <option value="bar1">1 Takt</option>
                  <option value="beat1">1 Beat</option>
                  <option value="s2">1/8</option>
                  <option value="s4">1/16</option>
                  <option value="s3">Triole</option>
                </select>
              </label>
              <label>Richtung
                <select value={pattern.direction} onChange={(e) => editPattern({ ...pattern, direction: e.target.value as Pattern["direction"] })}>
                  <option value="forward">vorwärts</option>
                  <option value="backward">rückwärts</option>
                  <option value="ping_pong">Ping-Pong</option>
                </select>
              </label>
              <label>Speed
                <input type="number" step={0.25} min={0.25} value={pattern.speed}
                  onChange={(e) => editPattern({ ...pattern, speed: num(e.target.value, 1) })} />
              </label>
              <label>Delay ms
                <input type="number" step={1} value={pattern.delay_ms}
                  onChange={(e) => editPattern({ ...pattern, delay_ms: num(e.target.value) })} />
              </label>
              <button onClick={() => editPattern({ ...pattern, steps: [...pattern.steps, { targets: [], level: 0 }] })}>
                Step +
              </button>
              <button onClick={() => editPattern({ ...pattern, steps: pattern.steps.slice(0, -1) })}
                disabled={pattern.steps.length <= 1}>Step −</button>
            </>
          )}
        </div>
        {pattern ? (
          <>
            <StepGrid pattern={pattern} groups={map.groups} onChange={editPattern}
              active={beats === null ? null : stepAt(pattern, beats)} />
            <p className="hint">
              {pattern.steps.length} Steps à {unitLabel(pattern.step_unit)}
              {pattern.speed !== 1 && `, Speed ×${pattern.speed}`}
              {pattern.delay_ms !== 0 && `, ${pattern.delay_ms} ms Versatz`}
              {" · ein Durchlauf bei 128 BPM: "}
              {((pattern.steps.length * (pattern.step_unit.unit === "bar" ? pattern.step_unit.count * 4 : pattern.step_unit.unit === "beat" ? pattern.step_unit.count : 1 / pattern.step_unit.per_beat)) / pattern.speed * (60 / 128)).toFixed(2)} s
              {" · Takte und Beats, nicht Millisekunden, also tempofest"}
            </p>
          </>
        ) : <p className="hint">Noch kein Pattern. Lege einen Sweep über eine Gruppe an.</p>}
      </section>

      <section className="card span2">
        <h3>Profil</h3>
        <div className="row">
          <label>Name<input value={profileName} onChange={(e) => setProfileName(e.target.value)} placeholder="z.B. Kosmos" /></label>
          <label>Reihe<input value={series} onChange={(e) => setSeries(e.target.value)} placeholder="Veranstaltungsreihe" /></label>
          <button disabled={!profileName.trim()} onClick={async () => {
            try {
              await api.stageSaveProfile(profileName.trim(), series.trim() || null);
              setProfiles(await api.stageProfiles());
              setNote(`Profil "${profileName.trim()}" gespeichert`);
            } catch (e) { setNote(String(e)); }
          }}>speichern</button>
          <span className="spacer" />
          <select defaultValue="" onChange={async (e) => {
            if (!e.target.value) return;
            try {
              const r = await api.stageLoadProfile(e.target.value);
              setReport(r);
              setMap(norm(await api.stageGet()));
            } catch (err) { setNote(String(err)); }
          }}>
            <option value="">Profil laden…</option>
            {profiles.map((p) => <option key={p} value={p}>{p}</option>)}
          </select>
        </div>
        {report && (
          <p className={report.unmatched.length ? "warn" : "ok"}>
            {report.placed.length} platziert, {report.fixtures_added} Lampen ergänzt, {report.groups_added} Gruppen,
            {" "}{report.patterns_added} Patterns
            {report.unmatched.length > 0 && ` · ${report.unmatched.length} nicht zugeordnet: ${report.unmatched.map((u) => u.name ?? u.label ?? u.id).join(", ")}`}
            {report.left_unplaced.length > 0 && ` · ${report.left_unplaced.length} ohne Platz im Raum`}
          </p>
        )}
        <p className="hint">
          Ein Profil speichert Raum, Platzierungen, Lampen, Gruppen und Patterns. Resolume vergibt bei jedem Umbau neue
          IDs, deshalb ordnet das Laden über Screen-Name und Label zu. Was nicht passt, steht oben statt unbemerkt zu fehlen.
        </p>
      </section>
    </div>
  );
}
