// Settings → Appearance (Fusion 6c): theme presets and own colours.
import { COLOR_LABELS, PRESETS, isHex, useTheme, type ThemeId } from "../theme";

export function AppearanceSettings() {
  const th = useTheme();
  const cards: [ThemeId, string, typeof th.theme][] = [
    ...(Object.entries(PRESETS) as [Exclude<ThemeId, "custom">, { name: string; t: typeof th.theme }][]).map(([id, p]) => [id, p.name, p.t] as [ThemeId, string, typeof th.theme]),
    ["custom", "Eigenes", th.custom],
  ];
  return (
    <section className="card">
      <h3>Darstellung <small>gilt für diesen Rechner</small></h3>
      <div className="themes">
        {cards.map(([id, name, t]) => (
          <button key={id} className={`themecard ${th.id === id ? "sel" : ""}`} style={{ background: t.bg, color: t.text }} onClick={() => th.select(id)}>
            <div className="swatches">{[t.bg, t.panel, t.a1, t.a2].map((c, i) => <span key={i} style={{ background: c }} />)}</div>
            <b>{name}{th.id === id ? " · aktiv" : ""}</b>
          </button>
        ))}
      </div>
      <div className="colors">
        <span className="hint">
          {th.id === "custom" ? "Eigenes Theme – jede Farbe ist einstellbar." : "Eine Farbe ändern legt eine Kopie als „Eigenes“ an."}
        </span>
        {COLOR_LABELS.map(([k, label]) => (
          <label key={k}>
            <span>{label}</span>
            <input type="color" value={th.theme[k]} onChange={(e) => th.setColor(k, e.target.value)} />
            <input className="hex" defaultValue={th.theme[k]} key={th.theme[k]}
              onBlur={(e) => isHex(e.target.value) && th.setColor(k, e.target.value.toLowerCase())}
              onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()} />
          </label>
        ))}
      </div>
    </section>
  );
}
