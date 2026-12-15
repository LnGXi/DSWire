import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  AlertTriangle,
  ChevronDown,
  ChevronUp,
  Play,
  RefreshCw,
  RotateCcw,
  Search,
  Square,
} from "lucide-react";
import {
  AudioBoostParams,
  AudioBoostStatus,
  AudioTelemetry,
  ProcessInfo,
  SWEET_SPOT_PARAMS,
} from "../types";

interface AudioBoostPanelProps {
  telemetry: AudioTelemetry;
  onActiveChange: (active: boolean) => void;
}

export const AudioBoostPanel: React.FC<AudioBoostPanelProps> = ({
  telemetry,
  onActiveChange,
}) => {
  const [processes, setProcesses] = useState<ProcessInfo[]>([]);
  const [selectedProcess, setSelectedProcess] = useState<string>("");
  const [searchQuery, setSearchQuery] = useState<string>("");
  const [dropdownOpen, setDropdownOpen] = useState<boolean>(false);
  const [refreshing, setRefreshing] = useState<boolean>(false);

  const [running, setRunning] = useState<boolean>(false);
  const [activeInfo, setActiveInfo] = useState<{
    process: string | null;
    pid: number | null;
  }>({ process: null, pid: null });
  const [busy, setBusy] = useState<boolean>(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const [params, setParams] = useState<AudioBoostParams>(SWEET_SPOT_PARAMS);
  const [tuningOpen, setTuningOpen] = useState<boolean>(false);

  const dropdownRef = useRef<HTMLDivElement | null>(null);

  const loadProcesses = useCallback(async () => {
    setRefreshing(true);
    try {
      const list = await invoke<ProcessInfo[]>("list_running_processes");
      setProcesses(list);
    } catch {
      // Running outside Tauri preview
    } finally {
      setRefreshing(false);
    }
  }, []);

  useEffect(() => {
    void loadProcesses();
    invoke<AudioBoostStatus>("get_audio_status")
      .then((st) => {
        setRunning(st.running);
        onActiveChange(st.running);
        setParams(st.params);
        if (st.process_name) {
          setSelectedProcess(st.process_name);
          setActiveInfo({ process: st.process_name, pid: st.pid });
        }
      })
      .catch(() => {});
  }, [loadProcesses, onActiveChange]);

  useEffect(() => {
    const handleOutside = (e: MouseEvent) => {
      if (
        dropdownRef.current &&
        !dropdownRef.current.contains(e.target as Node)
      ) {
        setDropdownOpen(false);
      }
    };
    document.addEventListener("mousedown", handleOutside);
    return () => document.removeEventListener("mousedown", handleOutside);
  }, []);

  const filteredProcesses = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return processes;
    return processes.filter((p) => p.name.toLowerCase().includes(q));
  }, [processes, searchQuery]);

  const handleParamChange = (key: keyof AudioBoostParams, value: number) => {
    const next = { ...params, [key]: value };
    setParams(next);
    invoke<AudioBoostParams>("update_dsp_params", { params: next }).catch(
      () => {}
    );
  };

  const handleResetSweetSpot = () => {
    setParams(SWEET_SPOT_PARAMS);
    invoke<AudioBoostParams>("update_dsp_params", {
      params: SWEET_SPOT_PARAMS,
    }).catch(() => {});
  };

  const handleToggleBoost = async () => {
    setErrorMsg(null);
    setBusy(true);
    try {
      if (running) {
        const st = await invoke<AudioBoostStatus>("stop_audio_boost");
        setRunning(st.running);
        onActiveChange(st.running);
        setActiveInfo({ process: null, pid: null });
      } else {
        const target = (selectedProcess || searchQuery).trim();
        if (!target) {
          setErrorMsg("请先从列表中选择或输入目标游戏进程名（如 game.exe）。");
          return;
        }
        const st = await invoke<AudioBoostStatus>("start_audio_boost", {
          processName: target,
          params,
        });
        setRunning(st.running);
        onActiveChange(st.running);
        setActiveInfo({ process: st.process_name, pid: st.pid });
      }
    } catch (err) {
      setErrorMsg(String(err));
      setRunning(false);
      onActiveChange(false);
    } finally {
      setBusy(false);
    }
  };

  const lowPct = Math.min(100, Math.round(telemetry.low_peak * 120));
  const outPct = Math.min(100, Math.round((telemetry.out_peak / 0.95) * 100));

  return (
    <div className="flex flex-col gap-3.5 flex-1 min-h-0">
      {/* Process Selector Card */}
      <div className="rounded-xl border border-white/[0.08] bg-[#14171D] p-4 flex flex-col gap-2.5">
        <div className="flex items-center justify-between">
          <span className="font-mono text-[10px] tracking-[0.16em] text-white/45 uppercase">
            TARGET PROCESS (WASAPI LOOPBACK)
          </span>
          <button
            type="button"
            onClick={() => void loadProcesses()}
            disabled={refreshing}
            className="inline-flex items-center gap-1 text-[11px] text-white/55 hover:text-white transition-colors disabled:opacity-40"
          >
            <RefreshCw
              className={`h-3 w-3 ${refreshing ? "animate-spin" : ""}`}
            />
            <span>刷新列表</span>
          </button>
        </div>

        {/* Searchable Dropdown */}
        <div ref={dropdownRef} className="relative">
          <div className="flex items-center rounded-lg border border-white/10 bg-[#0B0C0E] px-3 py-2 focus-within:border-[#FF5A1F]/70 transition-colors">
            <Search className="h-3.5 w-3.5 text-white/35 mr-2 shrink-0" />
            <input
              type="text"
              value={dropdownOpen ? searchQuery : selectedProcess}
              onFocus={() => {
                setDropdownOpen(true);
                setSearchQuery(selectedProcess);
              }}
              onChange={(e) => {
                setSearchQuery(e.target.value);
                setSelectedProcess(e.target.value);
                if (!dropdownOpen) setDropdownOpen(true);
              }}
              placeholder="搜索或选择游戏进程（如 cyberpunk2077.exe）"
              disabled={running}
              className="w-full bg-transparent text-xs text-white/90 placeholder:text-white/30 focus:outline-none disabled:opacity-50 font-mono"
            />
            <button
              type="button"
              disabled={running}
              onClick={() => setDropdownOpen((o) => !o)}
              className="ml-1 text-white/40 hover:text-white/80 disabled:opacity-30"
            >
              <ChevronDown className="h-4 w-4" />
            </button>
          </div>

          {dropdownOpen && !running && (
            <div className="thin-scroll absolute left-0 right-0 top-[calc(100%+6px)] z-30 max-h-48 overflow-y-auto rounded-lg border border-white/15 bg-[#111318] py-1 shadow-[0_12px_36px_rgba(0,0,0,0.75)]">
              {filteredProcesses.length === 0 ? (
                <div className="px-3 py-2.5 text-xs text-white/40 text-center">
                  未找到匹配进程
                </div>
              ) : (
                filteredProcesses.map((proc) => (
                  <button
                    key={`${proc.name}-${proc.pid}`}
                    type="button"
                    onClick={() => {
                      setSelectedProcess(proc.name);
                      setSearchQuery(proc.name);
                      setDropdownOpen(false);
                    }}
                    className={`w-full px-3 py-1.5 flex items-center justify-between text-left text-xs hover:bg-white/[0.06] transition-colors ${
                      selectedProcess === proc.name
                        ? "bg-[#FF5A1F]/15 text-white"
                        : "text-white/80"
                    }`}
                  >
                    <span className="font-mono truncate pr-2">{proc.name}</span>
                    <span className="font-mono text-[10px] text-white/35 shrink-0 tabular-nums">
                      {proc.memory_mb} MB
                    </span>
                  </button>
                ))
              )}
            </div>
          )}
        </div>
      </div>

      {/* Primary Start / Stop Action Button */}
      <button
        type="button"
        disabled={busy}
        onClick={() => void handleToggleBoost()}
        className={`w-full rounded-xl border px-4 py-3.5 flex items-center justify-center gap-2.5 text-sm font-semibold tracking-wide transition-all active:scale-[0.99] disabled:opacity-50 ${
          running
            ? "border-red-500/60 bg-red-500/15 text-red-200 hover:bg-red-500/25 shadow-[0_0_24px_rgba(239,68,68,0.18)]"
            : "border-[#FF5A1F]/70 bg-[#FF5A1F] text-white hover:bg-[#ff6a33] shadow-[0_6px_22px_rgba(255,90,31,0.28)]"
        }`}
      >
        {running ? (
          <>
            <Square className="h-4 w-4 fill-current" />
            <span>
              停止低频助推
              {activeInfo.process ? ` · ${activeInfo.process}` : ""}
            </span>
          </>
        ) : (
          <>
            <Play className="h-4 w-4 fill-current" />
            <span>启动低频助推（Ch 3/4）</span>
          </>
        )}
      </button>

      {/* Real-time Telemetry Meter */}
      <div className="rounded-xl border border-white/[0.08] bg-[#14171D] p-4 flex flex-col gap-3">
        <div className="flex items-center justify-between">
          <span className="font-mono text-[10px] tracking-[0.16em] text-white/45 uppercase">
            REAL-TIME VCM TELEMETRY
          </span>
          <span className="font-mono text-[10px] text-white/40 tabular-nums">
            {running && activeInfo.pid ? `PID ${activeInfo.pid} · 48kHz` : "IDLE"}
          </span>
        </div>

        {/* LOW PEAK */}
        <div className="flex flex-col gap-1">
          <div className="flex justify-between font-mono text-[10px] tabular-nums">
            <span className="text-white/50">LOW IN</span>
            <span className="text-sky-400">
              {telemetry.low_peak.toFixed(3)}
            </span>
          </div>
          <div className="h-2 w-full rounded-full bg-[#0B0C0E] overflow-hidden border border-white/[0.05]">
            <div
              className="h-full rounded-full bg-gradient-to-r from-sky-500 to-cyan-300 transition-all duration-100"
              style={{ width: `${lowPct}%` }}
            />
          </div>
        </div>

        {/* OUT PEAK */}
        <div className="flex flex-col gap-1">
          <div className="flex justify-between font-mono text-[10px] tabular-nums">
            <span className="text-white/50">VCM OUT (CH 3/4)</span>
            <span className="text-[#FF5A1F]">
              {telemetry.out_peak.toFixed(3)}
            </span>
          </div>
          <div className="h-2 w-full rounded-full bg-[#0B0C0E] overflow-hidden border border-white/[0.05]">
            <div
              className="h-full rounded-full bg-gradient-to-r from-[#FF5A1F] to-amber-400 transition-all duration-100"
              style={{ width: `${outPct}%` }}
            />
          </div>
        </div>
      </div>

      {/* Collapsible Live DSP Fine-Tuning */}
      <div className="rounded-xl border border-white/[0.08] bg-[#14171D] overflow-hidden">
        <button
          type="button"
          onClick={() => setTuningOpen((o) => !o)}
          className="w-full px-4 py-3 flex items-center justify-between text-xs text-white/80 hover:bg-white/[0.03] transition-colors"
        >
          <div className="flex items-center gap-2">
            <span className="font-medium">DSP 精调参数（实时热调）</span>
            <span className="font-mono text-[10px] text-white/35">
              G:{params.gain.toFixed(2)} · {Math.round(params.lpf)}Hz
            </span>
          </div>
          {tuningOpen ? (
            <ChevronUp className="h-4 w-4 text-white/45" />
          ) : (
            <ChevronDown className="h-4 w-4 text-white/45" />
          )}
        </button>

        {tuningOpen && (
          <div className="border-t border-white/[0.06] px-4 py-3 flex flex-col gap-3">
            {/* Gain */}
            <div className="flex flex-col gap-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-white/60">Gain 强度</span>
                <span className="font-mono text-white/90 tabular-nums">
                  {params.gain.toFixed(2)}x
                </span>
              </div>
              <input
                type="range"
                min={0.1}
                max={2.0}
                step={0.05}
                value={params.gain}
                onChange={(e) =>
                  handleParamChange("gain", parseFloat(e.target.value))
                }
                className="hw-slider hw-slider-sm"
              />
            </div>

            {/* LPF */}
            <div className="flex flex-col gap-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-white/60">LPF 低通截止</span>
                <span className="font-mono text-white/90 tabular-nums">
                  {Math.round(params.lpf)} Hz
                </span>
              </div>
              <input
                type="range"
                min={80}
                max={300}
                step={5}
                value={params.lpf}
                onChange={(e) =>
                  handleParamChange("lpf", parseFloat(e.target.value))
                }
                className="hw-slider hw-slider-sm"
              />
            </div>

            {/* Compress */}
            <div className="flex flex-col gap-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-white/60">Compress 动态压缩</span>
                <span className="font-mono text-white/90 tabular-nums">
                  {params.compress.toFixed(2)}
                </span>
              </div>
              <input
                type="range"
                min={0.0}
                max={1.0}
                step={0.05}
                value={params.compress}
                onChange={(e) =>
                  handleParamChange("compress", parseFloat(e.target.value))
                }
                className="hw-slider hw-slider-sm"
              />
            </div>

            {/* Sustain */}
            <div className="flex flex-col gap-1">
              <div className="flex justify-between text-[11px]">
                <span className="text-white/60">Sustain 持续底噪门限</span>
                <span className="font-mono text-white/90 tabular-nums">
                  {params.sustain.toFixed(2)}
                </span>
              </div>
              <input
                type="range"
                min={0.0}
                max={1.0}
                step={0.01}
                value={params.sustain}
                onChange={(e) =>
                  handleParamChange("sustain", parseFloat(e.target.value))
                }
                className="hw-slider hw-slider-sm"
              />
            </div>

            <div className="flex justify-end pt-0.5">
              <button
                type="button"
                onClick={handleResetSweetSpot}
                className="inline-flex items-center gap-1 text-[11px] text-white/50 hover:text-white transition-colors"
              >
                <RotateCcw className="h-3 w-3" />
                <span>恢复实测甜点值</span>
              </button>
            </div>
          </div>
        )}
      </div>

      {errorMsg && (
        <div className="rounded-xl border border-red-500/35 bg-red-500/10 px-3.5 py-2.5 flex items-start gap-2.5 text-xs text-red-200 leading-relaxed mt-auto">
          <AlertTriangle className="h-4 w-4 shrink-0 text-red-400 mt-0.5" />
          <span className="line-clamp-3">{errorMsg}</span>
        </div>
      )}
    </div>
  );
};
