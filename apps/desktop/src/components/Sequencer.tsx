// Step sequencer: transport + pattern chain, lane × step grid, lane targets
// and envelope editor. Edits are local until SAVE (applied live, persisted).
import { useEffect, useMemo, useState } from "react";
import { api } from "../api";
import type { EngineConfig, EngineStatus, Envelope, EnvTarget, Launch, OutputStatus, SentView, SeqCommand, SeqLane, SeqPattern, SeqStatus, Sequencer } from "../types";
import { ActionBuilder, describeActions } from "./Show";

const uid = (p: string) => `${p}${Math.random().toString(36).slice(2, 7)}`;
const VEL_CYCLE = [1, 0.75, 0.5, 0.25];

function newSequencer(n: number): Sequencer {
  return {
    id: uid("seq"), name: `Sequencer ${n}`, enabled: true, steps_per_beat: 4, chain: "loop", auto_start: false,
    lanes: [{ id: uid("l"), name: "Lane 1", mute: false, actions: [], envelope: null }],
    patterns: [{ id: uid("p"), name: "A", length: 16, repeats: 4, steps: {} }],
  };
}

const defaultEnvelope = (output: string): Envelope => ({
  output, target: { type: "osc", address: "/composition/layers/1/video/opacity" }, min: 0, max: 1,
  attack: 0, hold: 0.25, release: 0.75, unit: "beats", curve: "exponential", rate_hz: 60, velocity: true,
});

export function SequencerPanel({ status, config, onReload }: { status: EngineStatus; config: EngineConfig | null; onReload: () => void }) {
  const [seqs, setSeqs] = useState<Sequencer[] | null>(null);
  const [dirty, setDirty] = useState(false);
  const [sel, setSel] = useState(0);
  const [msg, setMsg] = useState<string | null>(null);
  useEffect(() => {
    if (config && !dirty) setSeqs(structuredClone(config.sequencers ?? []));
  }, [config, dirty]);
  if (!config || !seqs) return <p className="hint">Loading…</p>;
  const outputs = config.outputs.map((o) => o.id);
  const update = (next: Sequencer[]) => { setSeqs(next); setDirty(true); };
  const cur = seqs[Math.min(sel, seqs.length - 1)];
  const st = status.sequencers?.find((s) => s.id === cur?.id) ?? null;
  const save = async () => {
    try {
      await api.saveSequencers(seqs);
      setDirty(false);
      setMsg("saved – running sequencers keep their position");
      onReload();
    } catch (e) {
      setMsg(String(e));
    }
  };
  const setCur = (q: Sequencer) => update(seqs.map((x, i) => (i === Math.min(sel, seqs.length - 1) ? q : x)));
  return (
    <div className="seqpanel">
      <div className="seqbar">
        {seqs.map((q, i) => {
          const s = status.sequencers?.find((x) => x.id === q.id);
          return (
            <button key={q.id} className={i === sel ? "sel" : ""} onClick={() => setSel(i)}>
              <span className={`dot ${s?.running ? "ok" : ""}`} /> {q.name}
            </button>
          );
        })}
        <button onClick={() => { update([...seqs, newSequencer(seqs.length + 1)]); setSel(seqs.length); }}>+ SEQUENCER</button>
        <span className="spacer" />
        {msg && <span className="hint">{msg}</span>}
        <button onClick={() => api.command({ cmd: "seq", arg: { cmd: "stop_all" } })}>STOP ALL</button>
        <button className={dirty ? "primary" : ""} disabled={!dirty} onClick={save}>SAVE</button>
      </div>
      {!cur && <p className="hint">No sequencer yet. Add one with + SEQUENCER.</p>}
      {cur && <SequencerEditor q={cur} st={st} outputs={outputs} outStatus={status.outputs} lastSent={status.last_sent ?? {}} dirty={dirty} onChange={setCur}
        onDelete={() => { update(seqs.filter((x) => x.id !== cur.id)); setSel(0); }} />}
    </div>
  );
}

