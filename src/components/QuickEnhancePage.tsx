import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  ChevronDown,
  ChevronUp,
  FolderOpen,
  Power,
  RefreshCw,
  Search,
  Sliders,
  VolumeX,
  Waves,
} from "lucide-react";
import { BOOST_STYLES } from "../presets";
import {
  ApoStatus,
  AudioBoostParams,
  AudioBoostStatus,
  AudioTelemetry,
  EnhanceMode,
  ProcessInfo,
} from "../types";

interface QuickEnhancePageProps {
  mode: EnhanceMode;
  onModeChange: (mode: EnhanceMode) => void;
  activePresetName: string;
  apoStatus: ApoStatus;
  onApoStatusChange: (next: ApoStatus) => void;
  onManualTune: () => void;
  boostRunning: boolean;
  boostProcess: string;
  onBoostProcessChange: (proc: string) => void;
  onBoostStatusChange: (st: AudioBoostStatus) => void;
  boostParams: AudioBoostParams;
  onBoostParamsChange: (next: AudioBoostParams) => void;
  telemetry: AudioTelemetry;
}

const APO_QUICK_TIERS = [
  { label: "推荐", db: 6.0 },
  { label: "强劲", db: 9.0 },
  { label: "满血", db: 12.0 },
];

function paramsMatch(a: AudioBoostParams, b: AudioBoostParams): boolean {
  return (
    Math.abs(a.gain - b.gain) < 0.02 &&
    Math.abs(a.lpf - b.lpf) < 2 &&
    Math.abs(a.compress - b.compress) < 0.02 &&
    Math.abs(a.sustain - b.sustain) < 0.01
  );
}

