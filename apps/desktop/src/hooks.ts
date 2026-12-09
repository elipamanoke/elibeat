import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import type { ClockSnapshot, EngineStatus, LogEntry } from "./types";

/** Engine status, polled at `hz` (the engine publishes at ~30 Hz). */
export function useStatus(hz = 20) {
  const [status, setStatus] = useState<EngineStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    let busy = false;
    const id = setInterval(async () => {
      if (busy) return;
      busy = true;
      try {
        const s = await api.status();
        if (alive) {
          setStatus(s);
          setError(null);
        }
      } catch (e) {
        if (alive) setError(String(e));
      } finally {
        busy = false;
      }
    }, 1000 / hz);
    return () => {
      alive = false;
      clearInterval(id);
    };
  }, [hz]);
  return { status, error };
}

/**
 * Smooth clock for animation: fetches a snapshot ~25×/s and extrapolates the
 * beat position per frame from the snapshot's tempo using the browser clock.
 * The display is a view of the engine clock; it never feeds back into timing.
 */
export function useLiveBeat(): { pos: number; snap: ClockSnapshot | null } {
  const ref = useRef<{ snap: ClockSnapshot; pos: number; at: number } | null>(null);
  const [, force] = useState(0);
  useEffect(() => {
    let alive = true;
    let raf = 0;
    const poll = setInterval(async () => {
      try {
        const r = await api.clock();
        const s = r.snapshot;
        const pos = s.beat_position + ((r.now_ns - s.at_ns) * s.bpm) / 60e9;
        ref.current = { snap: s, pos, at: performance.now() };
      } catch {
        /* engine restarting */
      }
    }, 40);
    const frame = () => {
      if (!alive) return;
      force((x) => (x + 1) % 1_000_000);
      raf = requestAnimationFrame(frame);
    };
    raf = requestAnimationFrame(frame);
    return () => {
      alive = false;
      clearInterval(poll);
      cancelAnimationFrame(raf);
    };
  }, []);
  const c = ref.current;
  if (!c) return { pos: 0, snap: null };
  const running = c.snap.status === "locked" || c.snap.status === "freewheel" || c.snap.status === "acquiring";
  const pos = running && c.snap.bpm > 0 ? c.pos + ((performance.now() - c.at) / 60000) * c.snap.bpm : c.pos;
  return { pos, snap: c.snap };
}

export function useLog() {
  const [entries, setEntries] = useState<LogEntry[]>([]);
  useEffect(() => {
    let after = 0;
    const id = setInterval(async () => {
      try {
        const n = await api.logSince(after);
        if (n.length) {
          after = n[n.length - 1].seq;
          setEntries((e) => [...e, ...n].slice(-500));
        }
      } catch {
        /* ignore */
      }
    }, 300);
    return () => clearInterval(id);
  }, []);
  return entries;
}
