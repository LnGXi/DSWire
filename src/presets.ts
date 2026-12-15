import { AudioBoostParams, HapticPreset, SWEET_SPOT_PARAMS } from "./types";

export interface BoostStylePreset {
  id: string;
  label: string;
  subtitle: string;
  params: AudioBoostParams;
}

export const BOOST_STYLES: BoostStylePreset[] = [
  {
    id: "balanced",
    label: "均衡沉浸",
    subtitle: "默认甜点",
    params: { ...SWEET_SPOT_PARAMS },
  },
  {
    id: "shooter",
    label: "射击冲击",
    subtitle: "清脆瞬态",
    params: {
      gain: 1.05,
      lpf: 155.0,
      compress: 0.6,
      sustain: 0.02,
      texture: 0.0,
    },
  },
  {
    id: "cinema",
    label: "影院低频",
    subtitle: "厚重长震",
    params: {
      gain: 1.25,
      lpf: 195.0,
      compress: 0.5,
      sustain: 0.14,
      texture: 0.0,
    },
  },
];

export const BUILTIN_PRESETS: HapticPreset[] = [
  {
    id: "tlou2-native",
    name: "最后生还者 2",
    gameTag: "原生 APO · +6.0 dB",
    description: "贴合原生细腻波形，拉弓、枪械后坐与环境震动饱满且不震手。",
    mode: "apo",
    apoGainDb: 6.0,
  },
  {
    id: "gow-spidey",
    name: "战神 / 蜘蛛侠",
    gameTag: "原生 APO · +9.0 dB",
    description: "显著强化近战重击、格挡弹反与处决冲击感，拳拳到肉。",
    mode: "apo",
    apoGainDb: 9.0,
  },
  {
    id: "cp2077-vehicle",
    name: "赛博朋克 2077",
    gameTag: "非原生 · 音频转震动",
    description: "强化载具引擎轰鸣、爆炸冲击与夜之城低频共鸣。",
    mode: "boost",
    boostParams: {
      gain: 1.2,
      lpf: 190.0,
      compress: 0.55,
      sustain: 0.12,
      texture: 0.0,
    },
  },
  {
    id: "fps-crisp",
    name: "FPS 射击通用",
    gameTag: "非原生 · 音频转震动",
    description: "抑制持续背景杂音，聚焦枪械后坐力与手雷瞬态冲击。",
    mode: "boost",
    boostParams: {
      gain: 1.05,
      lpf: 155.0,
      compress: 0.6,
      sustain: 0.02,
      texture: 0.0,
    },
  },
  {
    id: "gentle-comfort",
    name: "轻度护手模式",
    gameTag: "原生 APO · +3.0 dB",
    description: "温和放大握持触感，长时间连续游玩依然轻松舒适。",
    mode: "apo",
    apoGainDb: 3.0,
  },
  {
    id: "max-impact",
    name: "满血冲击模式",
    gameTag: "原生 APO · +12.0 dB",
    description: "释放 3/4 声道最大推力，适合竞速撞击与高强度动作大作。",
    mode: "apo",
    apoGainDb: 12.0,
  },
];

const STORAGE_KEY = "dswire.customPresets.v1";

export function loadCustomPresets(): HapticPreset[] {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(isValidPreset);
  } catch {
    return [];
  }
}

export function saveCustomPresets(presets: HapticPreset[]): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(presets));
  } catch {
    // Ignore storage quota errors
  }
}

export function isValidPreset(obj: unknown): obj is HapticPreset {
  if (!obj || typeof obj !== "object") return false;
  const p = obj as Record<string, unknown>;
  if (typeof p.name !== "string" || !p.name.trim()) return false;
  if (p.mode !== "apo" && p.mode !== "boost") return false;
  return true;
}

export function parseImportedPresetJson(rawText: string): HapticPreset {
  const parsed = JSON.parse(rawText) as Record<string, unknown>;
  if (!isValidPreset(parsed)) {
    throw new Error("配置格式无效，需包含 name 与 mode (apo / boost)");
  }

  const mode = parsed.mode;
  const apoGainDb =
    mode === "apo"
      ? clampNumber(Number(parsed.apoGainDb ?? 6.0), 0, 12, 6.0)
      : undefined;

  const rawBoost = (parsed.boostParams ?? {}) as Partial<AudioBoostParams>;
  const boostParams: AudioBoostParams | undefined =
    mode === "boost"
      ? {
          gain: clampNumber(
            Number(rawBoost.gain ?? SWEET_SPOT_PARAMS.gain),
            0.1,
            2.0,
            SWEET_SPOT_PARAMS.gain
          ),
          lpf: clampNumber(
            Number(rawBoost.lpf ?? SWEET_SPOT_PARAMS.lpf),
            80,
            300,
            SWEET_SPOT_PARAMS.lpf
          ),
          compress: clampNumber(
            Number(rawBoost.compress ?? SWEET_SPOT_PARAMS.compress),
            0,
            1,
            SWEET_SPOT_PARAMS.compress
          ),
          sustain: clampNumber(
            Number(rawBoost.sustain ?? SWEET_SPOT_PARAMS.sustain),
            0,
            1,
            SWEET_SPOT_PARAMS.sustain
          ),
          texture: clampNumber(Number(rawBoost.texture ?? 0), 0, 2, 0),
        }
      : undefined;

  return {
    id: `custom-${Date.now()}`,
    name: String(parsed.name).trim(),
    gameTag:
      typeof parsed.gameTag === "string" && parsed.gameTag.trim()
        ? parsed.gameTag.trim()
        : mode === "apo"
        ? `导入 · 原生 APO`
        : `导入 · 音频转震动`,
    description:
      typeof parsed.description === "string" && parsed.description.trim()
        ? parsed.description.trim()
        : "从本地 JSON 导入的自定义手柄配置。",
    mode,
    apoGainDb,
    boostParams,
    custom: true,
  };
}

function clampNumber(
  val: number,
  min: number,
  max: number,
  fallback: number
): number {
  if (!Number.isFinite(val)) return fallback;
  return Math.max(min, Math.min(max, val));
}
