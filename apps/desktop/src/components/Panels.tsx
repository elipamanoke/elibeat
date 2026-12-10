import { useEffect, useState } from "react";
import { api } from "../api";
import type { ArbitrationMode, EngineStatus, LogEntry, SourceKind, TriggerRule, EngineConfig, LinkSettings } from "../types";
import { SOURCE_LABEL } from "../types";

export function SourcesPanel({ status, config }: { status: EngineStatus; config: EngineConfig | null }) {
  const mode = config?.sync.mode ?? { mode: "priority" };
  const setMode = (m: ArbitrationMode) => api.command({ cmd: "set_arbitration", arg: m });
  const dj = status.djlink;
  return (
    <div className="grid2">
      <section className="card">
        <h3>Arbitration</h3>
        <div className="seg">
          {(["priority", "auto"] as const).map((m) => (
            <button key={m} className={mode.mode === m ? "sel" : ""} onClick={() => setMode({ mode: m })}>{m.toUpperCase()}</button>
          ))}
          <select value={mode.mode === "fixed" ? mode.source : ""} onChange={(e) => e.target.value && setMode({ mode: "fixed", source: e.target.value as SourceKind })}>
            <option value="">FIXED…</option>
            {Object.entries(SOURCE_LABEL).map(([k, l]) => <option key={k} value={k}>{l}</option>)}
          </select>
        </div>
        <p className="hint">Priority: {config?.sync.priority.map((k) => SOURCE_LABEL[k]).join(" › ")}. Switching to a better source needs {config?.sync.switch_dwell_ms ?? 1000} ms of stable health; failover away from a lost source is immediate and phase-continuous.</p>
        <table className="tbl">
          <thead><tr><th>Source</th><th>Health</th><th>BPM</th><th>Age</th><th>Enabled</th></tr></thead>
          <tbody>
            {status.sources.map((s) => (
              <tr key={s.source} className={s.active ? "active" : ""}>
                <td>{SOURCE_LABEL[s.source]}{s.active && <em className="badge">ACTIVE</em>}</td>
                <td><i className={`dot ${s.healthy ? "ok" : s.enabled ? "bad" : "off"}`} /> {s.healthy ? "healthy" : s.enabled ? "no signal" : "off"}</td>
                <td className="num">{s.bpm?.toFixed(2) ?? "–"}</td>
                <td className="num">{s.age_ms != null ? `${s.age_ms.toFixed(0)} ms` : "–"}</td>
                <td><input type="checkbox" checked={s.enabled} onChange={(e) => api.command({ cmd: "set_source_enabled", arg: { source: s.source, enabled: e.target.checked } })} /></td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
      <AbletonLinkCard status={status} config={config} />
      <section className="card">
        <h3>Pro DJ Link <small>{dj.enabled ? `ports ${dj.bound_ports.join("/")} · ${dj.packets} packets` : "disabled"}</small></h3>
        {dj.errors.map((e) => <p key={e} className="err">{e}</p>)}
        <table className="tbl">
          <thead><tr><th>#</th><th>Name</th><th>BPM</th><th>Pitch</th><th>Beat</th><th>State</th></tr></thead>
          <tbody>
            {dj.players.length === 0 && <tr><td colSpan={6} className="hint">No players seen. Connect to the DJ network (link-local 169.254.x.x is typical).</td></tr>}
            {dj.players.map((p) => (
              <tr key={p.device} className={dj.master === p.device ? "active" : ""}>
                <td>{p.device}</td>
                <td>{p.name}{dj.master === p.device && <em className="badge">MASTER</em>}</td>
                <td className="num">{p.effective_bpm.toFixed(2)}</td>
                <td className="num">{((p.pitch - 1) * 100).toFixed(2)}%</td>
                <td className="num">{p.beat_in_bar}</td>
                <td>{p.playing ? "▶ playing" : "❚❚"}{p.on_air ? " · on air" : ""}</td>
              </tr>
            ))}
          </tbody>
        </table>
        <h3>ShowKontrol / TCNet</h3>
        <p className="hint">{!status.showkontrol.available ? "This build has no TCNet support (build with --features tcnet)." : status.showkontrol.enabled ? `${status.showkontrol.nodes} TCNet node(s), ${status.showkontrol.attached ? "DJ data attached" : "waiting for DJ data"}` : "disabled"}</p>
        <h3>MIDI input</h3>
        <p className="hint">
          {status.midi_in.enabled ? `${status.midi_in.port}: ${status.midi_in.connected ? "connected" : status.midi_in.error ?? "not connected"} · clock ${status.midi_in.bpm?.toFixed(2) ?? "–"} BPM (jitter ${status.midi_in.jitter_us.toFixed(0)} µs)` : "disabled"}
          {status.midi_in.timecode && ` · MTC ${[status.midi_in.timecode.hours, status.midi_in.timecode.minutes, status.midi_in.timecode.seconds, status.midi_in.timecode.frames].map((x) => String(x).padStart(2, "0")).join(":")} @ ${status.midi_in.timecode.fps}`}
        </p>
      </section>
    </div>
  );
}

export function OutputsPanel({ status }: { status: EngineStatus }) {
  return (
    <section className="card">
      <h3>Outputs <small>start disarmed · arming sends to the show</small></h3>
      <table className="tbl">
        <thead><tr><th>Output</th><th>Target</th><th>Link</th><th>Sent</th><th>Late drops</th><th>Errors</th><th>Send timing (mean / max)</th><th /></tr></thead>
        <tbody>
          {status.outputs.length === 0 && <tr><td colSpan={8} className="hint">No outputs configured – add them in Settings or from a preset.</td></tr>}
          {status.outputs.map((o) => (
            <tr key={o.id} className={o.armed ? "armedrow" : ""}>
              <td>{o.name} <small>{o.id}</small></td>
              <td>{o.kind}</td>
              <td><i className={`dot ${o.connected ? "ok" : "bad"}`} /> {o.error && <span className="err" title={o.error}>{o.error.slice(0, 40)}</span>}</td>
              <td className="num">{o.sent}</td>
              <td className="num">{o.dropped_late}</td>
              <td className="num">{o.errors}</td>
              <td className="num">{o.timing.count ? `${(o.timing.sum_us / o.timing.count).toFixed(0)} / ${o.timing.max_us} µs` : "–"}</td>
              <td><button className={o.armed ? "danger" : ""} onClick={() => api.command({ cmd: "arm", arg: { output: o.id, armed: !o.armed } })}>{o.armed ? "DISARM" : "ARM"}</button></td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

function describe(r: TriggerRule): string {
  const c = r.condition;
  const extra = Object.entries(c).filter(([k]) => k !== "type").map(([k, v]) => `${k}=${v}`).join(" ");
  return `${c.type.replaceAll("_", " ")}${extra ? ` (${extra})` : ""}`;
}

export function TriggersPanel({ status, config, onApply }: { status: EngineStatus; config: EngineConfig | null; onApply: (c: EngineConfig) => void }) {
  const [rules, setRules] = useState<TriggerRule[]>([]);
  const [json, setJson] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => setRules(config?.rules ?? []), [config]);
  const push = (r: TriggerRule[]) => {
    setRules(r);
    api.command({ cmd: "set_rules", arg: r });
  };
  return (
    <div className="grid2">
      <section className="card">
        <h3>Trigger rules <small>changes apply live · save in Settings</small></h3>
        <table className="tbl">
          <thead><tr><th>On</th><th>Rule</th><th>When</th><th>Quantize</th><th>Offset</th><th>Actions</th><th /></tr></thead>
          <tbody>
            {rules.map((r, i) => (
              <tr key={r.id}>
                <td><input type="checkbox" checked={r.enabled} onChange={(e) => push(rules.map((x, j) => (j === i ? { ...x, enabled: e.target.checked } : x)))} /></td>
                <td>{r.name}</td>
                <td>{describe(r)}</td>
                <td>{r.quantize.type}</td>
                <td className="num">{r.offset_ms} ms</td>
                <td>{r.actions.map((a) => `${a.type}→${a.output}${a.address ? ` ${a.address}` : ""}`).join(", ")}</td>
                <td><button onClick={() => api.command({ cmd: "test_rule", arg: r.id })} title="Fire once now (output must be armed)">TEST</button></td>
              </tr>
            ))}
          </tbody>
        </table>
        <div className="buttons">
          <button onClick={() => setJson(JSON.stringify(rules, null, 2))}>EDIT JSON</button>
          {config && <button onClick={() => onApply({ ...config, rules })}>SAVE RULES TO CONFIG</button>}
        </div>
        {json !== null && (
          <div className="editor">
            <textarea value={json} onChange={(e) => setJson(e.target.value)} spellCheck={false} />
            {err && <p className="err">{err}</p>}
            <div className="buttons">
              <button onClick={() => { try { push(JSON.parse(json)); setJson(null); setErr(null); } catch (e) { setErr(String(e)); } }}>APPLY</button>
              <button onClick={() => setJson(null)}>CANCEL</button>
            </div>
          </div>
        )}
      </section>
      <section className="card">
        <h3>Fired <small>{status.triggers_fired} total</small></h3>
        <table className="tbl small">
          <tbody>
            {status.recent_triggers.map((f, i) => (
              <tr key={i}><td>{f.rule_name}</td><td>{f.cause.slice(0, 40)}</td><td className="num">{((f.due_ns - f.scheduled_at_ns) / 1e6).toFixed(1)} ms ahead</td></tr>
            ))}
          </tbody>
        </table>
      </section>
    </div>
  );
}

export function LogPanel({ entries, status }: { entries: LogEntry[]; status: EngineStatus }) {
  const m = status.metrics;
  const a = status.audio;
  return (
    <div className="grid2">
      <section className="card">
        <h3>Log</h3>
        <div className="log">
          {entries.slice().reverse().map((e) => (
            <div key={e.seq} className={e.level}><span>{(e.t_ms / 1000).toFixed(3)}</span><b>{e.module}</b>{e.message}</div>
          ))}
        </div>
      </section>
      <section className="card">
        <h3>Measured performance</h3>
        <div className="kv col">
          <span>Core loop wake-up lateness <b>{m.wake_late_mean_us.toFixed(0)} µs mean · {m.wake_late_max_us.toFixed(0)} µs max</b></span>
          <span>Core work per tick <b>{m.work_mean_us.toFixed(1)} µs mean · {m.work_max_us.toFixed(0)} µs max</b></span>
          <span>Core overruns (&gt;5 ms) <b>{m.overruns}</b></span>
          <span>Active source observation age <b>{m.source_latency_ms?.toFixed(1) ?? "–"} ms</b></span>
          <span>Audio analysis load <b>{a.load_pct.toFixed(1)} %</b></span>
          <span>Audio backlog <b>{a.backlog_ms.toFixed(1)} ms</b></span>
          <span>Dropped samples / driver errors <b>{a.dropped_samples} / {a.driver_errors}</b></span>
          <span>Sound card clock drift <b>{a.clock_drift_ppm.toFixed(1)} ppm</b></span>
          <span>Audio reconnects <b>{a.reconnects}</b></span>
          <span>Uptime <b>{m.uptime_s.toFixed(0)} s</b></span>
        </div>
      </section>
    </div>
  );
}

const LINK_DEFAULT: LinkSettings = { enabled: false, quantum: 4, lead: true, start_stop_sync: false, lead_offset_ms: 0 };

/** Ableton Link settings. Wording per the Ableton Link integration guidelines: name "Ableton Link", state "Enabled" / "Disabled". */
function AbletonLinkCard({ status, config }: { status: EngineStatus; config: EngineConfig | null }) {
  const [s, setS] = useState<LinkSettings>(config?.link ?? LINK_DEFAULT);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => { if (config?.link) setS(config.link); }, [config?.link]);
  const v = status.link;
  const apply = async (n: LinkSettings) => {
    setS(n);
    try { await api.setLink(n); setErr(null); } catch (e) { setErr(String(e)); }
  };
  if (v && !v.available) return <section className="card"><h3>Ableton Link</h3><p className="hint">This build was made without Ableton Link.</p></section>;
  return (
    <section className="card">
      <h3>Ableton Link</h3>
      <div className="linkrow">
        <span>Ableton Link</span>
        <button className={s.enabled ? "sel" : ""} onClick={() => apply({ ...s, enabled: !s.enabled })}>{s.enabled ? "Enabled" : "Disabled"}</button>
        {s.enabled && v && (
          <span className="hint">
            {v.peers} {v.peers === 1 ? "Link" : "Links"} · {v.tempo.toFixed(2)} BPM
            {" · "}<span className="linkphase">{Array.from({ length: s.quantum }, (_, i) => <i key={i} className={Math.floor(v.phase) === i ? "on" : ""} />)}</span>
            {v.leading ? " · leading" : v.peers > 0 ? " · following" : ""}
          </span>
        )}
      </div>
      <div className="linkopts">
      <label className="chk"><input type="checkbox" checked={s.lead} onChange={(e) => apply({ ...s, lead: e.target.checked })} /> Lead the session while the master clock is locked to DJ Link / ShowKontrol / audio / MIDI (manual tempo never leads)</label>
      <label className="chk"><input type="checkbox" checked={s.start_stop_sync} onChange={(e) => apply({ ...s, start_stop_sync: e.target.checked })} /> Start Stop Sync</label>
      <label>Quantum (beats)
        <select value={s.quantum} onChange={(e) => apply({ ...s, quantum: +e.target.value })}>{[1, 2, 3, 4, 6, 8, 16].map((q) => <option key={q} value={q}>{q}</option>)}</select>
      </label>
      <label>Lead offset (ms)<input type="number" step={0.5} value={s.lead_offset_ms} onChange={(e) => apply({ ...s, lead_offset_ms: +e.target.value })} /></label>
      </div>
      <p className="hint">When other peers are in the session (Ableton Live, Resolume, Traktor …) Ableton Link is also a timing source; its rank is set in the priority list above.</p>
      {err && <p className="err">{err}</p>}
    </section>
  );
}
