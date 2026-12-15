export interface ControllerState {
  connected: boolean;
  device_name: string | null;
  product_id: number | null;
  lx: number;
  ly: number;
  rx: number;
  ry: number;
  l2: number;
  r2: number;
  /** 0..=7 = 8 directions (N, NE, E, SE, S, SW, W, NW), 8 = centered */
  dpad: number;
  square: boolean;
  cross: boolean;
  circle: boolean;
  triangle: boolean;
  l1: boolean;
  r1: boolean;
  create: boolean;
  options: boolean;
  l3: boolean;
  r3: boolean;
  ps: boolean;
  touchpad: boolean;
  mute: boolean;
}

export const INITIAL_CONTROLLER_STATE: ControllerState = {
  connected: false,
  device_name: null,
  product_id: null,
  lx: 128,
  ly: 128,
  rx: 128,
  ry: 128,
  l2: 0,
  r2: 0,
  dpad: 8,
  square: false,
  cross: false,
  circle: false,
  triangle: false,
  l1: false,
  r1: false,
  create: false,
  options: false,
  l3: false,
  r3: false,
  ps: false,
  touchpad: false,
  mute: false,
};

export interface ApoStatus {
  config_path: string;
  path_exists: boolean;
  enabled: boolean;
  gain_db: number;
  mute_test: boolean;
}

export interface AudioBoostParams {
  gain: number;
  lpf: number;
  compress: number;
  sustain: number;
  texture: number;
}

export const SWEET_SPOT_PARAMS: AudioBoostParams = {
  gain: 1.0,
  lpf: 175.0,
  compress: 0.55,
  sustain: 0.05,
  texture: 0.0,
};

export interface AudioBoostStatus {
  running: boolean;
  process_name: string | null;
  pid: number | null;
  device_name: string | null;
  params: AudioBoostParams;
}

export interface ProcessInfo {
  name: string;
  pid: number;
  memory_mb: number;
}

export interface AudioTelemetry {
  low_peak: number;
  out_peak: number;
}

export type NavTab = "detect" | "enhance" | "presets";
export type EnhanceMode = "apo" | "boost";

export interface HapticPreset {
  id: string;
  name: string;
  gameTag: string;
  description: string;
  mode: EnhanceMode;
  apoGainDb?: number;
  boostParams?: AudioBoostParams;
  custom?: boolean;
}

/** Converts a 0..255 DualSense stick axis to a signed percentage (-100..+100). */
export function stickToPercent(raw: number): number {
  const norm = (raw - 128) / 127.5;
  const pct = Math.round(norm * 100);
  return Math.max(-100, Math.min(100, pct));
}

/** Converts a 0..255 trigger value to 0..100%. */
export function triggerToPercent(raw: number): number {
  return Math.round((raw / 255) * 100);
}

/** Formats signed percentage with fixed sign for jitter-free monospace readouts. */
export function formatSignedPct(pct: number): string {
  if (pct > 0) return `+${pct}%`;
  if (pct < 0) return `${pct}%`;
  return "0%";
}