function SequencerEditor({ q, st, outputs, outStatus, lastSent, dirty, onChange, onDelete }: {
  q: Sequencer; st: SeqStatus | null; outputs: string[]; outStatus: OutputStatus[]; lastSent: Record<string, SentView>; dirty: boolean; onChange: (q: Sequencer) => void; onDelete: () => void;
}) {
  const [pi, setPi] = useState(0);
  const [lane, setLane] = useState<string | null>(null);
  const [launch, setLaunch] = useState<Launch>("pattern_end");
  const pat = q.patterns[Math.min(pi, q.patterns.length - 1)];
  const playing = st?.running && st.position ? st.position : null;
  const follow = playing && playing.pattern === Math.min(pi, q.patterns.length - 1) ? playing.step : null;
  const send = (arg: SeqCommand) => api.command({ cmd: "seq", arg });
  const setPat = (p: SeqPattern) => onChange({ ...q, patterns: q.patterns.map((x) => (x.id === p.id ? p : x)) });
  const setLaneObj = (l: SeqLane) => onChange({ ...q, lanes: q.lanes.map((x) => (x.id === l.id ? l : x)) });
  const selLane = q.lanes.find((l) => l.id === lane) ?? null;
  const sentOf = (l: SeqLane) => lastSent[`seq:${q.id}:${l.id}`];

  const toggle = (laneId: string, step: number, cycle: boolean) => {
    const row = [...(pat.steps[laneId] ?? [])];
    while (row.length < pat.length) row.push(0);
    const v = row[step] ?? 0;
    if (cycle) {
      const i = VEL_CYCLE.indexOf(v);
      row[step] = v === 0 ? VEL_CYCLE[0] : VEL_CYCLE[(i + 1) % VEL_CYCLE.length];
    } else row[step] = v > 0 ? 0 : 1;
    setPat({ ...pat, steps: { ...pat.steps, [laneId]: row } });
  };
  const spb = q.steps_per_beat;

  return (
    <div className="seqgrid">
      <div className="card seqhead">
        <input value={q.name} onChange={(e) => onChange({ ...q, name: e.target.value })} style={{ width: 180 }} />
        <label>Steps/beat <select value={q.steps_per_beat} onChange={(e) => onChange({ ...q, steps_per_beat: +e.target.value })}>
          {[1, 2, 3, 4, 6, 8].map((n) => <option key={n} value={n}>{n}{n === 4 ? " (1/16)" : n === 3 ? " (triplets)" : n === 2 ? " (1/8)" : n === 1 ? " (1/4)" : ""}</option>)}
        </select></label>
        <label>After last pattern <select value={q.chain} onChange={(e) => onChange({ ...q, chain: e.target.value as Sequencer["chain"] })}>
          <option value="loop">loop chain</option><option value="hold_last">repeat last</option><option value="stop">stop</option>
        </select></label>
        <label><input type="checkbox" checked={q.auto_start} onChange={(e) => onChange({ ...q, auto_start: e.target.checked })} /> auto start</label>
        <label><input type="checkbox" checked={q.enabled} onChange={(e) => onChange({ ...q, enabled: e.target.checked })} /> enabled</label>
        <span className="spacer" />
        <button className="danger" onClick={() => { if (confirm(`Delete ${q.name}?`)) onDelete(); }}>DELETE</button>
      </div>

      <div className="card seqtransport">
        <button className={st?.running ? "sel" : "primary"} disabled={dirty} title={dirty ? "save first" : "starts on the next bar"}
          onClick={() => send(st?.running ? { cmd: "stop", id: q.id } : { cmd: "start", id: q.id, launch: "bar" })}>
          {st?.running ? "■ STOP" : "▶ START"}
        </button>
        <div className="chain">
          {q.patterns.map((p, i) => {
            const active = playing?.pattern === i;
            const queued = st?.queued === i;
            return (
              <button key={p.id} className={`chainpat ${active ? "active" : ""} ${queued ? "queued" : ""} ${i === pi ? "editing" : ""}`}
                onClick={() => setPi(i)}
                onDoubleClick={() => !dirty && send({ cmd: "jump", id: q.id, pattern: i, launch })}
                title="click = edit · double-click = jump (live)">
                <b>{p.name}</b>
                <span>{active ? `${(playing?.pass ?? 0) + 1}/${p.repeats}` : `×${p.repeats}`}</span>
                {active && <i style={{ width: `${(((playing?.pass ?? 0) * p.length + (playing?.step ?? 0) + 1) / (p.length * p.repeats)) * 100}%` }} />}
              </button>
            );
          })}
          <button onClick={() => { const p = { id: uid("p"), name: String.fromCharCode(65 + q.patterns.length), length: pat?.length ?? 16, repeats: 4, steps: {} }; onChange({ ...q, patterns: [...q.patterns, p] }); setPi(q.patterns.length); }}>+</button>
        </div>
        {dirty && <span className="hint warn">unsaved: press SAVE, then ▶ START</span>}
        <label>Jump <select value={launch} onChange={(e) => setLaunch(e.target.value as Launch)}>
          <option value="pattern_end">at pattern end</option><option value="bar">next bar</option><option value="step">next step</option>
        </select></label>
      </div>

      {pat && (
        <div className="card">
          <div className="seqhead">
            <label>Pattern <input value={pat.name} onChange={(e) => setPat({ ...pat, name: e.target.value })} style={{ width: 110 }} /></label>
            <label>Steps <input type="number" min={1} max={256} value={pat.length} onChange={(e) => setPat({ ...pat, length: Math.max(1, Math.min(256, +e.target.value || 1)) })} style={{ width: 64 }} /></label>
            <label>Repeats <input type="number" min={1} value={pat.repeats} onChange={(e) => setPat({ ...pat, repeats: Math.max(1, +e.target.value || 1) })} style={{ width: 64 }} /></label>
            <button onClick={() => { const c = { ...structuredClone(pat), id: uid("p"), name: `${pat.name}′` }; onChange({ ...q, patterns: [...q.patterns, c] }); setPi(q.patterns.length); }}>DUPLICATE</button>
            <button onClick={() => setPat({ ...pat, steps: {} })}>CLEAR</button>
            <button disabled={q.patterns.length < 2} onClick={() => { onChange({ ...q, patterns: q.patterns.filter((x) => x.id !== pat.id) }); setPi(0); }}>REMOVE</button>
            <span className="hint">click = on/off · right-click = velocity 100/75/50/25 %</span>
          </div>
          <div className="steps" style={{ ["--n" as string]: pat.length }}>
            {q.lanes.map((l) => (
              <div key={l.id} className={`steprow ${l.mute ? "muted" : ""} ${lane === l.id ? "lanesel" : ""}`}>
                <button className={`lanename ${flash(sentOf(l))}`} onClick={() => setLane(lane === l.id ? null : l.id)}
                  title={`${describeActions(l.actions)}${sentOf(l) ? `\nlast sent: ${sentText(sentOf(l))}` : ""}`}>
                  {l.name}{l.envelope ? " ∿" : ""}
                  <small>{sentOf(l)?.address ?? ""}</small>
                </button>
                <button className={`mute ${l.mute ? "sel" : ""}`} onClick={() => setLaneObj({ ...l, mute: !l.mute })}>M</button>
                <div className="cells">
                  {Array.from({ length: pat.length }, (_, s) => {
                    const v = pat.steps[l.id]?.[s] ?? 0;
                    return (
                      <div key={s}
                        className={`cell ${v > 0 ? "on" : ""} ${s % spb === 0 ? "beat" : ""} ${s % (spb * 4) === 0 ? "bar" : ""} ${follow === s ? "play" : ""}`}
                        onClick={() => toggle(l.id, s, false)}
                        onContextMenu={(e) => { e.preventDefault(); toggle(l.id, s, true); }}>
                        {v > 0 && <span style={{ height: `${v * 100}%` }} />}
                      </div>
                    );
                  })}
                </div>
              </div>
            ))}
            <button onClick={() => { const l = { id: uid("l"), name: `Lane ${q.lanes.length + 1}`, mute: false, actions: [], envelope: null }; onChange({ ...q, lanes: [...q.lanes, l] }); setLane(l.id); }}>+ LANE</button>
          </div>
        </div>
      )}

      {selLane && <LaneEditor key={selLane.id} l={selLane} outputs={outputs} outStatus={outStatus} sent={sentOf(selLane)} onChange={setLaneObj}
        onRemove={() => { onChange({ ...q, lanes: q.lanes.filter((x) => x.id !== selLane.id) }); setLane(null); }} />}
    </div>
  );
}

