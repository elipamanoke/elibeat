// Themes (Fusion design 6c): five presets plus an own colour set. The choice
// is a per-computer UI preference (localStorage), not part of the show file.
import { useEffect, useState } from "react";

export interface Theme {
  bg: string; panel: string; line: string; text: string; dim: string;
  /** Accent 1: bars, waveform, selection. */
  a1: string;
  /** Accent 2: beat, armed/primary actions. */
  a2: string;
  ok: string; warn: string; bad: string;
}

export type ThemeId = "neon" | "graphite" | "nacht" | "orbit" | "custom";

const status = { ok: "#2ecc71", warn: "#f5b041", bad: "#ff4d4d" };

export const PRESETS: Record<Exclude<ThemeId, "custom">, { name: string; t: Theme }> = {
  neon: { name: "Neon", t: { bg: "#0b0b0f", panel: "#15151c", line: "#272733", text: "#f1f1f6", dim: "#a3a3b8", a1: "#3fe0ff", a2: "#ff5ad9", ...status } },
  graphite: { name: "Graphite", t: { bg: "#1c1d1f", panel: "#25272a", line: "#35383d", text: "#e8e8ea", dim: "#9a9ca3", a1: "#ffad42", a2: "#62adff", ...status } },
  nacht: { name: "Nacht", t: { bg: "#0a0807", panel: "#1a120e", line: "#2e211a", text: "#f3e6da", dim: "#a8927f", a1: "#f2b07a", a2: "#ff6a4d", ...status } },
  orbit: { name: "Orbit", t: { bg: "#16171b", panel: "#1f2128", line: "#30333c", text: "#eceef3", dim: "#9aa0ad", a1: "#9b8cff", a2: "#4fd1c5", ...status } },
};

export const COLOR_LABELS: [keyof Theme, string][] = [
  ["bg", "Hintergrund"], ["panel", "Flächen"], ["line", "Linien"], ["text", "Text"], ["dim", "Text gedämpft"],
  ["a1", "Akzent 1 · Takt, Wellenform"], ["a2", "Akzent 2 · Beat, Scharf"],
  ["ok", "Status OK"], ["warn", "Status Warnung"], ["bad", "Status Fehler / Armed"],
];

interface Stored { id: ThemeId; custom: Theme }
const KEY = "synccore.theme";

export function loadTheme(): Stored {
  try {
    const s = JSON.parse(localStorage.getItem(KEY) ?? "") as Stored;
    if (s && s.id && s.custom) return { id: s.id, custom: { ...PRESETS.neon.t, ...s.custom } };
  } catch { /* first start */ }
  return { id: "neon", custom: { ...PRESETS.neon.t, a1: "#7cff6b" } };
}

export const themeOf = (s: Stored): Theme => (s.id === "custom" ? s.custom : PRESETS[s.id].t);

const HEX = /^#[0-9a-fA-F]{6}$/;
export const isHex = (c: string) => HEX.test(c);

function rgb(h: string): [number, number, number] {
  const n = parseInt(h.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}
/** a·(1−t) + b·t as #rrggbb. */
export function mix(a: string, b: string, t: number): string {
  const x = rgb(a), y = rgb(b);
  return `#${x.map((v, i) => Math.round(v * (1 - t) + y[i] * t).toString(16).padStart(2, "0")).join("")}`;
}
/** Black or white text for a filled background. */
export function onColor(bg: string): string {
  const [r, g, b] = rgb(bg);
  return 0.299 * r + 0.587 * g + 0.114 * b > 150 ? "#000000" : "#ffffff";
}

/** All CSS variables the stylesheet uses, derived from the ten theme colours. */
export function cssVars(t: Theme): Record<string, string> {
  return {
    "--bg": t.bg, "--panel": t.panel, "--line": t.line, "--text": t.text, "--dim": t.dim,
    "--panel2": mix(t.panel, t.line, 0.45),
    "--hover": mix(t.panel, t.text, 0.08),
    "--line2": mix(t.line, t.text, 0.18),
    "--sunk": mix(t.bg, "#000000", 0.25),
    "--input": mix(t.bg, t.panel, 0.4),
    "--active": mix(t.panel, t.a1, 0.16),
    "--dim2": mix(t.dim, t.bg, 0.35),
    "--a1": t.a1, "--a2": t.a2, "--on-a1": onColor(t.a1), "--on-a2": onColor(t.a2),
    // Legacy names used across the stylesheet.
    "--blue": t.a1, "--accent": t.a2,
    "--ok": t.ok, "--warn": t.warn, "--bad": t.bad, "--on-bad": onColor(t.bad),
  };
}

export function applyTheme(t: Theme) {
  const root = document.documentElement;
  for (const [k, v] of Object.entries(cssVars(t))) root.style.setProperty(k, v);
}

/** Current theme + setters; every change is applied and stored at once. */
export function useTheme() {
  const [s, setS] = useState<Stored>(loadTheme);
  useEffect(() => {
    applyTheme(themeOf(s));
    localStorage.setItem(KEY, JSON.stringify(s));
    window.dispatchEvent(new Event("synccore-theme"));
  }, [s]);
  return {
    id: s.id,
    theme: themeOf(s),
    custom: s.custom,
    select: (id: ThemeId) => setS((x) => ({ ...x, id })),
    setColor: (k: keyof Theme, v: string) => setS((x) => ({ id: "custom", custom: { ...(x.id === "custom" ? x.custom : themeOf(x)), [k]: v } })),
    copyToCustom: () => setS((x) => ({ id: "custom", custom: { ...themeOf(x) } })),
  };
}

/** Theme colours for canvas drawing; re-renders when the theme changes. */
export function useThemeColors(): Theme {
  const [t, setT] = useState<Theme>(() => themeOf(loadTheme()));
  useEffect(() => {
    const h = () => setT(themeOf(loadTheme()));
    window.addEventListener("synccore-theme", h);
    return () => window.removeEventListener("synccore-theme", h);
  }, []);
  return t;
}
