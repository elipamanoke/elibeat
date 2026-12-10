// Engine access. Inside Tauri this calls the Rust commands; in a plain
// browser (`npm run dev` without Tauri) a local simulation stands in so the
// UI can be developed and reviewed without the engine. The UI shows a
// "SIMULATION" badge in that case.
import type { ApplyReport, ClockReply, Command, Devices, EngineConfig, EngineStatus, ImportReport, LogEntry, PlayerTrackView, Preset, Show, SourceKind, StageFile, StageMap, TrackData, TrackMeta } from "./types";
import { signatureOf } from "./types";

export const IN_TAURI = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (IN_TAURI) {
    const core = await import("@tauri-apps/api/core");
    return core.invoke<T>(cmd, args);
  }
  return mock(cmd, args) as Promise<T>;
}

export const api = {
  clock: () => invoke<ClockReply>("clock"),
  status: () => invoke<EngineStatus | null>("status"),
  command: (cmd: Command) => invoke<void>("command", { cmd }),
  logSince: (after: number) => invoke<LogEntry[]>("log_since", { after }),
  getConfig: () => invoke<EngineConfig>("get_config"),
  applyConfig: (config: EngineConfig) => invoke<void>("apply_config", { config }),
  devices: () => invoke<Devices>("devices"),
  presets: () => invoke<Preset[]>("presets"),
  track: (player: number) => invoke<TrackData | null>("track", { player }),
  importLibrary: (path: string) => invoke<ImportReport>("import_library", { path }),
  librarySearch: (query: string) => invoke<TrackMeta[]>("library_search", { query }),
  libraryTrack: (signature: string) => invoke<TrackData | null>("library_track", { signature }),
  saveShow: (show: Show) => invoke<void>("save_show", { show }),
  // Stage: slices, room, groups, patterns, profiles. Geometry and naming only;
  // nothing here reaches an output.
  stageGet: () => invoke<StageMap>("stage_get"),
  stageSet: (map: StageMap) => invoke<void>("stage_set", { map }),
  stageLoadFile: (path: string) => invoke<StageMap>("stage_load_file", { path }),
  stageFiles: () => invoke<StageFile[]>("stage_files"),
  stageProfiles: () => invoke<string[]>("stage_profiles"),
  stageSaveProfile: (name: string, series: string | null) => invoke<string>("stage_save_profile", { name, series }),
  stageLoadProfile: (name: string) => invoke<ApplyReport>("stage_load_profile", { name }),
};

// ------------------------------------------------------------------ mock ----

// A real club rig for the browser simulation: the Advanced Output of a
// three-wall room (left, centre, right) plus a virtual and an NDI screen,
// parsed from an Arena 7.21 preset by `cargo run -p sc-stage --example dump_stage`.
const MOCK_STAGE_JSON = String.raw`{"canvas":[4080.0,1080.0],"room":null,"elements":[{"id":"1763833319833","label":"links / Slice 1","kind":{"kind":"video_slice","screen_name":"links","physical":true,"warped":true},"bounds":{"x":0.0,"y":0.0,"w":1080.0,"h":1080.0},"placement":{"placement":"unplaced"},"latency_ms":0.0,"enabled":true},{"id":"1763833320030","label":"mitte / Slice 1","kind":{"kind":"video_slice","screen_name":"mitte","physical":true,"warped":false},"bounds":{"x":1080.0,"y":0.0,"w":1920.0,"h":1080.0},"placement":{"placement":"unplaced"},"latency_ms":0.0,"enabled":true},{"id":"1763849695515","label":"Screen 4 / Slice 1","kind":{"kind":"video_slice","screen_name":"Screen 4","physical":false,"warped":false},"bounds":{"x":1080.0,"y":0.0,"w":1920.0,"h":1080.0},"placement":{"placement":"unplaced"},"latency_ms":0.0,"enabled":true},{"id":"1774113762588","label":"rechts / Slice 1","kind":{"kind":"video_slice","screen_name":"rechts","physical":true,"warped":true},"bounds":{"x":3000.0,"y":0.0,"w":1080.0,"h":1080.0},"placement":{"placement":"unplaced"},"latency_ms":0.0,"enabled":true},{"id":"1774132866314","label":"Screen 5 / Slice 1","kind":{"kind":"video_slice","screen_name":"Screen 5","physical":false,"warped":false},"bounds":{"x":0.0,"y":0.0,"w":4080.0,"h":1080.0},"placement":{"placement":"unplaced"},"latency_ms":0.0,"enabled":true}],"groups":[{"name":"Bühne","selector":{"by":"physical"},"order":"left_to_right","cyclic":false},{"name":"links","selector":{"by":"screen_name","name":"links"},"order":"left_to_right","cyclic":false},{"name":"mitte","selector":{"by":"screen_name","name":"mitte"},"order":"left_to_right","cyclic":false},{"name":"rechts","selector":{"by":"screen_name","name":"rechts"},"order":"left_to_right","cyclic":false}],"patterns":[],"source":"kosmos310126"}`;
let mockStage: StageMap = JSON.parse(MOCK_STAGE_JSON);
const mockProfiles = new Map<string, string>();


