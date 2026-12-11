// Mirrors the JSON produced by sc-engine (serde). Keep in sync with
// crates/sc-types, crates/sc-engine/src/status.rs and docs/INTERFACES.md.

export type SourceKind = "audio" | "dj_link" | "show_kontrol" | "midi_clock" | "mtc" | "ableton_link" | "manual";
export type SyncStatus = "idle" | "acquiring" | "locked" | "freewheel" | "stopped";

export const SOURCE_LABEL: Record<SourceKind, string> = {
  audio: "Audio Analysis",
  dj_link: "Pro DJ Link",
  show_kontrol: "ShowKontrol (TCNet)",
  midi_clock: "MIDI Clock",
  mtc: "MIDI Timecode",
  ableton_link: "Ableton Link",
  manual: "Manual / Tap",
};

export interface ClockSnapshot {
  schema: number;
  at_ns: number;
  bpm: number;
  beat_position: number;
  beat_number: number;
  bar_number: number;
  beat_in_bar: number;
  beats_per_bar: number;
  beat_phase: number;
  bar_phase: number;
  is_downbeat: boolean;
  quarter_position: number;
  eighth_position: number;
  sixteenth_position: number;
  next_beat_ns: number;
  next_bar_ns: number;
  confidence: number;
  active_source: SourceKind | null;
  status: SyncStatus;
  phase_error_beats: number;
}

export interface ClockReply {
  snapshot: ClockSnapshot;
  now_ns: number;
}

export interface SourceHealth {
  source: SourceKind;
  enabled: boolean;
  healthy: boolean;
  age_ms: number | null;
  bpm: number | null;
  confidence: number;
  active: boolean;
}

export interface OnsetMark {
  at_ns: number;
  kind: "kick" | "snare" | "hi_hat" | "other";
  strength: number;
}

export interface AudioView {
  running: boolean;
  source: string;
  sample_rate: number;
  error: string | null;
  bpm: number | null;
  tempo_confidence: number;
  locked: boolean;
  manual_tempo: boolean;
  section: "silence" | "groove" | "break" | null;
  rms_db: number;
  downbeat_confidence: number;
  grid_confidence: number;
  spectrum_db: number[];
  band_odf: number[];
  waveform: [number, number][];
  onsets: OnsetMark[];
  last_beat_ns: number | null;
  last_beat_in_bar: number | null;
  load_pct: number;
  backlog_ms: number;
  dropped_samples: number;
  driver_errors: number;
  clock_drift_ppm: number;
  detection_delay_ms: number;
  reconnects: number;
}

export interface PlayerState {
  device: number;
  name: string;
  ip: string | null;
  effective_bpm: number;
  track_bpm: number;
  pitch: number;
  beat_in_bar: number;
  playing: boolean;
  beats_received: number;
  is_master: boolean | null;
  on_air: boolean | null;
  track_id: number | null;
}

export interface LatencyStats {
  count: number;
  sum_us: number;
  max_us: number;
  min_us: number;
  hist: number[];
}

export interface OutputStatus {
  id: string;
  name: string;
  kind: string;
  enabled: boolean;
  armed: boolean;
  connected: boolean;
  error: string | null;
  sent: number;
  dropped_disarmed: number;
  dropped_late: number;
  errors: number;
  timing: LatencyStats;
}

export interface Fired {
  rule_id: string;
  rule_name: string;
  due_ns: number;
  scheduled_at_ns: number;
  key: number;
  cause: string;
  actions: number;
}

export interface CoreMetrics {
  ticks: number;
  wake_late_mean_us: number;
  wake_late_max_us: number;
  work_mean_us: number;
  work_max_us: number;
  overruns: number;
  source_latency_ms: number | null;
  uptime_s: number;
}

