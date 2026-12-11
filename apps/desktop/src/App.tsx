import { useCallback, useEffect, useState } from "react";
import { IN_TAURI, api } from "./api";
import { LivePanel, TopBar } from "./components/Live";
import { LogPanel, OutputsPanel, SourcesPanel, TriggersPanel } from "./components/Panels";
import { AppearanceSettings } from "./components/Appearance";
import { SettingsPanel } from "./components/Settings";
import { SequencerPanel } from "./components/Sequencer";
import { ControllersPanel } from "./components/Controllers";
import { PlayersPanel, ShowPanel } from "./components/Show";
import { StagePanel } from "./components/Stage";
import { MonitorPanel } from "./components/Monitor";
import { useLog, useStatus } from "./hooks";
import type { EngineConfig } from "./types";

const TABS = ["Live", "Players", "Show", "Stage", "Sequencer", "Controllers", "Sources", "Outputs", "Triggers", "Monitor", "Settings", "Log & Metrics"] as const;
type Tab = (typeof TABS)[number];

export default function App() {
  const { status, error } = useStatus();
  const log = useLog();
  const [tab, setTab] = useState<Tab>("Live");
  const [config, setConfig] = useState<EngineConfig | null>(null);
  const reload = useCallback(() => api.getConfig().then(setConfig).catch(() => {}), []);
  useEffect(() => {
    reload();
  }, [reload]);
  const apply = async (c: EngineConfig) => {
    await api.applyConfig(c);
    await reload();
  };
  // Keyboard: space = tap, D = downbeat, B = beat now (not while typing).
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      if (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT") return;
      if (e.code === "Space") { e.preventDefault(); api.command({ cmd: "tap" }); }
      if (e.key === "d") api.command({ cmd: "downbeat_now" });
      if (e.key === "b") api.command({ cmd: "beat_now" });
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, []);
  const lastErr = log.filter((e) => e.level === "error").slice(-1)[0];
  return (
    <div className="app">
      <TopBar status={status} sim={!IN_TAURI} />
      <nav className="tabs">
        {TABS.map((t) => (
          <button key={t} className={tab === t ? "sel" : ""} onClick={() => setTab(t)}>{t}</button>
        ))}
        <span className="spacer" />
        {lastErr && <span className="err" title={lastErr.message}>⚠ {lastErr.module}: {lastErr.message.slice(0, 60)}</span>}
        <span className="hint">Space = tap · B = beat · D = downbeat</span>
      </nav>
      <main>
        {error && <p className="err">Engine unavailable: {error}</p>}
        {!status && !error && <p className="hint">Waiting for engine…</p>}
        {status && tab === "Live" && <LivePanel status={status} />}
        {status && tab === "Players" && <PlayersPanel status={status} config={config} />}
        {status && tab === "Show" && <ShowPanel status={status} config={config} onReload={reload} />}
        {status && tab === "Sequencer" && <SequencerPanel status={status} config={config} onReload={reload} />}
        {status && tab === "Controllers" && <ControllersPanel status={status} config={config} onReload={reload} />}
        {tab === "Stage" && <StagePanel beats={status?.clock.beat_position ?? null} />}
        {status && tab === "Sources" && <SourcesPanel status={status} config={config} />}
        {status && tab === "Outputs" && <OutputsPanel status={status} />}
        {status && tab === "Triggers" && <TriggersPanel status={status} config={config} onApply={apply} />}
        {tab === "Monitor" && <MonitorPanel config={config} />}
        {tab === "Settings" && <div className="settingswrap"><AppearanceSettings /><SettingsPanel config={config} onApply={apply} /></div>}
        {status && tab === "Log & Metrics" && <LogPanel entries={log} status={status} />}
      </main>
    </div>
  );
}