const t0 = performance.now();
const nowNs = () => Math.round((performance.now() - t0) * 1e6) + 1e9;
const sim = { bpm: 128, armed: new Set<string>(), log: [] as LogEntry[], seq: 0, taps: [] as number[], fired: 0, offsetBeats: 0 };
function mlog(level: LogEntry["level"], module: string, message: string) {
  sim.seq += 1;
  sim.log.push({ seq: sim.seq, t_ms: performance.now() - t0, level, module, message });
}
mlog("warn", "ui", "Running without the SYNC CORE engine: simulated data (open the desktop app for live data)");

let mockConfig: EngineConfig = {
  schema: 1,
  audio: { mode: "test_signal", style: "techno", bpm: 128 },
  audio_latency_ms: 0,
  sync: {
    mode: { mode: "priority" },
    priority: ["dj_link", "show_kontrol", "audio", "midi_clock", "mtc", "manual"],
    sources: Object.fromEntries((["audio", "dj_link", "show_kontrol", "midi_clock", "mtc", "manual"] as SourceKind[]).map((k) => [k, { enabled: true, timeout_ms: 1500, min_confidence: 0.3, offset_ms: 0, require_playing: true }])),
    switch_dwell_ms: 1000,
  },
  djlink: { enabled: true, latency_ms: 1, accept_subnet: null, announce: false },
  showkontrol: { enabled: false, latency_ms: 2, prefer_master_layer: false, fixed_layer: null },
  midi_in: { enabled: false, port: "", latency_ms: 0, beats_per_bar: 4 },
  outputs: [
    { id: "resolume", name: "Resolume Arena", enabled: true, latency_ms: 0, zero_on_disarm: true, kind: { type: "osc", host: "127.0.0.1", port: 7000 } },
    { id: "dmx", name: "Art-Net U0", enabled: true, latency_ms: 0, zero_on_disarm: true, kind: { type: "art_net", host: "2.255.255.255", universe: 0 } },
  ],
  rules: [
    { id: "res_tempo", name: "Tempo → Resolume BPM", enabled: true, condition: { type: "every_n_beats", n: 1, offset: 0 }, actions: [{ type: "osc", output: "resolume", address: "/composition/tempocontroller/tempo", args: [{ type: "bpm_normalized", value: { min: 20, max: 500 } }] }], priority: 0, exclusive_group: null, quantize: { type: "off" }, grace_ms: 0, offset_ms: 0, cooldown_ms: 0 },
    { id: "drop", name: "Drop → column 1", enabled: false, condition: { type: "drop" }, actions: [{ type: "osc", output: "resolume", address: "/composition/columns/1/connect", args: [{ type: "int", value: 1 }] }], priority: 0, exclusive_group: null, quantize: { type: "bar" }, grace_ms: 100, offset_ms: 0, cooldown_ms: 0 },
  ],
  generators: {},
  trigger_lookahead_ms: 60,
  show: { cues: [], phrase_triggers: [], track_triggers: [] },
  library_path: "library.json",
};

