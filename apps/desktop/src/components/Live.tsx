import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import { useLiveBeat } from "../hooks";
import { mix, useThemeColors } from "../theme";
import type { AudioView, ClockSnapshot, EngineStatus } from "../types";
import { SOURCE_LABEL } from "../types";

const pct = (x: number) => `${Math.round(x * 100)}%`;

export function TopBar({ status, sim }: { status: EngineStatus | null; sim: boolean }) {
  const { pos, snap } = useLiveBeat();
  const s = snap ?? status?.clock ?? null;
  const bpb = s?.beats_per_bar ?? 4;
  const beat = Math.floor(pos);
  const origin = s ? s.beat_number - s.beat_in_bar : 0;
  const inBar = ((((beat - origin) % bpb) + bpb) % bpb);
  const bar = s ? s.bar_number + Math.floor((beat - origin) / bpb) : 0;
  const six = Math.min(3, Math.floor((pos - beat) * 4));
  const anyArmed = status?.outputs.some((o) => o.armed) ?? false;
  const st = s?.status ?? "idle";
  return (
    <header className="topbar">
      <div className="brand">
        SYNC<span>CORE</span>
        {sim && <em className="badge warn" title="No engine connected – data is simulated">SIMULATION</em>}
      </div>
      <div className="bpm" title="Master clock tempo">
        <b>{s && s.bpm > 0 ? s.bpm.toFixed(2) : "---.--"}</b>
        <small>BPM</small>
      </div>
      <div className="bbt" title="bar . beat . sixteenth">
        {s && s.bpm > 0 ? `${bar + 1}.${inBar + 1}.${six + 1}` : "-.-.-"}
      </div>
      <div className="beats">
        {Array.from({ length: bpb }, (_, i) => {
          const on = i === inBar && pos - beat < 0.35 && st !== "idle";
          return <i key={i} className={`${i === 0 ? "down" : ""} ${on ? "on" : ""}`} />;
        })}
      </div>
      <div className="clockinfo">
        <span className={`pill ${st}`}>{st.toUpperCase()}</span>
        <span className="src">{s?.active_source ? SOURCE_LABEL[s.active_source] : "no source"}</span>
        <div className="meter" title="Clock confidence">
          <div style={{ width: pct(s?.confidence ?? 0) }} />
        </div>
      </div>
      <div className="inlevel" title="Input level (audio analysis)">
        <span>INPUT</span>
        <div className="lvl"><div style={{ width: pct(Math.max(0, Math.min(1, ((status?.audio.rms_db ?? -90) + 60) / 60))) }} /></div>
        <small>{status?.audio.running ? `${(status.audio.rms_db ?? -90).toFixed(0)} dB` : "off"}</small>
      </div>
      <button className={`arm ${anyArmed ? "armed" : ""}`} onClick={() => api.command({ cmd: "arm_all", arg: !anyArmed })} title="Outputs start disarmed. Arm to send to the show.">
        {anyArmed ? "● ARMED – DISARM ALL" : "ARM ALL OUTPUTS"}
      </button>
    </header>
  );
}

function PhaseBars({ pos, snap }: { pos: number; snap: ClockSnapshot | null }) {
  const bpb = snap?.beats_per_bar ?? 4;
  const origin = snap ? snap.beat_number - snap.beat_in_bar : 0;
  const barPhase = (((pos - origin) / bpb) % 1 + 1) % 1;
  const beatPhase = ((pos % 1) + 1) % 1;
  return (
    <div className="phases">
      {[
        ["Beat", beatPhase],
        ["Bar", barPhase],
        ["1/8", ((pos * 2) % 1 + 1) % 1],
        ["1/16", ((pos * 4) % 1 + 1) % 1],
      ].map(([l, v]) => (
        <div key={l as string} className="phase">
          <label>{l as string}</label>
          <div className="track">
            <div style={{ width: `${(v as number) * 100}%` }} />
          </div>
        </div>
      ))}
    </div>
  );
}

function useCanvas(draw: (ctx: CanvasRenderingContext2D, w: number, h: number) => void, deps: unknown[]) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const c = ref.current;
    if (!c) return;
    const dpr = window.devicePixelRatio || 1;
    const w = c.clientWidth;
    const h = c.clientHeight;
    if (c.width !== w * dpr || c.height !== h * dpr) {
      c.width = w * dpr;
      c.height = h * dpr;
    }
    const ctx = c.getContext("2d")!;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    draw(ctx, w, h);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
  return ref;
}

function Waveform({ audio }: { audio: AudioView }) {
  const th = useThemeColors();
  const ref = useCanvas(
    (ctx, w, h) => {
      const wf = audio.waveform;
      const n = Math.min(wf.length, 600);
      const pts = wf.slice(-n);
      ctx.fillStyle = th.a1;
      const bw = w / 600;
      pts.forEach(([mn, mx], i) => {
        const x = w - (n - i) * bw;
        const y0 = h / 2 - mx * h * 0.48;
        const y1 = h / 2 - mn * h * 0.48;
        ctx.fillRect(x, y0, Math.max(1, bw), Math.max(1, y1 - y0));
      });
      ctx.fillStyle = mix(th.bg, th.text, 0.15);
      ctx.fillRect(0, h / 2, w, 1);
    },
    [audio.waveform, th],
  );
  return <canvas ref={ref} className="wave" />;
}

