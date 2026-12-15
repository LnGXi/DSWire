import { AudioBoostParams, HapticPreset, SWEET_SPOT_PARAMS } from "./types";

export const BUILTIN_PRESETS: HapticPreset[] = [
  {
    id: "tlou2-native",
    name: "最后生还者 2 · 沉浸原生",
    gameTag: "原生增强",
    description: "保留细腻原生波形，让拉弓、枪械后坐与雨滴反馈更饱满清晰。",
    mode: "apo",
    apoGainDb: 6.0,
  },
  {
    id: "gow-heavy",
    name: "战神 · 重击强化",
    gameTag: "原生增强",
    description: "放大斧头挥砍、格挡弹反与处决的厚重冲击感，拳拳到肉。",
    mode: "apo",
    apoGainDb: 9.0,
  },
  {
    id: "cp2077-vehicle",
    name: "赛博朋克 2077 · 载具低频",
    gameTag: "通用低频",
    description: "强化引擎轰鸣、爆炸冲击与夜之城低音节拍的握把共鸣。",
    mode: "boost",
    boostParams: {
      gain: 1.15,
      lpf: 175.0,
      compress: 0.6,
      sustain: 0.08,
      texture: 0.0,
    },
  },
  {
    id: "fps-crisp",
    name: "FPS 通用 · 清脆枪感",
    gameTag: "通用低频",
    description: "压制背景持续底噪，只保留利落的开火与爆炸瞬态震感。",
    mode: "boost",
    boostParams: {
      gain: 1.0,
      lpf: 155.0,
      compress: 0.55,
      sustain: 0.03,
      texture: 0.0,
    },
  },
  {
    id: "gentle-comfort",
    name: "柔和护手 · 轻度增强",
    gameTag: "原生增强",
    description: "温和提升握持质感而不震手，适合长时间连续剧情游玩。",
    mode: "apo",
    apoGainDb: 3.5,
  },
  {
    id: "max-impact",
    name: "全开满血 · 极致冲击",
    gameTag: "原生增强",
    description: "释放 3/4 声道满血推力，专为动作大作与竞速撞击打造。",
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
          gain: clampNumber(Number(rawBoost.gain ?? SWEET_SPOT_PARAMS.gain), 0.1, 2.0, SWEET_SPOT_PARAMS.gain),
          lpf: clampNumber(Number(rawBoost.lpf ?? SWEET_SPOT_PARAMS.lpf), 80, 300, SWEET_SPOT_PARAMS.lpf),
          compress: clampNumber(Number(rawBoost.compress ?? SWEET_SPOT_PARAMS.compress), 0, 1, SWEET_SPOT_PARAMS.compress),
          sustain: clampNumber(Number(rawBoost.sustain ?? SWEET_SPOT_PARAMS.sustain), 0, 1, SWEET_SPOT_PARAMS.sustain),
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
        ? "导入 · 原生增强"
        : "导入 · 通用低频",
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

function clampNumber(val: number, min: number, max: number, fallback: number): number {
  if (!Number.isFinite(val)) return fallback;
  return Math.max(min, Math.min(max, val));
}