export const QuickEnhancePage: React.FC<QuickEnhancePageProps> = ({
  mode,
  onModeChange,
  activePresetName,
  apoStatus,
  onApoStatusChange,
  onManualTune,
  boostRunning,
  boostProcess,
  onBoostProcessChange,
  onBoostStatusChange,
  boostParams,
  onBoostParamsChange,
  telemetry,
}) => {
  const [tuningOpen, setTuningOpen] = useState<boolean>(false);
  const [sliderGain, setSliderGain] = useState<number>(apoStatus.gain_db);
  const [muteHolding, setMuteHolding] = useState<boolean>(false);
  const [busy, setBusy] = useState<boolean>(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const [processes, setProcesses] = useState<ProcessInfo[]>([]);
  const [searchQuery, setSearchQuery] = useState<string>("");
  const [dropdownOpen, setDropdownOpen] = useState<boolean>(false);
  const [refreshing, setRefreshing] = useState<boolean>(false);
  const dropdownRef = useRef<HTMLDivElement | null>(null);
  const debounceRef = useRef<number | null>(null);

  useEffect(() => {
    setSliderGain(apoStatus.gain_db);
  }, [apoStatus.gain_db]);

  const loadProcesses = useCallback(async () => {
    setRefreshing(true);
    try {
      const list = await invoke<ProcessInfo[]>("list_running_processes");
      setProcesses(list);
    } catch {
      // Outside Tauri preview
    } finally {
      setRefreshing(false);
    }
  }, []);

  useEffect(() => {
    if (mode === "boost" && processes.length === 0) {
      void loadProcesses();
    }
  }, [mode, processes.length, loadProcesses]);

  useEffect(() => {
    const handleOutside = (e: MouseEvent) => {
      if (dropdownRef.current && !dropdownRef.current.contains(e.target as Node)) {
        setDropdownOpen(false);
      }
    };
    document.addEventListener("mousedown", handleOutside);
    return () => document.removeEventListener("mousedown", handleOutside);
  }, []);

  useEffect(() => {
    return () => {
      if (debounceRef.current) window.clearTimeout(debounceRef.current);
    };
  }, []);

  const commitApo = useCallback(
    async (enabled: boolean, gainDb: number, muteTest: boolean) => {
      try {
        const res = await invoke<ApoStatus>("apply_apo_gain", {
          enabled,
          gainDb,
          muteTest,
        });
        onApoStatusChange(res);
        setErrorMsg(null);
      } catch (err) {
        setErrorMsg(String(err));
      }
    },
    [onApoStatusChange]
  );

  // Global pointerup / blur safety net so hold-to-mute NEVER gets stuck at -60 dB
  const releaseMute = useCallback(() => {
    setMuteHolding(false);
    void commitApo(apoStatus.enabled, sliderGain, false);
  }, [apoStatus.enabled, sliderGain, commitApo]);

  useEffect(() => {
    if (!muteHolding) return;
    const onGlobalRelease = () => releaseMute();
    window.addEventListener("pointerup", onGlobalRelease);
    window.addEventListener("pointercancel", onGlobalRelease);
    window.addEventListener("blur", onGlobalRelease);
    return () => {
      window.removeEventListener("pointerup", onGlobalRelease);
      window.removeEventListener("pointercancel", onGlobalRelease);
      window.removeEventListener("blur", onGlobalRelease);
    };
  }, [muteHolding, releaseMute]);

  const handleApoMasterToggle = async () => {
    setErrorMsg(null);
    const nextEnabled = !apoStatus.enabled;
    onApoStatusChange({ ...apoStatus, enabled: nextEnabled });
    await commitApo(nextEnabled, sliderGain, false);
  };

  const handleApoTier = (db: number) => {
    if (debounceRef.current) window.clearTimeout(debounceRef.current);
    setSliderGain(db);
    onManualTune();
    onApoStatusChange({ ...apoStatus, enabled: true, gain_db: db });
    void commitApo(true, db, false);
  };

  const handleApoSlider = (val: number) => {
    setSliderGain(val);
    onManualTune();
    if (debounceRef.current) window.clearTimeout(debounceRef.current);
    debounceRef.current = window.setTimeout(() => {
      void commitApo(apoStatus.enabled, val, false);
    }, 65);
  };

  const handleMuteDown = (e: React.PointerEvent<HTMLButtonElement>) => {
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // Fallback handled by global window listeners
    }
    setMuteHolding(true);
    void commitApo(apoStatus.enabled, sliderGain, true);
  };

  const handleMuteUp = (e: React.PointerEvent<HTMLButtonElement>) => {
    if (!muteHolding) return;
    try {
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
    } catch {
      // Ignore
    }
    releaseMute();
  };

  const handleBrowsePath = async () => {
    try {
      const selected = await open({
        title: "选择 Equalizer APO config.txt",
        multiple: false,
        filters: [{ name: "Equalizer APO Config", extensions: ["txt"] }],
      });
      if (typeof selected === "string" && selected.trim().length > 0) {
        const res = await invoke<ApoStatus>("set_apo_config_path", {
          path: selected,
        });
        onApoStatusChange(res);
        setErrorMsg(null);
      }
    } catch (err) {
      setErrorMsg(String(err));
    }
  };

  const handleBoostToggle = async () => {
    setErrorMsg(null);
    setBusy(true);
    try {
      if (boostRunning) {
        const st = await invoke<AudioBoostStatus>("stop_audio_boost");
        onBoostStatusChange(st);
      } else {
        const target = (boostProcess || searchQuery).trim();
        if (!target) {
          setErrorMsg("请先选择要接管的游戏进程。");
          return;
        }
        const st = await invoke<AudioBoostStatus>("start_audio_boost", {
          processName: target,
          params: boostParams,
        });
        onBoostStatusChange(st);
      }
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleBoostStyle = (styleParams: AudioBoostParams) => {
    onBoostParamsChange(styleParams);
    onManualTune();
    invoke<AudioBoostParams>("update_dsp_params", { params: styleParams }).catch(
      () => {}
    );
  };

  const handleBoostParam = (key: keyof AudioBoostParams, val: number) => {
    const next = { ...boostParams, [key]: val };
    onBoostParamsChange(next);
    onManualTune();
    invoke<AudioBoostParams>("update_dsp_params", { params: next }).catch(
      () => {}
    );
  };

  const filteredProcesses = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return processes;
    return processes.filter((p) => p.name.toLowerCase().includes(q));
  }, [processes, searchQuery]);

  const outPct = Math.min(100, Math.round((telemetry.out_peak / 0.95) * 100));

  return (
    <div className="h-full w-full flex flex-col items-center justify-center px-8 py-5 max-w-2xl mx-auto gap-4">
      {/* Large Dual-Track Switch Cards (DSX-style) */}
      <div className="w-full grid grid-cols-2 gap-3">
        <button
          type="button"
          onClick={() => {
            setErrorMsg(null);
            onModeChange("apo");
          }}
          className={`rounded-2xl border px-5 py-3.5 flex items-center justify-between text-left transition-all ${
            mode === "apo"
              ? "border-[#ff5500]/60 bg-[#171312] text-white shadow-[0_0_24px_rgba(255,85,0,0.08)]"
              : "border-white/[0.08] bg-[#101217] text-white/55 hover:border-white/15 hover:text-white/85"
          }`}
        >
          <div className="flex items-center gap-3">
            <Sliders
              className={`h-4 w-4 ${
                mode === "apo" ? "text-[#ff5500]" : "text-white/35"
              }`}
            />
            <span className="text-sm font-semibold">原生大作增强 (APO)</span>
          </div>
          {apoStatus.enabled && (
            <span className="h-2 w-2 rounded-full bg-[#ff5500]" />
          )}
        </button>

        <button
          type="button"
          onClick={() => {
            setErrorMsg(null);
            onModeChange("boost");
          }}
          className={`rounded-2xl border px-5 py-3.5 flex items-center justify-between text-left transition-all ${
            mode === "boost"
              ? "border-[#ff5500]/60 bg-[#171312] text-white shadow-[0_0_24px_rgba(255,85,0,0.08)]"
              : "border-white/[0.08] bg-[#101217] text-white/55 hover:border-white/15 hover:text-white/85"
          }`}
        >
          <div className="flex items-center gap-3">
            <Waves
              className={`h-4 w-4 ${
                mode === "boost" ? "text-[#ff5500]" : "text-white/35"
              }`}
            />
            <span className="text-sm font-semibold">非原生音频转震动</span>
          </div>
          {boostRunning && (
            <span className="h-2 w-2 rounded-full bg-[#ff5500] animate-pulse" />
          )}
        </button>
      </div>

      {/* TRACK A: Native APO 3/4-Channel Enhancement */}
      {mode === "apo" ? (
        <>
          {/* Master One-Click Takeover Card */}
          <div
            className={`w-full rounded-2xl border p-6 flex items-center justify-between transition-all duration-200 ${
              apoStatus.enabled
                ? "border-[#ff5500]/55 bg-gradient-to-br from-[#1B1412] via-[#13151B] to-[#101217] shadow-[0_0_36px_rgba(255,85,0,0.12)]"
                : "border-white/[0.09] bg-[#111319]"
            }`}
          >
            <div className="flex flex-col gap-1.5">
              <div className="flex items-center gap-2">
                <span
                  className={`h-2.5 w-2.5 rounded-full ${
                    apoStatus.enabled
                      ? "bg-[#ff5500] shadow-[0_0_10px_#ff5500]"
                      : "bg-white/25"
                  }`}
                />
                <span className="text-sm font-medium text-white/65">
                  {activePresetName}
                </span>
              </div>
              <div className="flex items-baseline gap-3">
                <span
                  className={`font-mono text-4xl font-semibold tracking-tight tabular-nums ${
                    muteHolding
                      ? "text-amber-400"
                      : apoStatus.enabled
                      ? "text-white"
                      : "text-white/45"
                  }`}
                >
                  {muteHolding ? "-60.0 dB" : `+${sliderGain.toFixed(1)} dB`}
                </span>
                <span className="text-sm text-white/40">
                  {muteHolding
                    ? "静音验货中"
                    : apoStatus.enabled
                    ? "已接管"
                    : "未开启"}
                </span>
              </div>
            </div>

            <button
              type="button"
              onClick={() => void handleApoMasterToggle()}
              className={`h-14 px-7 rounded-2xl flex items-center gap-2.5 text-base font-semibold transition-all active:scale-[0.97] ${
                apoStatus.enabled
                  ? "bg-[#ff5500] text-white shadow-[0_8px_28px_rgba(255,85,0,0.38)] hover:bg-[#ff661a]"
                  : "bg-white text-[#090A0C] hover:bg-white/90"
              }`}
            >
              <Power className="h-5 w-5" />
              <span>{apoStatus.enabled ? "已接管" : "一键开启"}</span>
            </button>
          </div>

          {/* Lower APO controls dimmed when disabled (opacity-40) */}
          <div
            className={`w-full flex flex-col gap-4 transition-opacity duration-200 ${
              apoStatus.enabled ? "opacity-100" : "opacity-40"
            }`}
          >
            {/* 3 Quick Tactile Tier Buttons */}
            <div className="grid grid-cols-3 gap-3">
              {APO_QUICK_TIERS.map((tier) => {
                const active =
                  apoStatus.enabled && Math.abs(sliderGain - tier.db) < 0.05;
                return (
                  <button
                    key={tier.db}
                    type="button"
                    onClick={() => handleApoTier(tier.db)}
                    className={`rounded-xl border py-3 px-4 flex items-center justify-center gap-2 transition-all ${
                      active
                        ? "border-[#ff5500]/70 bg-[#ff5500]/15 text-white"
                        : "border-white/[0.08] bg-[#101217] text-white/75 hover:border-white/20 hover:text-white"
                    }`}
                  >
                    <span className="text-sm font-semibold">{tier.label}</span>
                    <span className="font-mono text-xs text-white/55">
                      (+{tier.db} dB)
                    </span>
                  </button>
                );
              })}
            </div>

            {/* Collapsible Fine-Tuning Panel (Collapsed by default) */}
            <div className="rounded-2xl border border-white/[0.07] bg-[#101217] overflow-hidden">
              <button
                type="button"
                onClick={() => setTuningOpen((o) => !o)}
                className="w-full px-5 py-3 flex items-center justify-between text-xs text-white/60 hover:text-white/90 hover:bg-white/[0.02] transition-colors"
              >
                <span className="font-medium">展开微调</span>
                {tuningOpen ? (
                  <ChevronUp className="h-4 w-4" />
                ) : (
                  <ChevronDown className="h-4 w-4" />
                )}
              </button>

              {tuningOpen && (
                <div className="border-t border-white/[0.06] px-5 py-4 flex flex-col gap-4">
                  <div className="flex flex-col gap-2">
                    <div className="flex items-center justify-between text-xs">
                      <span className="text-white/60">增益滑块</span>
                      <span className="font-mono text-white/90 tabular-nums">
                        +{sliderGain.toFixed(1)} dB
                      </span>
                    </div>
                    <input
                      type="range"
                      min={0}
                      max={12}
                      step={0.5}
                      value={sliderGain}
                      onChange={(e) =>
                        handleApoSlider(parseFloat(e.target.value))
                      }
                      className="hw-slider"
                    />
                  </div>

                  <div className="flex items-center gap-2.5">
                    <button
                      type="button"
                      onPointerDown={handleMuteDown}
                      onPointerUp={handleMuteUp}
                      onPointerCancel={handleMuteUp}
                      className={`shrink-0 px-4 py-2 rounded-lg border flex items-center gap-1.5 text-xs font-medium transition-colors ${
                        muteHolding
                          ? "border-amber-400/70 bg-amber-500/20 text-amber-200"
                          : "border-white/[0.1] bg-[#0B0C0E] text-white/80 hover:text-white"
                      }`}
                    >
                      <VolumeX className="h-3.5 w-3.5" />
                      <span>
                        {muteHolding ? "静音中..." : "按住静音验货 (-60 dB)"}
                      </span>
                    </button>

                    <div
                      title={apoStatus.config_path}
                      className="flex-1 truncate rounded-lg border border-white/[0.06] bg-[#0B0C0E] px-3 py-2 font-mono text-[11px] text-white/55"
                    >
                      {apoStatus.config_path}
                    </div>

                    <button
                      type="button"
                      onClick={() => void handleBrowsePath()}
                      className="shrink-0 inline-flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#181B22] px-3 py-2 text-xs text-white/80 hover:text-white transition-colors"
                    >
                      <FolderOpen className="h-3.5 w-3.5" />
                      <span>路径</span>
                    </button>
                  </div>
                </div>
              )}
            </div>
          </div>
        </>
      ) : (
        /* TRACK B: Non-Native Audio-to-Haptics */
        <>
          {/* Process Selector */}
          <div ref={dropdownRef} className="w-full relative">
            <div className="flex items-center gap-2">
              <div className="flex-1 flex items-center rounded-xl border border-white/10 bg-[#101217] px-3.5 py-2.5 focus-within:border-[#ff5500]/70 transition-colors">
                <Search className="h-4 w-4 text-white/35 mr-2.5 shrink-0" />
                <input
                  type="text"
                  value={dropdownOpen ? searchQuery : boostProcess}
                  onFocus={() => {
                    setDropdownOpen(true);
                    setSearchQuery(boostProcess);
                  }}
                  onChange={(e) => {
                    setSearchQuery(e.target.value);
                    onBoostProcessChange(e.target.value);
                    if (!dropdownOpen) setDropdownOpen(true);
                  }}
                  placeholder="选择游戏进程（如 cyberpunk2077.exe）"
                  disabled={boostRunning}
                  className="w-full bg-transparent text-sm text-white/90 placeholder:text-white/30 focus:outline-none disabled:opacity-50 font-mono"
                />
                <button
                  type="button"
                  disabled={boostRunning}
                  onClick={() => setDropdownOpen((o) => !o)}
                  className="ml-1 text-white/40 hover:text-white/80 disabled:opacity-30"
                >
                  <ChevronDown className="h-4 w-4" />
                </button>
              </div>

              <button
                type="button"
                onClick={() => void loadProcesses()}
                disabled={refreshing || boostRunning}
                title="刷新进程列表"
                className="h-[42px] w-[42px] shrink-0 rounded-xl border border-white/10 bg-[#101217] flex items-center justify-center text-white/60 hover:text-white hover:border-white/25 transition-colors disabled:opacity-40"
              >
                <RefreshCw
                  className={`h-4 w-4 ${refreshing ? "animate-spin" : ""}`}
                />
              </button>
            </div>

            {dropdownOpen && !boostRunning && (
              <div className="thin-scroll absolute left-0 right-12 top-[calc(100%+6px)] z-30 max-h-52 overflow-y-auto rounded-xl border border-white/15 bg-[#12141B] py-1 shadow-[0_14px_40px_rgba(0,0,0,0.8)]">
                {filteredProcesses.length === 0 ? (
                  <div className="px-4 py-3 text-xs text-white/40 text-center">
                    未找到匹配进程
                  </div>
                ) : (
                  filteredProcesses.map((proc) => (
                    <button
                      key={`${proc.name}-${proc.pid}`}
                      type="button"
                      onClick={() => {
                        onBoostProcessChange(proc.name);
                        setSearchQuery(proc.name);
                        setDropdownOpen(false);
                      }}
                      className={`w-full px-4 py-2 flex items-center justify-between text-left text-xs hover:bg-white/[0.06] transition-colors ${
                        boostProcess === proc.name
                          ? "bg-[#ff5500]/15 text-white"
                          : "text-white/80"
                      }`}
                    >
                      <span className="font-mono truncate pr-2">
                        {proc.name}
                      </span>
                      <span className="font-mono text-[11px] text-white/35 shrink-0 tabular-nums">
                        {proc.memory_mb} MB
                      </span>
                    </button>
                  ))
                )}
              </div>
            )}
          </div>

          {/* Primary Start / Running Card with Embedded Haptic Pulse Bar */}
          <div
            className={`w-full rounded-2xl border p-6 flex flex-col gap-4 transition-all duration-200 ${
              boostRunning
                ? "border-[#ff5500]/55 bg-gradient-to-br from-[#1B1412] via-[#13151B] to-[#101217] shadow-[0_0_36px_rgba(255,85,0,0.12)]"
                : "border-white/[0.09] bg-[#111319]"
            }`}
          >
            <div className="flex items-center justify-between">
              <div className="flex flex-col gap-1">
                <div className="flex items-center gap-2">
                  <span
                    className={`h-2.5 w-2.5 rounded-full ${
                      boostRunning
                        ? "bg-[#ff5500] shadow-[0_0_10px_#ff5500] animate-pulse"
                        : "bg-white/25"
                    }`}
                  />
                  <span className="text-sm font-medium text-white/65">
                    {activePresetName}
                  </span>
                </div>
                <div className="font-mono text-2xl font-semibold text-white/95 truncate max-w-[320px]">
                  {boostRunning && boostProcess
                    ? boostProcess
                    : "待启动音频转震动"}
                </div>
              </div>

              <button
                type="button"
                disabled={busy}
                onClick={() => void handleBoostToggle()}
                className={`h-14 px-7 rounded-2xl flex items-center gap-2.5 text-base font-semibold transition-all active:scale-[0.97] disabled:opacity-50 ${
                  boostRunning
                    ? "bg-[#ff5500] text-white shadow-[0_8px_28px_rgba(255,85,0,0.38)] hover:bg-[#ff661a]"
                    : "bg-white text-[#090A0C] hover:bg-white/90"
                }`}
              >
                <Power className="h-5 w-5" />
                <span>{boostRunning ? "运行中" : "启动震动增强"}</span>
              </button>
            </div>

            {/* Embedded minimalist real-time haptic pulse bar */}
            <div className="h-1.5 w-full rounded-full bg-white/[0.06] overflow-hidden">
              <div
                className="h-full rounded-full bg-[#ff5500] transition-[width] duration-75"
                style={{ width: `${boostRunning ? outPct : 0}%` }}
              />
            </div>
          </div>

          {/* 3 One-Click Tactile Style Capsules */}
          <div className="w-full grid grid-cols-3 gap-3">
            {BOOST_STYLES.map((style) => {
              const active = paramsMatch(boostParams, style.params);
              return (
                <button
                  key={style.id}
                  type="button"
                  onClick={() => handleBoostStyle(style.params)}
                  className={`rounded-xl border py-3 px-4 flex flex-col items-center gap-0.5 transition-all ${
                    active
                      ? "border-[#ff5500]/70 bg-[#ff5500]/15 text-white"
                      : "border-white/[0.08] bg-[#101217] text-white/75 hover:border-white/20 hover:text-white"
                  }`}
                >
                  <span className="text-sm font-semibold">{style.label}</span>
                  <span className="text-[11px] text-white/45">
                    {style.subtitle}
                  </span>
                </button>
              );
            })}
          </div>

          {/* Collapsible DSP Fine-Tuning Panel (Collapsed by default) */}
          <div className="w-full rounded-2xl border border-white/[0.07] bg-[#101217] overflow-hidden">
            <button
              type="button"
              onClick={() => setTuningOpen((o) => !o)}
              className="w-full px-5 py-3 flex items-center justify-between text-xs text-white/60 hover:text-white/90 hover:bg-white/[0.02] transition-colors"
            >
              <span className="font-medium">展开微调</span>
              {tuningOpen ? (
                <ChevronUp className="h-4 w-4" />
              ) : (
                <ChevronDown className="h-4 w-4" />
              )}
            </button>

            {tuningOpen && (
              <div className="border-t border-white/[0.06] px-5 py-4 grid grid-cols-2 gap-x-6 gap-y-3.5">
                <div className="flex flex-col gap-1.5">
                  <div className="flex justify-between text-xs">
                    <span className="text-white/60">Gain</span>
                    <span className="font-mono text-white/90 tabular-nums">
                      {boostParams.gain.toFixed(2)}x
                    </span>
                  </div>
                  <input
                    type="range"
                    min={0.1}
                    max={2.0}
                    step={0.05}
                    value={boostParams.gain}
                    onChange={(e) =>
                      handleBoostParam("gain", parseFloat(e.target.value))
                    }
                    className="hw-slider hw-slider-sm"
                  />
                </div>

                <div className="flex flex-col gap-1.5">
                  <div className="flex justify-between text-xs">
                    <span className="text-white/60">LPF</span>
                    <span className="font-mono text-white/90 tabular-nums">
                      {Math.round(boostParams.lpf)} Hz
                    </span>
                  </div>
                  <input
                    type="range"
                    min={80}
                    max={300}
                    step={5}
                    value={boostParams.lpf}
                    onChange={(e) =>
                      handleBoostParam("lpf", parseFloat(e.target.value))
                    }
                    className="hw-slider hw-slider-sm"
                  />
                </div>

                <div className="flex flex-col gap-1.5">
                  <div className="flex justify-between text-xs">
                    <span className="text-white/60">Compress</span>
                    <span className="font-mono text-white/90 tabular-nums">
                      {boostParams.compress.toFixed(2)}
                    </span>
                  </div>
                  <input
                    type="range"
                    min={0}
                    max={1}
                    step={0.05}
                    value={boostParams.compress}
                    onChange={(e) =>
                      handleBoostParam("compress", parseFloat(e.target.value))
                    }
                    className="hw-slider hw-slider-sm"
                  />
                </div>

                <div className="flex flex-col gap-1.5">
                  <div className="flex justify-between text-xs">
                    <span className="text-white/60">Sustain</span>
                    <span className="font-mono text-white/90 tabular-nums">
                      {boostParams.sustain.toFixed(2)}
                    </span>
                  </div>
                  <input
                    type="range"
                    min={0}
                    max={1}
                    step={0.01}
                    value={boostParams.sustain}
                    onChange={(e) =>
                      handleBoostParam("sustain", parseFloat(e.target.value))
                    }
                    className="hw-slider hw-slider-sm"
                  />
                </div>
              </div>
            )}
          </div>
        </>
      )}

      {/* Error Alert */}
      {errorMsg && (
        <div className="w-full rounded-xl border border-red-500/35 bg-red-500/10 px-4 py-2.5 flex items-start gap-2.5 text-xs text-red-200 leading-relaxed">
          <AlertTriangle className="h-4 w-4 shrink-0 text-red-400 mt-0.5" />
          <span>{errorMsg}</span>
        </div>
      )}
    </div>
  );
};