export interface EngineStatus {
  schema: number;
  clock: ClockSnapshot;
  active_source: SourceKind | null;
  sources: SourceHealth[];
  audio: AudioView;
  djlink: { enabled: boolean; bound_ports: number[]; errors: string[]; packets: number; rejected: number; players: PlayerState[]; master: number | null };
  showkontrol: { enabled: boolean; available: boolean; nodes: number; attached: boolean; master_layer: string | null };
  midi_in: { enabled: boolean; port: string; connected: boolean; error: string | null; bpm: number | null; jitter_us: number; timecode: { hours: number; minutes: number; seconds: number; frames: number; fps: number } | null };
  outputs: OutputStatus[];
  recent_triggers: Fired[];
  triggers_fired: number;
  metrics: CoreMetrics;
  log_seq: number;
  players: PlayerTrackView[];
  show: ShowStatus;
  sequencers?: SeqStatus[];
  controllers?: ControllersStatus;
  link?: LinkView;
  /** Last message per rule id or sequencer lane (`seq:<sequencer>:<lane>`), DMX left out. */
  last_sent?: Record<string, SentView>;
}

// ---- message monitor ----
export interface SentView {
  output: string;
  kind: "osc" | "midi" | "dmx";
  address: string;
  args: string;
  /** False when the output did not take it (not armed, unknown output). */
  ok: boolean;
  /** Milliseconds since it was due; negative while still scheduled. */
  age_ms: number;
}
export interface MonitorEntry {
  seq: number;
  t_ms: number;
  dir: "out" | "in";
  /** Output id (sent) or sender ip:port (received). */
  peer: string;
  kind: "osc" | "midi" | "dmx";
  address: string;
  args: string;
  /** Rule id or seq:<sequencer>:<lane> (sent). */
  origin: string;
  ok: boolean;
}
export interface ListenInfo { port: number; packets: number; error: string | null }
export interface MonitorPage { next: number; entries: MonitorEntry[]; listen: ListenInfo | null }

// ---- Ableton Link ----
export interface LinkSettings { enabled: boolean; quantum: number; lead: boolean; start_stop_sync: boolean; lead_offset_ms: number }
export interface LinkView { available: boolean; enabled: boolean; peers: number; tempo: number; phase: number; playing: boolean; leading: boolean; corrections: number }

// ---- hardware controllers (sc-control) ----
export type MidiIn = { type: "note"; channel: number | null; note: number } | { type: "cc"; channel: number | null; cc: number };
export type ControlKind = "pad" | "button" | "knob" | "encoder" | "fader";
export interface ProfileControl { id: string; label: string; kind: ControlKind; x: number; y: number; w: number; h: number; input: MidiIn | null; led: { type: string } }
export interface ControllerProfile { id: string; name: string; port_hints: string[]; source: string; notes: string[]; width: number; height: number; controls: ProfileControl[] }
export type ControlCommand =
  | { cmd: "tap" } | { cmd: "beat_now" } | { cmd: "downbeat_now" } | { cmd: "halve_tempo" } | { cmd: "double_tempo" }
  | { cmd: "nudge_ms"; ms: number } | { cmd: "arm_all" } | { cmd: "disarm_all" } | { cmd: "toggle_arm_all" }
  | { cmd: "clock_stop" } | { cmd: "clock_resume" } | { cmd: "test_rule"; id: string }
  | { cmd: "seq_start"; id: string } | { cmd: "seq_stop"; id: string } | { cmd: "seq_toggle"; id: string }
  | { cmd: "seq_jump"; id: string; pattern: number } | { cmd: "seq_stop_all" };
export type Feedback = { type: "press" } | { type: "beat" } | { type: "downbeat" } | { type: "armed" } | { type: "seq_running"; id: string } | { type: "seq_pattern"; id: string; pattern: number };
export type ValueKind = { type: "osc"; address: string } | { type: "midi_cc"; channel: number; cc: number } | { type: "dmx"; channel: number };
export interface ValueTarget { output: string; target: ValueKind; min: number; max: number }
export interface Binding { control: string; label: string; color: string; feedback: Feedback; commands: ControlCommand[]; press: Action[]; release: Action[]; values: ValueTarget[] }
export interface ControllerSetup { id: string; name: string; enabled: boolean; profile: string; in_port: string; out_port: string; lcxl_template: number; flip_grid: boolean; learned: Record<string, MidiIn>; bindings: Binding[] }
export interface ControlEvent { controller: string; control: string | null; input: MidiIn; value: number }
export interface ControllersStatus {
  controllers: { id: string; input_connected: boolean; output_connected: boolean; error: string | null; learning: string | null | undefined }[];
  recent: ControlEvent[];
  learned: { controller: string; control: string | null; input: MidiIn } | null;
}

