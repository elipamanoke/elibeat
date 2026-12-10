// Hardware controllers (APC40 mkII, APC mini mk2, Launchpad X, Launch Control XL, generic):
// device drawing coloured by binding, binding editor (learn / identify, engine
// commands, actions to any output, value targets), and a "button → functions"
// overview that can be filtered by program. Edits are local until SAVE.
import { useEffect, useMemo, useState } from "react";
import { api } from "../api";
import type {
  Action, Binding, ControlCommand, ControllerProfile, ControllerSetup, EngineConfig, EngineStatus, Feedback, MidiIn,
  ProfileControl, ValueTarget,
} from "../types";
import { ActionBuilder, describeActions } from "./Show";

const uid = (p: string) => `${p}${Math.random().toString(36).slice(2, 7)}`;
const PX = 56;

const COMMANDS: { cmd: ControlCommand["cmd"]; label: string; needs?: "rule" | "seq" | "seqpat" | "ms" }[] = [
  { cmd: "tap", label: "Tap tempo" }, { cmd: "beat_now", label: "Beat now (resync)" }, { cmd: "downbeat_now", label: "Downbeat now" },
  { cmd: "halve_tempo", label: "Tempo ÷2" }, { cmd: "double_tempo", label: "Tempo ×2" }, { cmd: "nudge_ms", label: "Nudge (ms)", needs: "ms" },
  { cmd: "arm_all", label: "Arm all outputs" }, { cmd: "disarm_all", label: "Disarm all outputs" }, { cmd: "toggle_arm_all", label: "Toggle arm all" },
  { cmd: "clock_stop", label: "Clock stop" }, { cmd: "clock_resume", label: "Clock resume" }, { cmd: "test_rule", label: "Fire trigger rule", needs: "rule" },
  { cmd: "seq_start", label: "Sequencer start", needs: "seq" }, { cmd: "seq_stop", label: "Sequencer stop", needs: "seq" },
  { cmd: "seq_toggle", label: "Sequencer start/stop", needs: "seq" }, { cmd: "seq_jump", label: "Sequencer → pattern", needs: "seqpat" },
  { cmd: "seq_stop_all", label: "Stop all sequencers" },
];

export function describeCommand(c: ControlCommand, config: EngineConfig | null): string {
  const base = COMMANDS.find((x) => x.cmd === c.cmd)?.label ?? c.cmd;
  const seqName = (id: string) => config?.sequencers?.find((s) => s.id === id)?.name ?? id;
  switch (c.cmd) {
    case "nudge_ms": return `${base} ${c.ms > 0 ? "+" : ""}${c.ms}`;
    case "test_rule": return `${base}: ${config?.rules.find((r) => r.id === c.id)?.name ?? c.id}`;
    case "seq_start": case "seq_stop": case "seq_toggle": return `${base}: ${seqName(c.id)}`;
    case "seq_jump": {
      const s = config?.sequencers?.find((q) => q.id === c.id);
      return `${seqName(c.id)} → ${s?.patterns[c.pattern]?.name ?? `#${c.pattern + 1}`}`;
    }
    default: return base;
  }
}

const describeInput = (m: MidiIn | null | undefined) =>
  !m ? "not mapped" : `${m.type === "note" ? `note ${m.note}` : `CC ${m.cc}`}${m.channel == null ? "" : ` ch${m.channel + 1}`}`;

/** Programs a binding talks to: output ids of actions/values, plus "SYNC CORE" for engine commands. */
function bindingTargets(b: Binding): string[] {
  const s = new Set<string>();
  [...b.press, ...b.release].forEach((a) => s.add(a.output));
  b.values.forEach((v) => s.add(v.output));
  if (b.commands.length) s.add("SYNC CORE");
  return [...s];
}

const isBound = (b: Binding | undefined) => !!b && (b.commands.length + b.press.length + b.release.length + b.values.length > 0);

/** Profile with flip_grid applied (mirrors the y of clip* controls, as sc-control does). */
function effectiveControls(p: ControllerProfile, flip: boolean): ProfileControl[] {
  if (!flip) return p.controls;
  const clips = p.controls.filter((c) => c.id.startsWith("clip"));
  if (!clips.length) return p.controls;
  const minY = Math.min(...clips.map((c) => c.y));
  const maxY = Math.max(...clips.map((c) => c.y));
  return p.controls.map((c) => (c.id.startsWith("clip") ? { ...c, y: minY + maxY - c.y } : c));
}