function Spectrum({ audio }: { audio: AudioView }) {
  const th = useThemeColors();
  const ref = useCanvas(
    (ctx, w, h) => {
      const sp = audio.spectrum_db;
      const bw = w / Math.max(1, sp.length);
      sp.forEach((db, i) => {
        const v = Math.max(0, Math.min(1, (db + 90) / 90));
        ctx.fillStyle = mix(th.a1, th.a2, i / Math.max(1, sp.length - 1));
        ctx.fillRect(i * bw + 1, h - v * h, bw - 2, v * h);
      });
    },
    [audio.spectrum_db, th],
  );
  return <canvas ref={ref} className="spectrum" />;
}

export function LivePanel({ status }: { status: EngineStatus }) {
  const { pos, snap } = useLiveBeat();
  const a = status.audio;
  const [bpmInput, setBpmInput] = useState("");
  const bands = ["Low", "Mid", "High", "Air"];
  return (
    <div className="live">
      <section className="card span2">
        <h3>
          Audio <small>{a.running ? a.source : a.error ?? "off"}</small>
        </h3>
        <Waveform audio={a} />
        <div className="row">
          <Spectrum audio={a} />
          <div className="bands">
            {bands.map((b, i) => (
              <div key={b} className="band">
                <div className="track v">
                  <div style={{ height: pct(Math.min(1, a.band_odf[i] ?? 0)) }} />
                </div>
                <label>{b}</label>
              </div>
            ))}
          </div>
        </div>
        <div className="kv">
          <span>Analysis BPM <b>{a.bpm?.toFixed(2) ?? "-"}</b></span>
          <span>Tempo conf. <b>{pct(a.tempo_confidence)}</b></span>
          <span>Downbeat conf. <b>{pct(a.downbeat_confidence)}</b></span>
          <span>Section <b className={`sec ${a.section ?? ""}`}>{a.section ?? "-"}</b></span>
          <span>Level <b>{a.rms_db.toFixed(1)} dB</b></span>
          <span>{a.locked ? <b className="ok">LOCKED</b> : <b className="warn">SEARCHING</b>}</span>
          {a.manual_tempo && <span><b className="warn">MANUAL TEMPO</b></span>}
        </div>
      </section>
      <section className="card">
        <h3>Clock</h3>
        <PhaseBars pos={pos} snap={snap} />
        <div className="kv col">
          <span>Phase error <b>{((snap?.phase_error_beats ?? 0) * (60000 / Math.max(1, snap?.bpm ?? 120))).toFixed(1)} ms</b></span>
          <span>Beat # <b>{snap?.beat_number ?? "-"}</b></span>
          <span>Detection delay <b>{a.detection_delay_ms.toFixed(0)} ms</b> <small>(compensated by prediction)</small></span>
        </div>
      </section>
      <section className="card">
        <h3>Manual</h3>
        <div className="buttons">
          <button className="big" onMouseDown={() => api.command({ cmd: "tap" })}>TAP</button>
          <button onClick={() => api.command({ cmd: "beat_now" })} title="Align the beat to now">BEAT NOW</button>
          <button onClick={() => api.command({ cmd: "downbeat_now" })} title="Declare now as bar start">DOWNBEAT NOW</button>
          <button onClick={() => api.command({ cmd: "release_downbeat" })}>AUTO DOWNBEAT</button>
          <button onClick={() => api.command({ cmd: "halve_tempo" })}>½ ×</button>
          <button onClick={() => api.command({ cmd: "double_tempo" })}>2 ×</button>
          {[-10, -1, 1, 10].map((ms) => (
            <button key={ms} onClick={() => api.command({ cmd: "nudge_ms", arg: ms })}>
              {ms > 0 ? `+${ms}` : ms} ms
            </button>
          ))}
          <button onClick={() => api.command({ cmd: "reset_analysis" })}>RESET ANALYSIS</button>
        </div>
        <form
          className="bpmform"
          onSubmit={(e) => {
            e.preventDefault();
            const v = parseFloat(bpmInput);
            api.command({ cmd: "set_manual_bpm", arg: Number.isFinite(v) && v > 20 ? v : null });
          }}
        >
          <input value={bpmInput} onChange={(e) => setBpmInput(e.target.value)} placeholder="BPM" inputMode="decimal" />
          <button type="submit">SET BPM</button>
          <button type="button" onClick={() => { setBpmInput(""); api.command({ cmd: "set_manual_bpm", arg: null }); }}>AUTO</button>
        </form>
      </section>
      <section className="card">
        <h3>Sources</h3>
        <table className="tbl">
          <tbody>
            {status.sources.map((s) => (
              <tr key={s.source} className={s.active ? "active" : ""}>
                <td><i className={`dot ${s.healthy ? "ok" : s.enabled ? "bad" : "off"}`} /></td>
                <td>{SOURCE_LABEL[s.source]}</td>
                <td className="num">{s.bpm ? s.bpm.toFixed(2) : "–"}</td>
                <td className="num">{s.age_ms != null ? `${s.age_ms.toFixed(0)} ms` : "–"}</td>
                <td className="num">{pct(s.confidence)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
    </div>
  );
}