// ---- step sequencer (sc-seq) ----
export type ChainMode = "loop" | "hold_last" | "stop";
export type Launch = "bar" | "pattern_end" | "step";
export type EnvTarget = { type: "osc"; address: string } | { type: "midi_cc"; channel: number; cc: number } | { type: "dmx"; channel: number };
export interface Envelope {
  output: string; target: EnvTarget; min: number; max: number;
  attack: number; hold: number; release: number; unit: "beats" | "ms";
  curve: "linear" | "exponential" | "smooth"; rate_hz: number; velocity: boolean;
}
export interface SeqLane { id: string; name: string; mute: boolean; actions: Action[]; envelope: Envelope | null }
export interface SeqPattern { id: string; name: string; length: number; repeats: number; steps: Record<string, number[]> }
export interface Sequencer {
  id: string; name: string; enabled: boolean; steps_per_beat: number; chain: ChainMode; auto_start: boolean;
  lanes: SeqLane[]; patterns: SeqPattern[];
}
export interface SeqPosition { pattern: number; pass: number; step: number }
export interface SeqStatus { id: string; running: boolean; position: SeqPosition | null; queued: number | null }
export type SeqCommand =
  | { cmd: "start"; id: string; launch?: Launch }
  | { cmd: "stop"; id: string }
  | { cmd: "jump"; id: string; pattern: number; launch?: Launch }
  | { cmd: "stop_all" };

// ---- tracks, library and show (sc-track / sc-show / sc-engine) ----

export interface GridBeat { beat_in_bar: number; tempo_x100: number; time_ms: number }
export interface Cue { kind: "memory" | "hot" | "loop"; hot_cue: number; time_ms: number; loop_end_ms: number | null; comment: string; color: [number, number, number] | null }
export interface Phrase { start_beat: number; end_beat: number; kind: string; fill_start_beat: number | null }
export interface TrackMeta { rekordbox_id: number; title: string; artist: string; album: string; genre: string; label: string; comment: string; key: string; duration_s: number; tempo: number; path: string }
export interface TrackData {
  meta: TrackMeta;
  grid: { beats: GridBeat[] } | null;
  cues: Cue[];
  phrases: Phrase[];
  mood: "high" | "mid" | "low" | null;
  waveform: { heights: number[]; whiteness: number[] } | null;
  source: string;
}

export interface PlayerTrackView {
  player: number;
  name: string;
  playing: boolean;
  master: boolean;
  on_air: boolean | null;
  bpm: number;
  pitch: number;
  source_player: number;
  slot: number;
  track_id: number | null;
  metadata: "none" | "loading" | "ok" | "error" | "no_status";
  error: string | null;
  title: string;
  artist: string;
  key: string;
  duration_s: number;
  tempo: number;
  signature: string | null;
  data_source: string;
  track_beat: number | null;
  bar: number | null;
  position_ms: number | null;
  phrase: string | null;
  active_cues: string[];
  cues: number;
  phrases: number;
  has_grid: boolean;
  has_waveform: boolean;
}

export interface ShowFired { at_ns: number; player: number; id: string; name: string; event: string; beat: number }
export interface ShowStatus { cues: number; phrase_triggers: number; track_triggers: number; fired_total: number; recent: ShowFired[]; library_tracks: number; library_path: string | null }

export type Action = TriggerRule["actions"][number];
export type PlayerFilter = { type: "any" } | { type: "master" } | { type: "on_air" } | { type: "player"; player: number };
export type TrackMatch =
  | { type: "any" }
  | { type: "signature"; value: string }
  | { type: "title_contains"; value: string }
  | { type: "artist_contains"; value: string }
  | { type: "genre_contains"; value: string };