function newSetup(p: ControllerProfile, n: number): ControllerSetup {
  return { id: uid("ctl"), name: `${p.name}${n > 1 ? ` ${n}` : ""}`, enabled: true, profile: p.id, in_port: p.port_hints[0] ?? "", out_port: "", lcxl_template: 8, flip_grid: false, learned: {}, bindings: [] };
}

const newBinding = (control: string, label: string): Binding => ({
  control, label, color: "#3fe0ff", feedback: { type: "press" }, commands: [], press: [], release: [], values: [],
});

export function ControllersPanel({ status, config, onReload }: { status: EngineStatus; config: EngineConfig | null; onReload: () => void }) {
  const [profiles, setProfiles] = useState<ControllerProfile[]>([]);
  const [ports, setPorts] = useState<{ ins: string[]; outs: string[] }>({ ins: [], outs: [] });
  const [setups, setSetups] = useState<ControllerSetup[] | null>(null);
  const [dirty, setDirty] = useState(false);
  const [sel, setSel] = useState(0);
  const [ctl, setCtl] = useState<string | null>(null);
  const [filter, setFilter] = useState("all");
  const [msg, setMsg] = useState<string | null>(null);

  useEffect(() => {
    api.controllerProfiles().then(setProfiles).catch((e) => setMsg(String(e)));
    api.devices().then((d) => setPorts({ ins: d.midi_in, outs: d.midi_out })).catch(() => {});
  }, []);
  useEffect(() => {
    if (config && !dirty) setSetups(structuredClone(config.controllers ?? []));
  }, [config, dirty]);

  // A learned input arrives in the status; fold it into the local copy so a later SAVE keeps it.
  const learned = status.controllers?.learned;
  const learnedKey = learned ? `${learned.controller}/${learned.control}/${JSON.stringify(learned.input)}` : "";
  useEffect(() => {
    if (!learned || !learned.control) return;
    setSetups((cur) => cur?.map((s) => (s.id === learned.controller ? { ...s, learned: { ...s.learned, [learned.control as string]: learned.input } } : s)) ?? cur);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [learnedKey]);

  if (!config || !setups) return <p className="hint">Loading…</p>;
  const outputs = config.outputs.map((o) => o.id);
  const update = (next: ControllerSetup[]) => { setSetups(next); setDirty(true); };
  const idx = Math.min(sel, setups.length - 1);
  const cur = setups[idx];
  const setCur = (s: ControllerSetup) => update(setups.map((x, i) => (i === idx ? s : x)));
  const prof = cur ? profiles.find((p) => p.id === cur.profile) : undefined;
  const view = status.controllers?.controllers.find((c) => c.id === cur?.id);

  const save = async () => {
    try {
      await api.saveControllers(setups);
      setDirty(false);
      setMsg("saved – controllers reconnect if their ports changed");
      onReload();
    } catch (e) {
      setMsg(String(e));
    }
  };

  return (
    <div className="ctlpanel">
      <div className="seqbar">
        {setups.map((s, i) => {
          const v = status.controllers?.controllers.find((c) => c.id === s.id);
          return (
            <button key={s.id} className={i === idx ? "sel" : ""} onClick={() => { setSel(i); setCtl(null); }}>
              <span className={`dot ${v?.input_connected ? "ok" : v?.error ? "bad" : ""}`} /> {s.name}
            </button>
          );
        })}
        <select value="" onChange={(e) => {
          const p = profiles.find((x) => x.id === e.target.value);
          if (p) { update([...setups, newSetup(p, setups.filter((s) => s.profile === p.id).length + 1)]); setSel(setups.length); setCtl(null); }
        }}>
          <option value="">+ CONTROLLER…</option>
          {profiles.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
        <span className="spacer" />
        {msg && <span className="hint">{msg}</span>}
        <button className="primary" disabled={!dirty} onClick={save}>SAVE</button>
      </div>

      {!cur && <p className="hint">No controller yet. Add one above – APC40 mkII, APC mini mk2, Launchpad X, Launch Control XL or a generic MIDI device.</p>}
      {cur && prof && (
        <div className="ctlmain">
          <section className="card ctldev" style={{ width: prof.width * PX + 34 }}>
            <div className="row wrap">
              <label>Name <input value={cur.name} onChange={(e) => setCur({ ...cur, name: e.target.value })} /></label>
              <label><input type="checkbox" checked={cur.enabled} onChange={(e) => setCur({ ...cur, enabled: e.target.checked })} /> enabled</label>
              <label>MIDI in <PortPick value={cur.in_port} ports={ports.ins} onChange={(v) => setCur({ ...cur, in_port: v })} /></label>
              <label>MIDI out <PortPick value={cur.out_port} ports={ports.outs} placeholder="same as in" onChange={(v) => setCur({ ...cur, out_port: v })} /></label>
              {prof.id === "launch_control_xl" && (
                <label>Template <select value={cur.lcxl_template} onChange={(e) => setCur({ ...cur, lcxl_template: +e.target.value })}>
                  {Array.from({ length: 16 }, (_, t) => <option key={t} value={t}>{t < 8 ? `User ${t + 1}` : `Factory ${t - 7}`}</option>)}
                </select></label>
              )}
              {prof.id === "apc40_mk2" && (
                <label title="The APC40 mkII document does not say whether clip note 0 is the top or bottom row. Press IDENTIFY on a pad; if the wrong row lights, flip."><input type="checkbox" checked={cur.flip_grid} onChange={(e) => setCur({ ...cur, flip_grid: e.target.checked })} /> flip clip grid</label>
              )}
              <button onClick={() => update(setups.filter((_, i) => i !== idx))}>REMOVE</button>
              <button onClick={() => api.command({ cmd: "controller_learn", arg: { controller: cur.id, control: null } })} title="Press any control on the device: the event shows in the log, nothing is bound">MONITOR</button>
            </div>
            <div className="hint">
              {view ? `in ${view.input_connected ? "connected" : "–"} · out ${view.output_connected ? "connected" : "–"}${view.error ? ` · ${view.error}` : ""}` : "not running (save first)"}
              {" · "}{prof.notes.join(" ")}
            </div>
            <ControllerDrawing profile={prof} setup={cur} selected={ctl} onSelect={setCtl} status={status} />
            <div className="hint">Source: {prof.source}</div>
          </section>
          <section className="card ctledit">
            {ctl ? (
              <BindingEditor
                key={`${cur.id}/${ctl}`} setup={cur} control={effectiveControls(prof, cur.flip_grid).find((c) => c.id === ctl)!}
                outputs={outputs} config={config} learning={view?.learning === ctl}
                onChange={(b) => setCur({ ...cur, bindings: b ? [...cur.bindings.filter((x) => x.control !== ctl), b] : cur.bindings.filter((x) => x.control !== ctl) })}
                onForget={() => { const l = { ...cur.learned }; delete l[ctl]; setCur({ ...cur, learned: l }); }}
              />
            ) : <p className="hint">Click a control in the drawing to bind it. One control can send to several programs at once (e.g. a Resolume clip and an ONYX cue).</p>}
          </section>
        </div>
      )}

      <section className="card">
        <div className="row">
          <h3>Button → functions</h3>
          <span className="spacer" />
          <label>Program <select value={filter} onChange={(e) => setFilter(e.target.value)}>
            <option value="all">all</option>
            <option value="SYNC CORE">SYNC CORE (engine)</option>
            {outputs.map((o) => <option key={o} value={o}>{o}</option>)}
            <option value="multi">2+ programs</option>
          </select></label>
        </div>
        <Overview setups={setups} profiles={profiles} config={config} filter={filter} onPick={(i, c) => { setSel(i); setCtl(c); }} />
      </section>
    </div>
  );
}

function PortPick({ value, ports, placeholder, onChange }: { value: string; ports: string[]; placeholder?: string; onChange: (v: string) => void }) {
  const id = useMemo(() => uid("dl"), []);
  return (
    <>
      <input list={id} value={value} placeholder={placeholder ?? "port name (substring)"} onChange={(e) => onChange(e.target.value)} />
      <datalist id={id}>{ports.map((p) => <option key={p} value={p} />)}</datalist>
    </>
  );
}

function ControllerDrawing({ profile, setup, selected, onSelect, status }: {
  profile: ControllerProfile; setup: ControllerSetup; selected: string | null; onSelect: (id: string) => void; status: EngineStatus;
}) {
  const controls = effectiveControls(profile, setup.flip_grid);
  const recent = new Set((status.controllers?.recent ?? []).filter((e) => e.controller === setup.id).slice(-6).map((e) => e.control));
  const learning = status.controllers?.controllers.find((c) => c.id === setup.id)?.learning;
  return (
    <div className="ctldraw" style={{ width: profile.width * PX, height: profile.height * PX }}>
      {controls.map((c) => {
        const b = setup.bindings.find((x) => x.control === c.id);
        const bound = isBound(b);
        const mapped = c.input || setup.learned[c.id];
        const round = c.kind === "knob" || c.kind === "encoder";
        const cls = ["ctl", c.kind, bound ? "bound" : "", selected === c.id ? "sel" : "", recent.has(c.id) ? "hit" : "", learning === c.id ? "learn" : "", mapped ? "" : "unmapped"].join(" ");
        return (
          <button
            key={c.id} className={cls} onClick={() => onSelect(c.id)}
            title={`${c.label} · ${describeInput(mapped)}${b ? `\n${b.label}` : ""}`}
            style={{
              left: c.x * PX, top: c.y * PX, width: c.w * PX - 4, height: c.h * PX - 4, borderRadius: round ? "50%" : undefined,
              ...(bound ? { background: b!.color, color: onColor(b!.color) } : {}),
            }}
          >
            <span>{bound ? b!.label || c.label : c.label}</span>
          </button>
        );
      })}
    </div>
  );
}

function onColor(hex: string): string {
  const n = parseInt(hex.slice(1), 16);
  const l = 0.299 * ((n >> 16) & 255) + 0.587 * ((n >> 8) & 255) + 0.114 * (n & 255);
  return l > 140 ? "#000" : "#fff";
}

function BindingEditor({ setup, control, outputs, config, learning, onChange, onForget }: {
  setup: ControllerSetup; control: ProfileControl; outputs: string[]; config: EngineConfig; learning: boolean;
  onChange: (b: Binding | null) => void; onForget: () => void;
}) {
  const existing = setup.bindings.find((x) => x.control === control.id);
  const b = existing ?? newBinding(control.id, control.label);
  const set = (p: Partial<Binding>) => onChange({ ...b, ...p });
  const input = control.input ?? setup.learned[control.id] ?? null;
  const continuous = control.kind === "fader" || control.kind === "knob" || control.kind === "encoder";
  const seqs = config.sequencers ?? [];
  return (
    <div className="bindedit">
      <div className="row">
        <h3>{control.label}</h3>
        <span className="hint">{control.kind} · {describeInput(input)}{!control.input && setup.learned[control.id] ? " (learned)" : ""}</span>
        <span className="spacer" />
        <button className={learning ? "primary" : ""} onClick={() => api.command(learning ? { cmd: "controller_cancel_learn" } : { cmd: "controller_learn", arg: { controller: setup.id, control: control.id } })}>
          {learning ? "PRESS IT NOW… (cancel)" : "LEARN"}
        </button>
        {setup.learned[control.id] && <button onClick={onForget}>FORGET</button>}
        <button onClick={() => api.command({ cmd: "controller_identify", arg: { controller: setup.id, control: control.id } })} title="Lights this control white for 1 s">IDENTIFY</button>
      </div>
      <div className="row wrap">
        <label>Label <input value={b.label} onChange={(e) => set({ label: e.target.value })} /></label>
        <label>Colour <input type="color" value={b.color} onChange={(e) => set({ color: e.target.value })} /></label>
        <label>LED <FeedbackPick value={b.feedback} seqs={seqs} onChange={(feedback) => set({ feedback })} /></label>
        {existing && <button onClick={() => onChange(null)}>CLEAR</button>}
      </div>

      <h4>SYNC CORE commands</h4>
      <ul className="bindlist">
        {b.commands.map((c, i) => (
          <li key={i}>{describeCommand(c, config)} <button onClick={() => set({ commands: b.commands.filter((_, j) => j !== i) })}>×</button></li>
        ))}
      </ul>
      <CommandBuilder config={config} onAdd={(c) => set({ commands: [...b.commands, c] })} />

      <h4>On press</h4>
      <ActionList actions={b.press} onChange={(press) => set({ press })} />
      <ActionBuilder outputs={outputs} onAdd={(a) => set({ press: [...b.press, a] })} />
      <h4>On release</h4>
      <ActionList actions={b.release} onChange={(release) => set({ release })} />
      <ActionBuilder outputs={outputs} onAdd={(a) => set({ release: [...b.release, a] })} />

      {continuous && (
        <>
          <h4>Value → targets <span className="hint">(position scaled to min…max)</span></h4>
          <ValueList values={b.values} outputs={outputs} onChange={(values) => set({ values })} />
        </>
      )}
    </div>
  );
}

function ActionList({ actions, onChange }: { actions: Action[]; onChange: (a: Action[]) => void }) {
  if (!actions.length) return null;
  return (
    <ul className="bindlist">
      {actions.map((a, i) => <li key={i}>{describeActions([a])} <button onClick={() => onChange(actions.filter((_, j) => j !== i))}>×</button></li>)}
    </ul>
  );
}

function FeedbackPick({ value, seqs, onChange }: { value: Feedback; seqs: NonNullable<EngineConfig["sequencers"]>; onChange: (f: Feedback) => void }) {
  const opts: { key: string; label: string; f: Feedback }[] = [
    { key: "press", label: "lit while pressed", f: { type: "press" } },
    { key: "beat", label: "blink on beat", f: { type: "beat" } },
    { key: "downbeat", label: "blink on downbeat", f: { type: "downbeat" } },
    { key: "armed", label: "on while outputs armed", f: { type: "armed" } },
    ...seqs.map((s) => ({ key: `run:${s.id}`, label: `${s.name} running`, f: { type: "seq_running", id: s.id } as Feedback })),
    ...seqs.flatMap((s) => s.patterns.map((p, i) => ({ key: `pat:${s.id}:${i}`, label: `${s.name} → ${p.name} playing`, f: { type: "seq_pattern", id: s.id, pattern: i } as Feedback }))),
  ];
  const key = value.type === "seq_running" ? `run:${value.id}` : value.type === "seq_pattern" ? `pat:${value.id}:${value.pattern}` : value.type;
  return (
    <select value={key} onChange={(e) => onChange(opts.find((o) => o.key === e.target.value)!.f)}>
      {opts.map((o) => <option key={o.key} value={o.key}>{o.label}</option>)}
    </select>
  );
}

function CommandBuilder({ config, onAdd }: { config: EngineConfig; onAdd: (c: ControlCommand) => void }) {
  const [cmd, setCmd] = useState<ControlCommand["cmd"]>("tap");
  const seqs = config.sequencers ?? [];
  const [ref, setRef] = useState("");
  const [n, setN] = useState(0);
  const needs = COMMANDS.find((c) => c.cmd === cmd)?.needs;
  const build = (): ControlCommand | null => {
    switch (needs) {
      case "ms": return { cmd: "nudge_ms", ms: n || 10 };
      case "rule": return ref ? { cmd: "test_rule", id: ref } : null;
      case "seq": return ref ? ({ cmd, id: ref } as ControlCommand) : null;
      case "seqpat": return ref ? { cmd: "seq_jump", id: ref, pattern: n } : null;
      default: return { cmd } as ControlCommand;
    }
  };
  const ready = build();
  return (
    <div className="row wrap">
      <select value={cmd} onChange={(e) => { setCmd(e.target.value as ControlCommand["cmd"]); setRef(""); setN(0); }}>
        {COMMANDS.map((c) => <option key={c.cmd} value={c.cmd}>{c.label}</option>)}
      </select>
      {needs === "ms" && <input type="number" value={n} step={5} onChange={(e) => setN(+e.target.value)} style={{ width: 70 }} />}
      {needs === "rule" && (
        <select value={ref} onChange={(e) => setRef(e.target.value)}>
          <option value="">rule…</option>{config.rules.map((r) => <option key={r.id} value={r.id}>{r.name}</option>)}
        </select>
      )}
      {(needs === "seq" || needs === "seqpat") && (
        <select value={ref} onChange={(e) => { setRef(e.target.value); setN(0); }}>
          <option value="">sequencer…</option>{seqs.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
        </select>
      )}
      {needs === "seqpat" && ref && (
        <select value={n} onChange={(e) => setN(+e.target.value)}>
          {seqs.find((s) => s.id === ref)?.patterns.map((p, i) => <option key={p.id} value={i}>{p.name}</option>)}
        </select>
      )}
      <button disabled={!ready} onClick={() => ready && onAdd(ready)}>+ COMMAND</button>
    </div>
  );
}

function ValueList({ values, outputs, onChange }: { values: ValueTarget[]; outputs: string[]; onChange: (v: ValueTarget[]) => void }) {
  const setAt = (i: number, v: ValueTarget) => onChange(values.map((x, j) => (j === i ? v : x)));
  const add = () => onChange([...values, { output: outputs[0] ?? "", target: { type: "osc", address: "/composition/layers/1/video/opacity" }, min: 0, max: 1 }]);
  return (
    <div>
      {values.map((v, i) => (
        <div key={i} className="row wrap">
          <select value={v.output} onChange={(e) => setAt(i, { ...v, output: e.target.value })}>{outputs.map((o) => <option key={o}>{o}</option>)}</select>
          <select value={v.target.type} onChange={(e) => {
            const t = e.target.value;
            setAt(i, { ...v, target: t === "osc" ? { type: "osc", address: "/composition/master" } : t === "midi_cc" ? { type: "midi_cc", channel: 0, cc: 1 } : { type: "dmx", channel: 1 }, ...(t === "osc" ? {} : { min: 0, max: 127 }) });
          }}>
            <option value="osc">OSC float</option><option value="midi_cc">MIDI CC</option><option value="dmx">DMX</option>
          </select>
          {v.target.type === "osc" && <input value={v.target.address} onChange={(e) => setAt(i, { ...v, target: { type: "osc", address: e.target.value } })} style={{ width: 280 }} />}
          {v.target.type === "midi_cc" && (() => { const t = v.target; return (<>
            ch <input type="number" min={1} max={16} value={t.channel + 1} onChange={(e) => setAt(i, { ...v, target: { ...t, channel: +e.target.value - 1 } })} style={{ width: 50 }} />
            cc <input type="number" min={0} max={127} value={t.cc} onChange={(e) => setAt(i, { ...v, target: { ...t, cc: +e.target.value } })} style={{ width: 55 }} />
          </>); })()}
          {v.target.type === "dmx" && (() => { const t = v.target; return (<>
            ch <input type="number" min={1} max={512} value={t.channel} onChange={(e) => setAt(i, { ...v, target: { type: "dmx", channel: +e.target.value } })} style={{ width: 60 }} />
          </>); })()}
          min <input type="number" value={v.min} step={0.01} onChange={(e) => setAt(i, { ...v, min: +e.target.value })} style={{ width: 65 }} />
          max <input type="number" value={v.max} step={0.01} onChange={(e) => setAt(i, { ...v, max: +e.target.value })} style={{ width: 65 }} />
          <button onClick={() => onChange(values.filter((_, j) => j !== i))}>×</button>
        </div>
      ))}
      <button disabled={!outputs.length} onClick={add}>+ VALUE TARGET</button>
    </div>
  );
}

function Overview({ setups, profiles, config, filter, onPick }: {
  setups: ControllerSetup[]; profiles: ControllerProfile[]; config: EngineConfig; filter: string; onPick: (i: number, control: string) => void;
}) {
  const rows = setups.flatMap((s, i) => {
    const p = profiles.find((x) => x.id === s.profile);
    return s.bindings.filter(isBound).map((b) => ({ i, s, b, c: p?.controls.find((c) => c.id === b.control), targets: bindingTargets(b) }));
  }).filter((r) => filter === "all" || (filter === "multi" ? r.targets.length > 1 : r.targets.includes(filter)));
  if (!rows.length) return <p className="hint">Nothing bound{filter !== "all" ? " for this filter" : ""}.</p>;
  return (
    <table className="ctltable">
      <thead><tr><th>Controller</th><th>Control</th><th>Label</th><th>Programs</th><th>Functions</th><th>LED</th></tr></thead>
      <tbody>
        {rows.map(({ i, s, b, c, targets }) => (
          <tr key={`${s.id}/${b.control}`} onClick={() => onPick(i, b.control)}>
            <td>{s.name}</td>
            <td>{c?.label ?? b.control}</td>
            <td><span className="swatch" style={{ background: b.color }} /> {b.label}</td>
            <td>{targets.map((t) => <span key={t} className="tag">{t}</span>)}</td>
            <td>
              {[...b.commands.map((x) => describeCommand(x, config)),
                ...b.press.map((a) => `▼ ${describeActions([a])}`),
                ...b.release.map((a) => `▲ ${describeActions([a])}`),
                ...b.values.map((v) => `⇕ ${v.output} ${v.target.type === "osc" ? v.target.address : v.target.type === "midi_cc" ? `CC${v.target.cc}` : `DMX ${v.target.channel}`}`)].join(" · ")}
            </td>
            <td>{b.feedback.type.replace("_", " ")}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
