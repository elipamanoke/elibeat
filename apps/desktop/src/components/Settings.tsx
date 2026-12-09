import { useEffect, useState } from "react";
import { api } from "../api";
import type { Devices, EngineConfig, OutputConfig, Preset } from "../types";

const STYLES = ["techno", "house", "trance", "drum_and_bass", "breakbeat", "half_time"];

function Num({ value, onChange, step = 1, min, max }: { value: number; onChange: (v: number) => void; step?: number; min?: number; max?: number }) {
  return <input type="number" value={value} step={step} min={min} max={max} onChange={(e) => onChange(parseFloat(e.target.value) || 0)} />;
}

export function SettingsPanel({ config, onApply }: { config: EngineConfig | null; onApply: (c: EngineConfig) => Promise<void> }) {
  const [c, setC] = useState<EngineConfig | null>(config);
  const [devices, setDevices] = useState<Devices | null>(null);
  const [presets, setPresets] = useState<Preset[]>([]);
  const [msg, setMsg] = useState<string | null>(null);
  const [raw, setRaw] = useState<string | null>(null);
  useEffect(() => setC(config), [config]);
  useEffect(() => {
    api.devices().then(setDevices).catch(() => {});
    api.presets().then(setPresets).catch(() => {});
  }, []);
  if (!c) return <p className="hint">Loading configuration…</p>;
  const up = (f: (x: EngineConfig) => void) => {
    const n = structuredClone(c);
    f(n);
    setC(n);
  };
  const a = c.audio;
  const setOut = (i: number, o: OutputConfig) => up((x) => (x.outputs[i] = o));
  const gen = c.generators as Record<string, string | number | boolean | null>;
  const outIds = c.outputs.map((o) => o.id);
  const apply = async () => {
    try {
      await onApply(c);
      setMsg("Applied. The engine restarted – all outputs are DISARMED.");
    } catch (e) {
      setMsg(`Rejected: ${e}`);
    }
  };
  return (
    <div className="settings">
      <section className="card">
        <h3>Audio input</h3>
        <label>Source
          <select value={a.mode} onChange={(e) => up((x) => {
            const m = e.target.value;
            x.audio = m === "device" ? { mode: "device", host: null, device: null, sample_rate: null, buffer_frames: 256, channels: [] } : m === "file" ? { mode: "file", path: "", looped: true } : m === "test_signal" ? { mode: "test_signal", style: "techno", bpm: 128 } : { mode: "off" };
          })}>
            <option value="off">Off</option>
            <option value="device">Audio device</option>
            <option value="file">WAV file (looped)</option>
            <option value="test_signal">Built-in test signal</option>
          </select>
        </label>
        {a.mode === "device" && (
          <>
            <label>Device
              <select value={`${a.host ?? ""}|${a.device ?? ""}`} onChange={(e) => up((x) => { const [h, d] = e.target.value.split("|"); x.audio = { ...a, host: h || null, device: d || null }; })}>
                <option value="|">System default</option>
                {devices?.audio.map((d) => <option key={d.host + d.name} value={`${d.host}|${d.name}`}>[{d.host}] {d.name}{d.loopback ? " (loopback)" : ""} – {d.channels} ch</option>)}
              </select>
            </label>
            <label>Buffer (frames)<Num value={a.buffer_frames ?? 256} onChange={(v) => up((x) => (x.audio = { ...a, buffer_frames: v || null }))} /></label>
            <label>Channels (0-based, comma separated; empty = all)
              <input value={a.channels.join(",")} onChange={(e) => up((x) => (x.audio = { ...a, channels: e.target.value.split(",").map((s) => parseInt(s)).filter((n) => !isNaN(n)) }))} />
            </label>
          </>
        )}
        {a.mode === "file" && <label>Path<input value={a.path} onChange={(e) => up((x) => (x.audio = { ...a, path: e.target.value }))} /></label>}
        {a.mode === "test_signal" && (
          <>
            <label>Style<select value={a.style} onChange={(e) => up((x) => (x.audio = { ...a, style: e.target.value }))}>{STYLES.map((s) => <option key={s}>{s}</option>)}</select></label>
            <label>BPM<Num value={a.bpm} step={0.5} onChange={(v) => up((x) => (x.audio = { ...a, bpm: v }))} /></label>
          </>
        )}
        <label>Audio latency compensation (ms)<Num value={c.audio_latency_ms} step={0.5} onChange={(v) => up((x) => (x.audio_latency_ms = v))} /></label>
      </section>

      <section className="card">
        <h3>Timing sources</h3>
        <label className="chk"><input type="checkbox" checked={c.djlink.enabled} onChange={(e) => up((x) => (x.djlink.enabled = e.target.checked))} /> Pro DJ Link (passive: beat packets on UDP 50001)</label>
        <label>DJ Link latency (ms)<Num value={c.djlink.latency_ms} step={0.5} onChange={(v) => up((x) => (x.djlink.latency_ms = v))} /></label>
        <label>Accept subnet (e.g. 169.254.0.0/16)<input value={c.djlink.accept_subnet ?? ""} onChange={(e) => up((x) => (x.djlink.accept_subnet = e.target.value || null))} /></label>
        <label className="chk"><input type="checkbox" checked={c.showkontrol.enabled} onChange={(e) => up((x) => (x.showkontrol.enabled = e.target.checked))} /> ShowKontrol / TCNet</label>
        <label className="chk"><input type="checkbox" checked={c.midi_in.enabled} onChange={(e) => up((x) => (x.midi_in.enabled = e.target.checked))} /> MIDI clock / MTC input</label>
        <label>MIDI input port
          <select value={c.midi_in.port} onChange={(e) => up((x) => (x.midi_in.port = e.target.value))}>
            <option value="">–</option>
            {devices?.midi_in.map((p) => <option key={p}>{p}</option>)}
          </select>
        </label>
        <p className="hint">Network interfaces: {devices?.interfaces.join(" · ") || "–"}</p>
      </section>

      <section className="card span2">
        <h3>Outputs</h3>
        <table className="tbl">
          <thead><tr><th>Id</th><th>Name</th><th>Type</th><th>Target</th><th>Latency ms</th><th /></tr></thead>
          <tbody>
            {c.outputs.map((o, i) => (
              <tr key={i}>
                <td><input value={o.id} onChange={(e) => setOut(i, { ...o, id: e.target.value })} /></td>
                <td><input value={o.name} onChange={(e) => setOut(i, { ...o, name: e.target.value })} /></td>
                <td>{o.kind.type}</td>
                <td className="target">
                  {o.kind.type === "osc" && (<><input value={o.kind.host} onChange={(e) => setOut(i, { ...o, kind: { ...o.kind, host: e.target.value } as OutputConfig["kind"] })} /><Num value={o.kind.port} onChange={(v) => setOut(i, { ...o, kind: { ...o.kind, port: v } as OutputConfig["kind"] })} /></>)}
                  {o.kind.type === "art_net" && (<><input value={o.kind.host} onChange={(e) => setOut(i, { ...o, kind: { ...o.kind, host: e.target.value } as OutputConfig["kind"] })} />U<Num value={o.kind.universe} onChange={(v) => setOut(i, { ...o, kind: { ...o.kind, universe: v } as OutputConfig["kind"] })} /></>)}
                  {o.kind.type === "sacn" && (<>U<Num value={o.kind.universe} min={1} onChange={(v) => setOut(i, { ...o, kind: { ...o.kind, universe: v } as OutputConfig["kind"] })} /></>)}
                  {o.kind.type === "midi" && (
                    <select value={o.kind.port} onChange={(e) => setOut(i, { ...o, kind: { ...o.kind, port: e.target.value } as OutputConfig["kind"] })}>
                      <option>{o.kind.port}</option>
                      {devices?.midi_out.map((p) => <option key={p}>{p}</option>)}
                    </select>
                  )}
                </td>
                <td><Num value={o.latency_ms} step={0.5} onChange={(v) => setOut(i, { ...o, latency_ms: v })} /></td>
                <td><button onClick={() => up((x) => { x.outputs.splice(i, 1); x.rules = x.rules.filter((r) => r.actions.every((ac) => ac.output !== o.id)); })}>REMOVE</button></td>
              </tr>
            ))}
          </tbody>
        </table>
        <div className="buttons">
          <button onClick={() => up((x) => x.outputs.push({ id: `osc${x.outputs.length + 1}`, name: "OSC", enabled: true, latency_ms: 0, zero_on_disarm: true, kind: { type: "osc", host: "127.0.0.1", port: 8000 } }))}>+ OSC</button>
          <button onClick={() => up((x) => x.outputs.push({ id: `midi${x.outputs.length + 1}`, name: "MIDI", enabled: true, latency_ms: 0, zero_on_disarm: true, kind: { type: "midi", port: devices?.midi_out[0] ?? "", virtual_port: false } }))}>+ MIDI</button>
          <button onClick={() => up((x) => x.outputs.push({ id: `artnet${x.outputs.length + 1}`, name: "Art-Net", enabled: true, latency_ms: 0, zero_on_disarm: true, kind: { type: "art_net", host: "2.255.255.255", universe: 0 } }))}>+ Art-Net</button>
          <button onClick={() => up((x) => x.outputs.push({ id: `sacn${x.outputs.length + 1}`, name: "sACN", enabled: true, latency_ms: 0, zero_on_disarm: true, kind: { type: "sacn", universe: 1, unicast: null, priority: 100 } }))}>+ sACN</button>
          {presets.map((p) => (
            <button key={p.id} title={p.setup_notes.join("\n")} onClick={() => up((x) => {
              const taken = new Set(x.outputs.map((o) => o.id));
              x.outputs.push(...p.outputs.filter((o) => !taken.has(o.id)));
              const rt = new Set(x.rules.map((r) => r.id));
              x.rules.push(...p.rules.filter((r) => !rt.has(r.id)));
              setMsg(`${p.name} preset added. ${p.setup_notes.join(" ")}`);
            })}>+ {p.name} preset</button>
          ))}
        </div>
        <h3>Generators</h3>
        <div className="gens">
          {[["midi_clock_output", "MIDI clock (24 PPQN) →"], ["osc_state_output", "OSC state stream →"], ["dmx_beat_output", "DMX beat channels →"]].map(([k, l]) => (
            <label key={k}>{l}
              <select value={(gen[k] as string) ?? ""} onChange={(e) => up((x) => ((x.generators as Record<string, unknown>)[k] = e.target.value || null))}>
                <option value="">off</option>
                {outIds.map((id) => <option key={id}>{id}</option>)}
              </select>
            </label>
          ))}
          <label>DMX beat start channel<Num value={(gen.dmx_beat_channel as number) ?? 1} min={1} max={508} onChange={(v) => up((x) => ((x.generators as Record<string, unknown>).dmx_beat_channel = v))} /></label>
          <label>Trigger look-ahead (ms)<Num value={c.trigger_lookahead_ms} onChange={(v) => up((x) => (x.trigger_lookahead_ms = v))} /></label>
        </div>
      </section>

      <section className="card span2 applybar">
        <button className="primary" onClick={apply}>APPLY &amp; SAVE</button>
        <button onClick={() => setC(config)}>REVERT</button>
        <button onClick={() => setRaw(JSON.stringify(c, null, 2))}>EDIT RAW JSON</button>
        {msg && <span className="hint">{msg}</span>}
        {raw !== null && (
          <div className="editor">
            <textarea value={raw} onChange={(e) => setRaw(e.target.value)} spellCheck={false} />
            <div className="buttons">
              <button onClick={() => { try { setC(JSON.parse(raw)); setRaw(null); } catch (e) { setMsg(String(e)); } }}>USE JSON</button>
              <button onClick={() => setRaw(null)}>CANCEL</button>
            </div>
          </div>
        )}
      </section>
    </div>
  );
}