export interface ShowCue {
  id: string; name: string; enabled: boolean; track: string; start_beat: number; end_beat: number; filter: PlayerFilter;
  entered: Action[]; started: Action[]; beat: Action[]; ended: Action[]; exited: Action[];
}
export interface PhraseTrigger {
  id: string; name: string; enabled: boolean; kinds: string[]; filter: PlayerFilter; track: TrackMatch;
  started: Action[]; beat: Action[]; fill: Action[]; ended: Action[];
}
export interface TrackTrigger {
  id: string; name: string; enabled: boolean; filter: PlayerFilter; track: TrackMatch;
  loaded: Action[]; started: Action[]; stopped: Action[]; unloaded: Action[];
}
export interface Show { cues: ShowCue[]; phrase_triggers: PhraseTrigger[]; track_triggers: TrackTrigger[] }

export interface ImportReport { export: string; tracks: number; with_grid: number; with_cues: number; with_phrases: number; missing_analysis: number; warnings: string[] }

/** Track signature exactly as sc-track computes it. */
export function signatureOf(m: { title: string; artist: string; duration_s: number }): string {
  const norm = (s: string) => s.split(/\s+/).filter(Boolean).join(" ").toLowerCase();
  return `${norm(m.artist)}|${norm(m.title)}|${m.duration_s}`;
}

export interface LogEntry {
  seq: number;
  t_ms: number;
  level: "info" | "warn" | "error";
  module: string;
  message: string;
}

// ---- configuration (subset used by the UI; unknown fields are preserved) ----

export type AudioSource =
  | { mode: "off" }
  | { mode: "device"; host: string | null; device: string | null; sample_rate: number | null; buffer_frames: number | null; channels: number[] }
  | { mode: "file"; path: string; looped: boolean }
  | { mode: "test_signal"; style: string; bpm: number };

export type ArbitrationMode = { mode: "priority" } | { mode: "auto" } | { mode: "fixed"; source: SourceKind };

export interface TriggerRule {
  id: string;
  name: string;
  enabled: boolean;
  condition: { type: string; [k: string]: unknown };
  actions: { type: string; output: string; [k: string]: unknown }[];
  priority: number;
  exclusive_group: string | null;
  quantize: { type: string; [k: string]: unknown };
  grace_ms: number;
  offset_ms: number;
  cooldown_ms: number;
}

export interface OutputConfig {
  id: string;
  name: string;
  enabled: boolean;
  latency_ms: number;
  zero_on_disarm: boolean;
  kind: { type: "osc"; host: string; port: number } | { type: "midi"; port: string; virtual_port: boolean } | { type: "art_net"; host: string; universe: number } | { type: "sacn"; universe: number; unicast: string | null; priority: number };
}

export interface EngineConfig {
  schema: number;
  audio: AudioSource;
  audio_latency_ms: number;
  sync: { mode: ArbitrationMode; priority: SourceKind[]; sources: Record<string, { enabled: boolean; timeout_ms: number; min_confidence: number; offset_ms: number; require_playing: boolean }>; switch_dwell_ms: number; [k: string]: unknown };
  djlink: { enabled: boolean; latency_ms: number; accept_subnet: string | null; announce: boolean; [k: string]: unknown };
  showkontrol: { enabled: boolean; latency_ms: number; prefer_master_layer: boolean; fixed_layer: number | null };
  midi_in: { enabled: boolean; port: string; latency_ms: number; beats_per_bar: number };
  outputs: OutputConfig[];
  rules: TriggerRule[];
  generators: Record<string, unknown>;
  trigger_lookahead_ms: number;
  show?: Show;
  sequencers?: Sequencer[];
  controllers?: ControllerSetup[];
  link?: LinkSettings;
  library_path?: string | null;
  metadata?: { enabled: boolean; query_port: number };
  [k: string]: unknown;
}

export interface Preset {
  id: string;
  name: string;
  target: string;
  outputs: OutputConfig[];
  rules: TriggerRule[];
  addresses: { address: string; meaning: string; verification: "documented" | "documented_verify_range" | "user_mapped"; source: string }[];
  setup_notes: string[];
}

export interface Devices {
  audio: { host: string; name: string; is_default: boolean; channels: number; default_sample_rate: number; loopback: boolean }[];
  midi_in: string[];
  midi_out: string[];
  interfaces: string[];
}