// Flash a lane for a moment after it sent; red when the output dropped it.
const flash = (v?: SentView) => (!v || v.age_ms < -20 || v.age_ms > 250 ? "" : v.ok ? "sent" : "dropped");
const sentText = (v: SentView) => `${v.kind} → ${v.output} ${v.address}${v.args ? ` ${v.args}` : ""}${v.ok ? "" : " (dropped: output not armed or missing)"}`;
const ago = (ms: number) => (ms < 0 ? "scheduled" : ms < 1000 ? `${Math.round(ms)} ms ago` : ms < 60000 ? `${(ms / 1000).toFixed(1)} s ago` : `${Math.round(ms / 60000)} min ago`);

function LaneEditor({ l, outputs, outStatus, sent, onChange, onRemove }: { l: SeqLane; outputs: string[]; outStatus: OutputStatus[]; sent?: SentView; onChange: (l: SeqLane) => void; onRemove: () => void }) {
  const e = l.envelope;
  // Name every output this lane sends to that cannot send right now.
  const used = [...new Set([...l.actions.map((a) => a.output), ...(e ? [e.output] : [])])];
  const problems = used.flatMap((o) => {
    const s = outStatus.find((x) => x.id === o);
    if (!s) return [`output "${o}" does not exist`];
    if (!s.enabled) return [`output "${s.name}" is disabled`];
    if (!s.armed) return [`output "${s.name}" is not armed, nothing is sent (ARM it in the Outputs tab)`];
    return [];
  });
  const setE = (p: Partial<Envelope>) => e && onChange({ ...l, envelope: { ...e, ...p } });
  const setT = (t: EnvTarget) => setE({ target: t });
  const num = (v: number, f: (x: number) => void, w = 64, step = 0.05) => (
    <input type="number" value={v} step={step} onChange={(ev) => f(+ev.target.value)} style={{ width: w }} />
  );
  return (
    <div className="card laneedit">
      <div className="seqhead">
        <label>Lane <input value={l.name} onChange={(ev) => onChange({ ...l, name: ev.target.value })} style={{ width: 160 }} /></label>
        <span className="spacer" />
        <button className="danger" onClick={onRemove}>REMOVE LANE</button>
      </div>
      {problems.map((p) => <p key={p} className="hint warn">⚠ {p}</p>)}
      <p className={`lastsent ${sent && !sent.ok ? "warn" : ""}`}>
        Last sent: {sent ? <><code>{sentText(sent)}</code> · {ago(sent.age_ms)}</> : <span className="hint">{l.actions.length && l.actions.every((a) => a.type === "dmx") && !l.envelope ? "DMX is not listed here (one message per frame); see the Monitor tab with DMX on" : "nothing yet (saved, started, step switched on in the playing pattern?)"}</span>}
      </p>
      <div className="grid2">
        <div>
          <h4>Triggers on each step</h4>
          <table className="tbl small"><tbody>
            {l.actions.map((a, i) => (
              <tr key={i}><td>{describeActions([a])}</td>
                <td><button onClick={() => onChange({ ...l, actions: l.actions.filter((_, j) => j !== i) })}>✕</button></td></tr>
            ))}
          </tbody></table>
          <ActionBuilder outputs={outputs} onAdd={(a) => onChange({ ...l, actions: [...l.actions, a] })} />
          <p className="hint">OSC args may use {`{"type":"velocity"}`} (step velocity 0…1). MIDI note velocity is scaled by the step.</p>
        </div>
        <div>
          <h4>Envelope <label><input type="checkbox" checked={!!e} onChange={(ev) => onChange({ ...l, envelope: ev.target.checked ? defaultEnvelope(outputs[0] ?? "") : null })} /> on</label></h4>
          {e && (
            <>
              <EnvPreview e={e} />
              <div className="envform">
                <label>Output <select value={e.output} onChange={(ev) => setE({ output: ev.target.value })}>{outputs.map((o) => <option key={o}>{o}</option>)}</select></label>
                <label>Target <select value={e.target.type} onChange={(ev) => {
                  const t = ev.target.value;
                  setT(t === "osc" ? { type: "osc", address: "/composition/layers/1/video/opacity" } : t === "midi_cc" ? { type: "midi_cc", channel: 1, cc: 1 } : { type: "dmx", channel: 1 });
                }}><option value="osc">OSC float</option><option value="midi_cc">MIDI CC</option><option value="dmx">DMX channel</option></select></label>
                {e.target.type === "osc" && <label>Address <input value={e.target.address} onChange={(ev) => setT({ type: "osc", address: ev.target.value })} style={{ width: 260 }} /></label>}
                {e.target.type === "midi_cc" && <>
                  <label>Ch {num(e.target.channel, (v) => setT({ type: "midi_cc", channel: v, cc: (e.target as { cc: number }).cc }), 50, 1)}</label>
                  <label>CC {num(e.target.cc, (v) => setT({ type: "midi_cc", channel: (e.target as { channel: number }).channel, cc: v }), 50, 1)}</label>
                </>}
                {e.target.type === "dmx" && <label>Channel {num(e.target.channel, (v) => setT({ type: "dmx", channel: v }), 64, 1)}</label>}
                <label>Min {num(e.min, (v) => setE({ min: v }))}</label>
                <label>Max {num(e.max, (v) => setE({ max: v }))}</label>
                <label>Attack {num(e.attack, (v) => setE({ attack: Math.max(0, v) }))}</label>
                <label>Hold {num(e.hold, (v) => setE({ hold: Math.max(0, v) }))}</label>
                <label>Release {num(e.release, (v) => setE({ release: Math.max(0, v) }))}</label>
                <label>Unit <select value={e.unit} onChange={(ev) => setE({ unit: ev.target.value as Envelope["unit"] })}><option value="beats">beats</option><option value="ms">ms</option></select></label>
                <label>Curve <select value={e.curve} onChange={(ev) => setE({ curve: ev.target.value as Envelope["curve"] })}><option value="linear">linear</option><option value="exponential">exponential</option><option value="smooth">smooth</option></select></label>
                <label>Rate {num(e.rate_hz, (v) => setE({ rate_hz: Math.max(1, Math.min(200, v)) }), 60, 10)} Hz</label>
                <label><input type="checkbox" checked={e.velocity} onChange={(ev) => setE({ velocity: ev.target.checked })} /> peak × velocity</label>
              </div>
              <p className="hint">OSC float works with Resolume, MadMapper, ONYX and MagicQ parameters. MIDI/DMX: min/max are 0…1.</p>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

function EnvPreview({ e }: { e: Envelope }) {
  const path = useMemo(() => {
    const total = Math.max(e.attack + e.hold + e.release, 1e-6);
    const W = 280, H = 60;
    const pts: string[] = [];
    for (let i = 0; i <= 80; i++) {
      const t = (i / 80) * total * 1.15;
      let lv = 0;
      if (t < e.attack) { const x = t / e.attack; lv = e.curve === "linear" ? x : e.curve === "exponential" ? x * x : 0.5 - 0.5 * Math.cos(Math.PI * x); }
      else if (t < e.attack + e.hold) lv = 1;
      else if (t < total) { const x = (t - e.attack - e.hold) / e.release; lv = e.curve === "linear" ? 1 - x : e.curve === "exponential" ? (1 - x) ** 2 : 0.5 + 0.5 * Math.cos(Math.PI * x); }
      pts.push(`${((i / 80) * W).toFixed(1)},${(H - 4 - lv * (H - 8)).toFixed(1)}`);
    }
    return `M${pts.join(" L")}`;
  }, [e.attack, e.hold, e.release, e.curve]);
  return (
    <div className="envwrap">
      <svg className="envprev" viewBox="0 0 280 60" preserveAspectRatio="none"><path d={path} /></svg>
      <span>A {e.attack} · H {e.hold} · R {e.release} {e.unit}</span>
    </div>
  );
}
