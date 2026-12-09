// Mirrors the JSON produced by sc-engine (serde). Keep in sync with
// crates/sc-types, crates/sc-engine/src/status.rs and docs/INTERFACES.md.

export type SourceKind = "audio" | "dj_link" | "show_kontrol" | "midi_clock" | "mtc" | "manual";
export type SyncStatus = "idle" | "acquiring" | "locked" | "freewheel" | "stopped";

export const SOURCE_LABEL: Record<SourceKind, string> = {
  audio: "Audio Analysis",
  dj_link: "Pro DJ Link",
  show_kontrol: "ShowKontrol (TCNet)",
  midi_clock: "MIDI Clock",
  mtc: "MIDI Timecode",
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
  | { cmd: "clock_resume" };