function snapshot() {
  const now = nowNs();
  const pos = ((now - 1e9) / 1e9) * (sim.bpm / 60) + sim.offsetBeats;
  const bn = Math.floor(pos);
  return {
    schema: 1, at_ns: now, bpm: sim.bpm, beat_position: pos, beat_number: bn, bar_number: Math.floor(bn / 4), beat_in_bar: ((bn % 4) + 4) % 4, beats_per_bar: 4,
    beat_phase: pos - bn, bar_phase: (((pos / 4) % 1) + 1) % 1, is_downbeat: bn % 4 === 0 && pos - bn < 0.1, quarter_position: pos, eighth_position: pos * 2, sixteenth_position: pos * 4,
    next_beat_ns: now + (bn + 1 - pos) * 6e10 / sim.bpm, next_bar_ns: now, confidence: 0.92, active_source: "audio" as SourceKind, status: "locked" as const, phase_error_beats: 0.002,
  };
}

// Two simulated CDJs with analysed tracks (beat grid, cues, phrases, waveform).
function simTrack(id: number, title: string, bpm: number): TrackData {
  const period = 60000 / bpm;
  const beats = 896;
  const kinds = ["intro", "up", "down", "up", "chorus", "down", "outro"];
  return {
    meta: { rekordbox_id: id, title, artist: "Simulated Artist", album: "", genre: "Techno", label: "", comment: "", key: id % 2 ? "8A" : "9A", duration_s: Math.floor((beats * period) / 1000), tempo: bpm, path: "" },
    grid: { beats: Array.from({ length: beats }, (_, i) => ({ beat_in_bar: (i % 4) + 1, tempo_x100: bpm * 100, time_ms: Math.round(i * period) })) },
    cues: [
      { kind: "memory", hot_cue: 0, time_ms: 0, loop_end_ms: null, comment: "", color: null },
      { kind: "hot", hot_cue: 1, time_ms: Math.round(256 * period), loop_end_ms: null, comment: "Break", color: [40, 226, 20] },
      { kind: "hot", hot_cue: 2, time_ms: Math.round(512 * period), loop_end_ms: null, comment: "Drop", color: [230, 40, 40] },
    ],
    phrases: kinds.map((k, i) => ({ start_beat: 1 + i * 128, end_beat: 1 + (i + 1) * 128, kind: k, fill_start_beat: (i + 1) * 128 - 7 })),
    mood: "high",
    waveform: { heights: Array.from({ length: 400 }, (_, i) => Math.round(8 + 20 * Math.abs(Math.sin(i / 9)) * (i > 140 && i < 180 ? 0.3 : 1))), whiteness: Array.from({ length: 400 }, (_, i) => (i * 3) % 8) },
    source: "simulation",
  };
}
const simTracks: Record<number, TrackData> = { 1: simTrack(101, "Nachtfahrt (Extended Mix)", 128), 2: simTrack(102, "Second Track", 126) };

function mockPlayers(): PlayerTrackView[] {
  const secs = (performance.now() - t0) / 1000;
  return [1, 2].map((p) => {
    const t = simTracks[p];
    const playing = p === 1 || secs % 60 > 30;
    const beat = Math.max(1, Math.floor(((secs + (p === 2 ? 200 : 0)) * t.meta.tempo) / 60) % (t.grid?.beats.length ?? 1) + 1);
    const phrase = t.phrases.find((x) => beat >= x.start_beat && beat < x.end_beat);
    return {
      player: p, name: `CDJ-3000 (sim)`, playing, master: p === 1, on_air: p === 1, bpm: t.meta.tempo, pitch: 1, source_player: p, slot: 3, track_id: t.meta.rekordbox_id,
      metadata: "ok", error: null, title: t.meta.title, artist: t.meta.artist, key: t.meta.key, duration_s: t.meta.duration_s, tempo: t.meta.tempo, signature: signatureOf(t.meta), data_source: "simulation",
      track_beat: beat, bar: Math.floor((beat - 1) / 4) + 1, position_ms: t.grid?.beats[beat - 1]?.time_ms ?? null, phrase: phrase?.kind ?? null,
      active_cues: (mockConfig.show?.cues ?? []).filter((c) => c.track === signatureOf(t.meta) && beat >= c.start_beat && beat < c.end_beat).map((c) => c.id),
      cues: t.cues.length, phrases: t.phrases.length, has_grid: true, has_waveform: true,
    };
  });
}

