// Message monitor: what SYNC CORE sends (with the rule or sequencer lane it
// came from) and OSC received on a UDP port this app listens on.
import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api";
import type { EngineConfig, MonitorEntry, MonitorPage } from "../types";

const KEEP = 500;

export function MonitorPanel({ config }: { config: EngineConfig | null }) {
  const [rows, setRows] = useState<MonitorEntry[]>([]);
  const [listen, setListen] = useState<MonitorPage["listen"]>(null);
  const [paused, setPaused] = useState(false);
  const [showOut, setShowOut] = useState(true);
  const [showIn, setShowIn] = useState(true);
  const [kinds, setKinds] = useState({ osc: true, midi: true, dmx: false });
  const [filter, setFilter] = useState("");
  const [port, setPort] = useState(7001);
  const [msg, setMsg] = useState<string | null>(null);
  const since = useRef(0);
  const pausedRef = useRef(paused);
  pausedRef.current = paused;

  useEffect(() => {
    let alive = true;
    const id = setInterval(async () => {
      try {
        const p = await api.monitorPoll(since.current);
        if (!alive) return;
        since.current = p.next;
        setListen(p.listen);
        if (!pausedRef.current && p.entries.length) setRows((r) => [...r, ...p.entries].slice(-KEEP));
      } catch {
        /* engine restarting */
      }
    }, 200);
    return () => { alive = false; clearInterval(id); };
  }, []);

  // Rule ids and sequencer lanes by name, so a row says where it came from.
  const origins = useMemo(() => {
    const m = new Map<string, string>();
    for (const r of config?.rules ?? []) m.set(r.id, `rule: ${r.name}`);
    for (const q of config?.sequencers ?? [])
      for (const l of q.lanes) {
        m.set(`seq:${q.id}:${l.id}`, `${q.name} › ${l.name}`);
        m.set(`seq:${q.id}:${l.id}:env`, `${q.name} › ${l.name} (envelope)`);
      }
    m.set("stage", "stage show");
    return m;
  }, [config]);

  const shown = useMemo(() => {
    const f = filter.trim().toLowerCase();
    return rows
      .filter((r) => (r.dir === "out" ? showOut : showIn) && kinds[r.kind])
      .filter((r) => !f || `${r.address} ${r.args} ${r.peer} ${origins.get(r.origin) ?? r.origin}`.toLowerCase().includes(f))
      .slice()
      .reverse();
  }, [rows, showOut, showIn, kinds, filter, origins]);

  const toggleListen = async () => {
    try {
      await api.monitorListen(listen ? null : port);
      setMsg(null);
    } catch (e) {
      setMsg(String(e));
    }
  };

  return (
    <div className="monitor">
      <div className="card monbar">
        <label className="chk"><input type="checkbox" checked={showOut} onChange={(e) => setShowOut(e.target.checked)} /> sent by SYNC CORE</label>
        <label className="chk"><input type="checkbox" checked={showIn} onChange={(e) => setShowIn(e.target.checked)} /> received</label>
        {(["osc", "midi", "dmx"] as const).map((k) => (
          <label key={k} className="chk"><input type="checkbox" checked={kinds[k]} onChange={(e) => setKinds({ ...kinds, [k]: e.target.checked })} /> {k.toUpperCase()}</label>
        ))}
        <input placeholder="filter: address, output, lane…" value={filter} onChange={(e) => setFilter(e.target.value)} style={{ width: 240 }} />
        <span className="spacer" />
        <button className={paused ? "primary" : ""} onClick={() => setPaused(!paused)}>{paused ? "▶ RESUME" : "❚❚ PAUSE"}</button>
        <button onClick={() => { setRows([]); api.monitorClear().catch(() => {}); }}>CLEAR</button>
      </div>

      <div className="card monbar">
        <b>Receive OSC</b>
        <label>UDP port <input type="number" min={1} max={65535} value={port} disabled={!!listen} onChange={(e) => setPort(+e.target.value)} style={{ width: 80 }} /></label>
        <button className={listen ? "sel" : ""} onClick={toggleListen}>{listen ? `■ STOP (port ${listen.port})` : "▶ LISTEN"}</button>
        {listen && <span className="hint">{listen.packets} packets{listen.error ? ` · ${listen.error}` : ""}</span>}
        {msg && <span className="hint warn">{msg}</span>}
        <p className="hint" style={{ flexBasis: "100%", margin: 0 }}>
          Shows OSC sent <i>to this computer on this port</i>, e.g. Resolume's OSC output (Resolume: Preferences → OSC, set the output port to this one).
          Traffic between two other programs, such as SYNC CORE → Resolume's input port, cannot be seen here: that needs a packet capture tool.
        </p>
      </div>

      <div className="card montable">
        <table className="tbl small">
          <thead><tr><th>time</th><th></th><th>output / from</th><th>origin</th><th>address</th><th>args</th></tr></thead>
          <tbody>
            {shown.map((r) => (
              <tr key={r.seq} className={r.ok ? "" : "dropped"}>
                <td className="num">{(r.t_ms / 1000).toFixed(3)}</td>
                <td title={r.dir === "out" ? "sent" : "received"}>{r.dir === "out" ? "→" : "←"}</td>
                <td>{r.peer}</td>
                <td>{origins.get(r.origin) ?? r.origin}</td>
                <td><code>{r.address}</code></td>
                <td><code>{r.args}</code>{!r.ok && r.dir === "out" && <span className="hint warn"> dropped (not armed)</span>}</td>
              </tr>
            ))}
          </tbody>
        </table>
        {!shown.length && <p className="hint">Nothing yet. Sent messages are recorded while this tab is open; outputs must be armed to send.</p>}
      </div>
    </div>
  );
}
