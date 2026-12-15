import React, { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { AlertTriangle, CheckCircle2, FolderOpen, VolumeX } from "lucide-react";
import { ApoStatus } from "../types";

const PRESETS = [
  { label: "+6 dB", sub: "推荐", value: 6.0 },
  { label: "+9 dB", sub: "强劲", value: 9.0 },
  { label: "+12 dB", sub: "满血", value: 12.0 },
];

export const ApoPanel: React.FC = () => {
  const [status, setStatus] = useState<ApoStatus>({
    config_path: "C:\\Program Files\\EqualizerAPO\\config\\config.txt",
    path_exists: false,
    enabled: false,
    gain_db: 6.0,
    mute_test: false,
  });
  const [sliderValue, setSliderValue] = useState<number>(6.0);
  const [muteHolding, setMuteHolding] = useState<boolean>(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [savedPulse, setSavedPulse] = useState<boolean>(false);

  const debounceRef = useRef<number | null>(null);
  const pulseRef = useRef<number | null>(null);

  const triggerSavedPulse = useCallback(() => {
    setSavedPulse(true);
    if (pulseRef.current) window.clearTimeout(pulseRef.current);
    pulseRef.current = window.setTimeout(() => setSavedPulse(false), 1200);
  }, []);

  useEffect(() => {
    invoke<ApoStatus>("get_apo_config")
      .then((res) => {
        setStatus(res);
        setSliderValue(res.gain_db);
      })
      .catch(() => {
        // Running outside Tauri preview
      });

    return () => {
      if (debounceRef.current) window.clearTimeout(debounceRef.current);
      if (pulseRef.current) window.clearTimeout(pulseRef.current);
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
        setStatus(res);
        setErrorMsg(null);
        triggerSavedPulse();
      } catch (err) {
        setErrorMsg(String(err));
      }
    },
    [triggerSavedPulse]
  );

  const handleToggle = () => {
    const nextEnabled = !status.enabled;
    setStatus((prev) => ({ ...prev, enabled: nextEnabled }));
    void commitApo(nextEnabled, sliderValue, false);
  };

  const handleSliderChange = (val: number) => {
    setSliderValue(val);
    if (debounceRef.current) window.clearTimeout(debounceRef.current);
    debounceRef.current = window.setTimeout(() => {
      void commitApo(status.enabled, val, false);
    }, 70);
  };

  const handlePreset = (val: number) => {
    if (debounceRef.current) window.clearTimeout(debounceRef.current);
    setSliderValue(val);
    const nextEnabled = true;
    setStatus((prev) => ({ ...prev, enabled: nextEnabled, gain_db: val }));
    void commitApo(nextEnabled, val, false);
  };

  const handleMuteDown = (e: React.PointerEvent<HTMLButtonElement>) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    setMuteHolding(true);
    void commitApo(status.enabled, sliderValue, true);
  };

  const handleMuteUp = () => {
    if (!muteHolding) return;
    setMuteHolding(false);
    void commitApo(status.enabled, sliderValue, false);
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
        setStatus(res);
        setErrorMsg(null);
      }
    } catch (err) {
      setErrorMsg(String(err));
    }
  };

  const displayedDb = muteHolding
    ? "-60.0"
    : status.enabled
    ? `+${sliderValue.toFixed(1)}`
    : "0.0";

  return (
    <div className="flex flex-col gap-4 flex-1 min-h-0">
      {/* Master Power Card */}
      <div className="rounded-xl border border-white/[0.08] bg-[#14171D] p-4 flex items-center justify-between">
        <div>
          <div className="flex items-center gap-2">
            <span className="text-sm font-medium text-white/95">
              APO 3/4 声道原生增强
            </span>
            {savedPulse && (
              <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 px-2 py-0.5 font-mono text-[10px] text-emerald-400">
                <CheckCircle2 className="h-3 w-3" />
                已热更新
              </span>
            )}
          </div>
          <p className="mt-0.5 text-xs text-white/45">
            适配《最后生还者 2》等原生触觉大作 · 直写 RL/RR Preamp
          </p>
        </div>

        {/* Industrial rocker toggle */}
        <button
          type="button"
          role="switch"
          aria-checked={status.enabled}
          onClick={handleToggle}
          className={`relative inline-flex h-7 w-13 shrink-0 items-center rounded-full border transition-colors duration-200 focus:outline-none ${
            status.enabled
              ? "border-[#FF5A1F]/60 bg-[#FF5A1F]/25"
              : "border-white/10 bg-[#0B0C0E]"
          }`}
          style={{ width: "52px" }}
        >
          <span
            className={`inline-block h-5 w-5 transform rounded-full transition-all duration-200 ${
              status.enabled
                ? "translate-x-6 bg-[#FF5A1F] shadow-[0_0_12px_rgba(255,90,31,0.7)]"
                : "translate-x-1 bg-white/40"
            }`}
          />
        </button>
      </div>

      {/* Main Gain Control Module */}
      <div className="rounded-xl border border-white/[0.08] bg-[#14171D] p-5 flex flex-col gap-5">
        <div className="flex items-baseline justify-between">
          <div>
            <span className="font-mono text-[10px] tracking-[0.18em] text-white/40 uppercase">
              CH 3/4 PREAMP GAIN
            </span>
            <div className="text-xs text-white/50 mt-0.5">
              {muteHolding
                ? "正在输出 -60.0 dB 静音验证信号"
                : status.enabled
                ? "增益已激活"
                : "已直通（0.0 dB）"}
            </div>
          </div>
          <div className="font-mono text-3xl font-semibold tracking-tight tabular-nums">
            <span
              className={
                muteHolding
                  ? "text-amber-400"
                  : status.enabled
                  ? "text-[#FF5A1F]"
                  : "text-white/40"
              }
            >
              {displayedDb}
            </span>
            <span className="ml-1 text-sm font-normal text-white/40">dB</span>
          </div>
        </div>

        {/* Large tactile slider */}
        <div className="flex flex-col gap-2">
          <input
            type="range"
            min={0}
            max={12}
            step={0.5}
            value={sliderValue}
            onChange={(e) => handleSliderChange(parseFloat(e.target.value))}
            className="hw-slider"
          />
          <div className="flex justify-between font-mono text-[10px] text-white/30">
            <span>0.0 dB</span>
            <span>+3.0</span>
            <span>+6.0</span>
            <span>+9.0</span>
            <span>+12.0 dB</span>
          </div>
        </div>

        {/* Quick Preset Capsules */}
        <div className="grid grid-cols-3 gap-2">
          {PRESETS.map((preset) => {
            const active =
              status.enabled && Math.abs(sliderValue - preset.value) < 0.05;
            return (
              <button
                key={preset.value}
                type="button"
                onClick={() => handlePreset(preset.value)}
                className={`rounded-lg border px-3 py-2 text-center transition-all ${
                  active
                    ? "border-[#FF5A1F]/70 bg-[#FF5A1F]/15 text-white shadow-[inset_0_1px_0_rgba(255,255,255,0.08)]"
                    : "border-white/[0.08] bg-[#0E1014] text-white/70 hover:border-white/20 hover:text-white"
                }`}
              >
                <div className="font-mono text-xs font-semibold">
                  {preset.label}
                </div>
                <div className="text-[10px] text-white/45 mt-0.5">
                  {preset.sub}
                </div>
              </button>
            );
          })}
        </div>
      </div>

      {/* Hold-to-Mute Verification Button */}
      <button
        type="button"
        onPointerDown={handleMuteDown}
        onPointerUp={handleMuteUp}
        onPointerLeave={handleMuteUp}
        onPointerCancel={handleMuteUp}
        className={`w-full rounded-xl border px-4 py-3.5 flex items-center justify-center gap-2.5 text-sm font-medium transition-all active:scale-[0.99] ${
          muteHolding
            ? "border-amber-400/70 bg-amber-500/20 text-amber-200 shadow-[0_0_20px_rgba(245,158,11,0.2)]"
            : "border-white/[0.1] bg-[#14171D] text-white/85 hover:border-white/20 hover:bg-[#191D25]"
        }`}
      >
        <VolumeX className="h-4 w-4" />
        <span>
          {muteHolding
            ? "静音验货中（-60.0 dB）· 松开恢复"
            : "按住一键静音验货（-60 dB）"}
        </span>
      </button>

      {/* Equalizer APO config.txt path selector */}
      <div className="rounded-xl border border-white/[0.08] bg-[#14171D] p-3.5 flex flex-col gap-2 mt-auto">
        <div className="flex items-center justify-between">
          <span className="font-mono text-[10px] tracking-[0.16em] text-white/40 uppercase">
            EQUALIZER APO CONFIG.TXT
          </span>
          <span
            className={`font-mono text-[10px] ${
              status.path_exists ? "text-emerald-400/80" : "text-amber-400/80"
            }`}
          >
            {status.path_exists ? "● 文件就绪" : "○ 未检测到文件"}
          </span>
        </div>
        <div className="flex items-center gap-2">
          <div
            title={status.config_path}
            className="flex-1 truncate rounded-lg border border-white/[0.06] bg-[#0B0C0E] px-3 py-1.5 font-mono text-[11px] text-white/65"
          >
            {status.config_path}
          </div>
          <button
            type="button"
            onClick={handleBrowsePath}
            className="shrink-0 inline-flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1A1E26] px-3 py-1.5 text-xs text-white/85 hover:border-white/25 hover:text-white transition-colors"
          >
            <FolderOpen className="h-3.5 w-3.5" />
            <span>选择</span>
          </button>
        </div>
      </div>

      {/* Permission / Error Alert Banner */}
      {errorMsg && (
        <div className="rounded-xl border border-red-500/35 bg-red-500/10 px-3.5 py-2.5 flex items-start gap-2.5 text-xs text-red-200 leading-relaxed">
          <AlertTriangle className="h-4 w-4 shrink-0 text-red-400 mt-0.5" />
          <span>{errorMsg}</span>
        </div>
      )}
    </div>
  );
};