let wave: [number, number][] = [];
function mockStatus(): EngineStatus {
  const s = snapshot();
  const env = Math.exp(-s.beat_phase * 6);
  wave.push([-(0.15 + 0.7 * env) * (0.8 + Math.random() * 0.2), (0.15 + 0.7 * env) * (0.8 + Math.random() * 0.2)]);
  if (wave.length > 600) wave = wave.slice(-600);
  const spectrum = Array.from({ length: 64 }, (_, i) => -20 - i * 0.7 + (i < 8 ? 18 * env : 0) + Math.random() * 6);
  return {
    schema: 1, clock: s, active_source: "audio",
    sources: (["dj_link", "show_kontrol", "audio", "midi_clock", "mtc", "manual"] as SourceKind[]).map((k) => ({ source: k, enabled: true, healthy: k === "audio" || k === "manual", age_ms: k === "audio" ? 120 : null, bpm: k === "audio" ? sim.bpm : null, confidence: k === "audio" ? 0.92 : 0, active: k === "audio" })),
    audio: {
      running: true, source: "test signal Techno 128 BPM (simulated)", sample_rate: 44100, error: null, bpm: sim.bpm, tempo_confidence: 0.9, locked: true, manual_tempo: false, section: "groove", rms_db: -14, downbeat_confidence: 0.85, grid_confidence: 0.9,
      spectrum_db: spectrum, band_odf: [env, env * 0.5, Math.random() * 0.4, Math.random() * 0.3], waveform: wave, onsets: [], last_beat_ns: null, last_beat_in_bar: null, load_pct: 0.5, backlog_ms: 1.2, dropped_samples: 0, driver_errors: 0, clock_drift_ppm: 3.1, detection_delay_ms: 112, reconnects: 0,
    },
    djlink: { enabled: true, bound_ports: [50000, 50001, 50002], errors: [], packets: 0, rejected: 0, players: [], master: null },
    showkontrol: { enabled: false, available: false, nodes: 0, attached: false, master_layer: null },
    midi_in: { enabled: false, port: "", connected: false, error: null, bpm: null, jitter_us: 0, timecode: null },
    outputs: mockConfig.outputs.map((o) => ({ id: o.id, name: o.name, kind: o.kind.type === "osc" ? `OSC ${o.kind.host}:${o.kind.port}` : `Art-Net U0`, enabled: true, armed: sim.armed.has(o.id), connected: true, error: null, sent: sim.armed.has(o.id) ? Math.floor(s.beat_position) : 0, dropped_disarmed: 0, dropped_late: 0, errors: 0, timing: { count: 10, sum_us: 700, max_us: 210, min_us: 30, hist: [3, 5, 2, 0, 0, 0, 0, 0, 0, 0] } })),
    recent_triggers: [], triggers_fired: sim.fired,
    metrics: { ticks: 0, wake_late_mean_us: 80, wake_late_max_us: 900, work_mean_us: 4, work_max_us: 60, overruns: 0, source_latency_ms: 112, uptime_s: (performance.now() - t0) / 1000 },
    log_seq: sim.seq,
    players: mockPlayers(),
    show: { cues: mockConfig.show?.cues.length ?? 0, phrase_triggers: mockConfig.show?.phrase_triggers.length ?? 0, track_triggers: mockConfig.show?.track_triggers.length ?? 0, fired_total: 0, recent: [], library_tracks: 2, library_path: "library.json (simulation)" },
  };
}

