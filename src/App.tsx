import React, { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ControllerDetectPage } from "./components/ControllerDetectPage";
import { QuickEnhancePage } from "./components/QuickEnhancePage";
import { PresetsPage } from "./components/PresetsPage";
import {
  BUILTIN_PRESETS,
  loadCustomPresets,
  saveCustomPresets,
} from "./presets";
import {
  ApoStatus,
  AudioBoostParams,
  AudioBoostStatus,
  AudioTelemetry,
  ControllerState,
  EnhanceMode,
  HapticPreset,
  INITIAL_CONTROLLER_STATE,
  NavTab,
  SWEET_SPOT_PARAMS,
} from "./types";

const NAV_TABS: { id: NavTab; label: string }[] = [
  { id: "detect", label: "手柄检测" },
  { id: "enhance", label: "增强中心" },
  { id: "presets", label: "预设库" },
];

export const App: React.FC = () => {
  const [activeTab, setActiveTab] = useState<NavTab>("enhance");
  const [controller, setController] = useState<ControllerState>(
    INITIAL_CONTROLLER_STATE
  );
  const [telemetry, setTelemetry] = useState<AudioTelemetry>({
    low_peak: 0,
    out_peak: 0,
  });

  // Shared enhancement state synced between 一键增强 & 配置预设
  const [mode, setMode] = useState<EnhanceMode>("apo");
  const [apoStatus, setApoStatus] = useState<ApoStatus>({
    config_path: "C:\\Program Files\\EqualizerAPO\\config\\config.txt",
    path_exists: false,
    enabled: false,
    gain_db: 6.0,
    mute_test: false,
  });
  const [boostRunning, setBoostRunning] = useState<boolean>(false);
  const [boostProcess, setBoostProcess] = useState<string>("");
  const [boostParams, setBoostParams] =
    useState<AudioBoostParams>(SWEET_SPOT_PARAMS);

  const [customPresets, setCustomPresets] = useState<HapticPreset[]>(() =>
    loadCustomPresets()
  );
  const [activePresetId, setActivePresetId] = useState<string | null>(
    "tlou2-native"
  );

  const allPresets = useMemo(
    () => [...BUILTIN_PRESETS, ...customPresets],
    [customPresets]
  );

  const activePresetName = useMemo(() => {
    const found = allPresets.find((p) => p.id === activePresetId);
    if (found) return found.name;
    return mode === "apo" ? "自定义原生增强" : "自定义低频助推";
  }, [allPresets, activePresetId, mode]);

  useEffect(() => {
    let unlistenHid: (() => void) | undefined;
    let unlistenTelemetry: (() => void) | undefined;

    invoke<ControllerState>("get_controller_state")
      .then((initial) => setController(initial))
      .catch(() => {});

    invoke<ApoStatus>("get_apo_config")
      .then((res) => {
        setApoStatus(res);
        const matched = BUILTIN_PRESETS.find(
          (p) =>
            p.mode === "apo" &&
            p.apoGainDb !== undefined &&
            Math.abs(p.apoGainDb - res.gain_db) < 0.05
        );
        setActivePresetId(matched ? matched.id : null);
      })
      .catch(() => {});

    invoke<AudioBoostStatus>("get_audio_status")
      .then((st) => {
        setBoostRunning(st.running);
        setBoostParams(st.params);
        if (st.process_name) setBoostProcess(st.process_name);
        if (st.running) setMode("boost");
      })
      .catch(() => {});

    listen<ControllerState>("controller-state", (event) => {
      setController(event.payload);
    })
      .then((fn) => {
        unlistenHid = fn;
      })
      .catch(() => {});

    listen<AudioTelemetry>("audio-telemetry", (event) => {
      setTelemetry(event.payload);
    })
      .then((fn) => {
        unlistenTelemetry = fn;
      })
      .catch(() => {});

    return () => {
      unlistenHid?.();
      unlistenTelemetry?.();
    };
  }, []);

  const handleBoostStatusChange = useCallback((st: AudioBoostStatus) => {
    setBoostRunning(st.running);
    setBoostParams(st.params);
    if (st.process_name) setBoostProcess(st.process_name);
  }, []);

  const handleApplyPreset = useCallback(async (preset: HapticPreset) => {
    setMode(preset.mode);
    if (preset.mode === "apo") {
      const gainDb = preset.apoGainDb ?? 6.0;
      const res = await invoke<ApoStatus>("apply_apo_gain", {
        enabled: true,
        gainDb,
        muteTest: false,
      });
      setApoStatus(res);
      setActivePresetId(preset.id);
    } else {
      const params = preset.boostParams ?? SWEET_SPOT_PARAMS;
      const updated = await invoke<AudioBoostParams>("update_dsp_params", {
        params,
      });
      setBoostParams(updated);
      setActivePresetId(preset.id);
    }
  }, []);

  const handleImportPreset = useCallback(
    async (preset: HapticPreset) => {
      const nextCustom = [preset, ...customPresets];
      setCustomPresets(nextCustom);
      saveCustomPresets(nextCustom);
      await handleApplyPreset(preset);
    },
    [customPresets, handleApplyPreset]
  );

  const handleExportCurrent = useCallback(() => {
    const payload: HapticPreset = {
      id: `export-${Date.now()}`,
      name: activePresetName,
      gameTag: mode === "apo" ? "原生增强" : "通用低频",
      description:
        mode === "apo"
          ? `DSWire 原生 3/4 声道增强 (+${apoStatus.gain_db.toFixed(1)} dB)`
          : `DSWire 低频助推 (${boostParams.gain.toFixed(2)}x / ${Math.round(boostParams.lpf)}Hz)`,
      mode,
      apoGainDb: mode === "apo" ? apoStatus.gain_db : undefined,
      boostParams: mode === "boost" ? boostParams : undefined,
    };

    const blob = new Blob([JSON.stringify(payload, null, 2)], {
      type: "application/json",
    });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = `dswire-preset-${mode}.json`;
    document.body.appendChild(link);
    link.click();
    link.remove();
    URL.revokeObjectURL(url);
  }, [activePresetName, mode, apoStatus.gain_db, boostParams]);

  return (
    <div className="h-screen w-screen overflow-hidden flex flex-col bg-[#090A0C] text-[#ECEFF4]">
      {/* Top Navigation Bar */}
      <header className="h-[60px] shrink-0 border-b border-white/[0.07] bg-[#0C0E12] px-6 grid grid-cols-3 items-center">
        {/* Left: Minimal Brand Mark */}
        <div className="flex items-center gap-2.5">
          <span className="h-2.5 w-2.5 rounded-full bg-[#ff5500]" />
          <span className="font-mono text-sm font-bold tracking-[0.14em] text-white">
            DSWire
          </span>
        </div>

        {/* Center: 3-Tab Segmented Navigation */}
        <nav className="justify-self-center inline-flex rounded-xl border border-white/[0.08] bg-[#090A0C] p-1 gap-1">
          {NAV_TABS.map((tab) => {
            const active = activeTab === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                onClick={() => setActiveTab(tab.id)}
                className={`px-4 py-1.5 rounded-lg text-xs font-medium transition-all ${
                  active
                    ? "bg-[#1C2029] text-white shadow-[inset_0_1px_0_rgba(255,255,255,0.08)]"
                    : "text-white/45 hover:text-white/80"
                }`}
              >
                {tab.label}
              </button>
            );
          })}
        </nav>

        {/* Right: Compact Hardware & Active Mode Status Capsule */}
        <div className="justify-self-end flex items-center gap-2">
          {boostRunning ? (
            <span className="inline-flex items-center gap-1.5 rounded-full border border-[#ff5500]/45 bg-[#ff5500]/15 px-3 py-1 text-[11px] font-medium text-[#ff8547] whitespace-nowrap">
              <span className="h-1.5 w-1.5 rounded-full bg-[#ff5500] animate-pulse" />
              音频转震动运行中
            </span>
          ) : apoStatus.enabled ? (
            <span className="inline-flex items-center gap-1.5 rounded-full border border-[#ff5500]/45 bg-[#ff5500]/15 px-3 py-1 font-mono text-[11px] font-medium text-[#ff8547] whitespace-nowrap">
              APO +{apoStatus.gain_db.toFixed(1)}dB
            </span>
          ) : null}

          <div className="inline-flex items-center gap-2 rounded-full border border-white/[0.08] bg-[#12151C] px-3.5 py-1.5 text-xs">
            <span
              className={`h-2 w-2 rounded-full ${
                controller.connected
                  ? "bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.75)]"
                  : "bg-white/30"
              }`}
            />
            <span className="text-white/80 whitespace-nowrap">
              {controller.connected
                ? `有线已连接 · ${controller.device_name ?? "DualSense"}`
                : "等待手柄接入"}
            </span>
          </div>
        </div>
      </header>

      {/* Centered Single-Page Main Content Area */}
      <main className="flex-1 min-h-0 overflow-hidden">
        {activeTab === "detect" && (
          <ControllerDetectPage
            controller={controller}
            telemetry={telemetry}
            audioActive={boostRunning}
          />
        )}

        {activeTab === "enhance" && (
          <QuickEnhancePage
            mode={mode}
            onModeChange={setMode}
            activePresetName={activePresetName}
            apoStatus={apoStatus}
            onApoStatusChange={setApoStatus}
            onManualTune={() => setActivePresetId(null)}
            boostRunning={boostRunning}
            boostProcess={boostProcess}
            onBoostProcessChange={setBoostProcess}
            onBoostStatusChange={handleBoostStatusChange}
            boostParams={boostParams}
            onBoostParamsChange={setBoostParams}
            telemetry={telemetry}
          />
        )}

        {activeTab === "presets" && (
          <PresetsPage
            presets={allPresets}
            activePresetId={activePresetId}
            onApplyPreset={handleApplyPreset}
            onImportPreset={handleImportPreset}
            onExportCurrent={handleExportCurrent}
          />
        )}
      </main>
    </div>
  );
};

export default App;