export type Command =
  | { cmd: "tap" }
  | { cmd: "set_manual_bpm"; arg: number | null }
  | { cmd: "beat_now" }
  | { cmd: "downbeat_now" }
  | { cmd: "release_downbeat" }
  | { cmd: "nudge_ms"; arg: number }
  | { cmd: "halve_tempo" }
  | { cmd: "double_tempo" }
  | { cmd: "reset_analysis" }
  | { cmd: "set_arbitration"; arg: ArbitrationMode }
  | { cmd: "set_source_enabled"; arg: { source: SourceKind; enabled: boolean } }
  | { cmd: "arm"; arg: { output: string; armed: boolean } }
  | { cmd: "arm_all"; arg: boolean }
  | { cmd: "set_rules"; arg: TriggerRule[] }
  | { cmd: "test_rule"; arg: string }
  | { cmd: "clock_stop" }
  | { cmd: "clock_resume" }
  | { cmd: "seq"; arg: SeqCommand }
  | { cmd: "controller_learn"; arg: { controller: string; control: string | null } }
  | { cmd: "controller_cancel_learn" }
  | { cmd: "controller_identify"; arg: { controller: string; control: string } };

// ----------------------------------------------------------------- stage ----
// Mirrors `sc-stage`: the rig standing tonight. Slices come from Resolume's
// Advanced Output file, lamps are placed by hand, groups name parts of the
// stage, patterns are chases in musical time.

export interface Vec3 { x: number; y: number; z: number }
export interface Point2 { x: number; y: number }
export interface StageRect { x: number; y: number; w: number; h: number }

export type Placement =
  | { placement: "unplaced" }
  | { placement: "point"; at: Vec3 }
  | { placement: "surface"; from: Point2; to: Point2; z_bottom: number; z_top: number };

export type ElementKind =
  | { kind: "video_slice"; screen_name: string; physical: boolean; warped: boolean }
  | { kind: "fixture"; universe: number; address: number; channels: number };

export interface StageElement {
  id: string;
  label: string;
  kind: ElementKind;
  /** Region of the composition canvas, in pixels. Empty for a lamp. */
  bounds: StageRect;
  placement: Placement;
  latency_ms: number;
  enabled: boolean;
}

export type Selector =
  | { by: "screen_name"; name: string }
  | { by: "label_contains"; text: string }
  | { by: "region"; rect: StageRect }
  | { by: "region_overlap"; rect: StageRect }
  | { by: "ids"; ids: string[] }
  | { by: "physical" }
  | { by: "any" };

export const GROUP_ORDERS = [
  "left_to_right", "right_to_left", "top_to_bottom", "bottom_to_top",
  "front_to_back", "back_to_front", "around", "file_order",
] as const;
export type GroupOrder = (typeof GROUP_ORDERS)[number];

export interface StageGroup { name: string; selector: Selector; order: GroupOrder; cyclic: boolean }

/** Room box in metres: x across, y into the depth, z up from the floor. */
export interface Room { width: number; depth: number; height: number }

export type StepUnit =
  | { unit: "bar"; count: number }
  | { unit: "beat"; count: number }
  | { unit: "subdivision"; per_beat: number };

export type StageTarget = { target: "element"; id: string } | { target: "group"; name: string };
export interface Step { targets: StageTarget[]; level: number }
export type PatternDirection = "forward" | "backward" | "ping_pong";
export interface Pattern {
  id: string;
  name: string;
  step_unit: StepUnit;
  steps: Step[];
  direction: PatternDirection;
  speed: number;
  delay_ms: number;
}

export interface StageMap {
  canvas: [number, number] | null;
  room: Room | null;
  elements: StageElement[];
  groups: StageGroup[];
  patterns: Pattern[];
  source: string | null;
}

export interface StageFile { name: string; path: string; live: boolean }

export interface ApplyReport {
  placed: string[];
  unmatched: { match: string; name?: string; label?: string; id?: string }[];
  left_unplaced: string[];
  fixtures_added: number;
  groups_added: number;
  patterns_added: number;
}

export const EMPTY_STAGE: StageMap = { canvas: null, room: null, elements: [], groups: [], patterns: [], source: null };

export const screenOf = (e: StageElement) => (e.kind.kind === "video_slice" ? e.kind.screen_name : null);
export const isPhysical = (e: StageElement) => (e.kind.kind === "video_slice" ? e.kind.physical : true);
export const isPlaced = (e: StageElement) => e.placement.placement !== "unplaced";