async function mock(cmd: string, args?: Record<string, unknown>): Promise<unknown> {
  switch (cmd) {
    case "clock":
      return { snapshot: snapshot(), now_ns: nowNs() };
    case "status":
      return mockStatus();
    case "log_since":
      return sim.log.filter((e) => e.seq > (args?.after as number));
    case "get_config":
      return structuredClone(mockConfig);
    case "apply_config":
      mockConfig = structuredClone(args?.config as EngineConfig);
      sim.armed.clear();
      mlog("info", "engine", "configuration applied (simulation) – outputs DISARMED");
      return;
    case "devices":
      return { audio: [{ host: "Simulated", name: "Line In 1/2", is_default: true, channels: 2, default_sample_rate: 48000, loopback: false }], midi_in: ["Simulated MIDI In"], midi_out: ["Simulated MIDI Out"], interfaces: ["eth0 169.254.10.2/16"] };
    case "presets":
      return [];
    case "track":
      return simTracks[args?.player as number] ?? null;
    case "import_library":
      mlog("info", "library", `import ${args?.path} (simulation)`);
      return { export: `${args?.path}/PIONEER/rekordbox/export.pdb`, tracks: 2, with_grid: 2, with_cues: 2, with_phrases: 2, missing_analysis: 0, warnings: [] };
    case "library_search":
      return Object.values(simTracks).map((t) => t.meta).filter((m) => `${m.title} ${m.artist}`.toLowerCase().includes(String(args?.query ?? "").toLowerCase()));
    case "library_track":
      return Object.values(simTracks).find((t) => signatureOf(t.meta) === args?.signature) ?? null;
    case "save_show":
      mockConfig = { ...mockConfig, show: structuredClone(args?.show as Show) };
      mlog("info", "show", "show saved (simulation)");
      return;
    case "stage_get":
      return structuredClone(mockStage);
    case "stage_set":
      mockStage = structuredClone(args?.map as StageMap);
      return;
    case "stage_load_file":
      mockStage = { ...JSON.parse(MOCK_STAGE_JSON), room: mockStage.room, elements: [...JSON.parse(MOCK_STAGE_JSON).elements, ...mockStage.elements.filter((e: StageMap["elements"][number]) => e.kind.kind === "fixture")] };
      mlog("info", "stage", `Advanced Output geladen (Simulation): ${args?.path}`);
      return structuredClone(mockStage);
    case "stage_files":
      return [{ name: "kosmos310126", path: "~/Documents/Resolume Arena/Presets/Advanced Output/kosmos310126.xml", live: false },
              { name: "AdvancedOutput (live)", path: "~/Documents/Resolume Arena/Preferences/AdvancedOutput.xml", live: true }] satisfies StageFile[];
    case "stage_profiles":
      return [...mockProfiles.keys()].sort();
    case "stage_save_profile": {
      const name = String(args?.name);
      mockProfiles.set(name, JSON.stringify(mockStage));
      mlog("info", "stage", `Profil "${name}" gespeichert (Simulation)`);
      return `~/stage-profiles/${name}.json`;
    }
    case "stage_load_profile": {
      const saved = mockProfiles.get(String(args?.name));
      if (!saved) throw new Error("profile not found");
      const prev = JSON.parse(saved) as StageMap;
      mockStage = { ...mockStage, room: prev.room, groups: prev.groups, patterns: prev.patterns,
        elements: mockStage.elements.map((e) => {
          const was = prev.elements.find((o) => o.id === e.id || o.label === e.label);
          return was ? { ...e, placement: was.placement, latency_ms: was.latency_ms } : e;
        }) };
      const fixtures = prev.elements.filter((e) => e.kind.kind === "fixture" && !mockStage.elements.some((x) => x.id === e.id));
      mockStage.elements = [...mockStage.elements, ...fixtures];
      return { placed: mockStage.elements.filter((e) => e.placement.placement !== "unplaced").map((e) => e.id),
        unmatched: [], left_unplaced: mockStage.elements.filter((e) => e.placement.placement === "unplaced").map((e) => e.id),
        fixtures_added: fixtures.length, groups_added: 0, patterns_added: prev.patterns.length } satisfies ApplyReport;
    }
    case "command": {
      const c = args?.cmd as Command;
      if (c.cmd === "arm_all") (c.arg ? mockConfig.outputs.forEach((o) => sim.armed.add(o.id)) : sim.armed.clear());
      if (c.cmd === "arm") (c.arg.armed ? sim.armed.add(c.arg.output) : sim.armed.delete(c.arg.output));
      if (c.cmd === "halve_tempo") sim.bpm /= 2;
      if (c.cmd === "double_tempo") sim.bpm *= 2;
      if (c.cmd === "set_manual_bpm" && c.arg) sim.bpm = c.arg;
      if (c.cmd === "nudge_ms") sim.offsetBeats += (c.arg / 1000) * (sim.bpm / 60);
      if (c.cmd === "tap") {
        const t = performance.now();
        sim.taps = [...sim.taps.filter((x) => t - x < 2500), t];
        if (sim.taps.length >= 3) sim.bpm = Math.round((60000 * (sim.taps.length - 1)) / (t - sim.taps[0]) * 100) / 100;
      }
      mlog("info", "command", JSON.stringify(c));
      return;
    }
  }
  throw new Error(`unknown command ${cmd}`);
}