/** Mid-point in the room, if the element has been placed. */
export function roomCenter(e: StageElement): Vec3 | null {
  const p = e.placement;
  if (p.placement === "point") return p.at;
  if (p.placement === "surface")
    return { x: (p.from.x + p.to.x) / 2, y: (p.from.y + p.to.y) / 2, z: (p.z_bottom + p.z_top) / 2 };
  return null;
}

/** Members of a group, in its own order. Mirrors `StageMap::members`. */
export function groupMembers(map: StageMap, g: StageGroup): StageElement[] {
  const matches = (e: StageElement): boolean => {
    switch (g.selector.by) {
      case "screen_name": return screenOf(e) === g.selector.name;
      case "label_contains": return e.label.toLowerCase().includes(g.selector.text.toLowerCase());
      case "region": {
        const c = { x: e.bounds.x + e.bounds.w / 2, y: e.bounds.y + e.bounds.h / 2 };
        const r = g.selector.rect;
        const rc = roomCenter(e);
        const p = rc ? { x: rc.x, y: rc.y } : c;
        return p.x >= r.x && p.x < r.x + r.w && p.y >= r.y && p.y < r.y + r.h;
      }
      case "region_overlap": {
        const r = g.selector.rect;
        return e.bounds.x < r.x + r.w && r.x < e.bounds.x + e.bounds.w && e.bounds.y < r.y + r.h && r.y < e.bounds.y + e.bounds.h;
      }
      case "ids": return g.selector.ids.includes(e.id);
      case "physical": return isPhysical(e);
      case "any": return true;
    }
  };
  const key = (e: StageElement) => {
    const rc = roomCenter(e);
    const cx = rc ? rc.x : e.bounds.x + e.bounds.w / 2;
    const cy = rc ? rc.y : e.bounds.y + e.bounds.h / 2;
    const cz = rc ? rc.z : 0;
    return { cx, cy, cz, placed: rc !== null };
  };
  const m = map.elements.filter((e) => e.enabled && matches(e));
  const by = (f: (e: StageElement) => number) => [...m].sort((a, b) => f(a) - f(b));
  switch (g.order) {
    case "file_order": return m;
    case "left_to_right": return by((e) => key(e).cx);
    case "right_to_left": return by((e) => -key(e).cx);
    case "top_to_bottom": return by((e) => (key(e).placed ? -key(e).cz : key(e).cy));
    case "bottom_to_top": return by((e) => (key(e).placed ? key(e).cz : -key(e).cy));
    case "front_to_back": return by((e) => (key(e).placed ? key(e).cy : -Infinity));
    case "back_to_front": return by((e) => (key(e).placed ? -key(e).cy : Infinity));
    case "around": {
      const placed = m.map(key).filter((k) => k.placed);
      const cx = placed.length ? placed.reduce((s, k) => s + k.cx, 0) / placed.length : 0;
      const cy = placed.length ? placed.reduce((s, k) => s + k.cy, 0) / placed.length : 0;
      return by((e) => {
        const k = key(e);
        const a = Math.atan2(k.cx - cx, -(k.cy - cy));
        return a < 0 ? a + Math.PI * 2 : a;
      });
    }
  }
}

/** Which step of a pattern is due at `beats`. Mirrors `Pattern::step_at`. */
export function stepAt(p: Pattern, beats: number, beatsPerBar = 4): number | null {
  if (!p.steps.length) return null;
  const unit = p.step_unit;
  const stepBeats = unit.unit === "bar" ? unit.count * beatsPerBar : unit.unit === "beat" ? unit.count : 1 / (unit.per_beat || 1);
  const per = stepBeats / Math.max(p.speed, 1e-9);
  if (per <= 0) return null;
  const raw = Math.floor(beats / per);
  const n = p.steps.length;
  const mod = ((raw % n) + n) % n;
  if (p.direction === "forward") return mod;
  if (p.direction === "backward") return n - 1 - mod;
  const span = Math.max(2 * n - 2, 1);
  const q = ((raw % span) + span) % span;
  return q < n ? q : span - q;
}
