import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Sliders, Waves } from "lucide-react";
import { DualSenseScene } from "./components/DualSenseScene";
import { ApoPanel } from "./components/ApoPanel";
import { AudioBoostPanel } from "./components/AudioBoostPanel";
import {
  AudioTelemetry,
  ConsoleMode,
  ControllerState,
  INITIAL_CONTROLLER_STATE,
} from "./types";

export const App: React.FC = () => {
  const [mode, setMode] = useState<ConsoleMode>("apo");
  const [controller, setController] = useState<ControllerState>(
    INITIAL_CONTROLLER_STATE
  );
  const [telemetry, setTelemetry] = useState<AudioTelemetry>({
    low_peak: 0,
    out_peak: 0,
  });
  const [audioActive, setAudioActive] = useState<boolean>(false);

  useEffect(() => {
    let unlistenHid: (() => void) | undefined;
    let unlistenTelemetry: (() => void) | undefined;

    // Fetch initial controller state immediately on mount
    invoke<ControllerState>("get_controller_state")
      .then((initial) => setController(initial))
      .catch(() => {});

    // Subscribe to ~60Hz read-only HID controller state events
    listen<ControllerState>("controller-state", (event) => {
      setController(event.payload);
    })
      .then((fn) => {
        unlistenHid = fn;
      })
      .catch(() => {});

    // Subscribe to ~100ms audio boost peak telemetry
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

  return (
    <main className="h-screen w-screen overflow-hidden flex bg-[#090A0C] text-[#ECEFF4]">
      {/* Left Viewport (~60%): Three.js 3D DualSense Interactive Stage */}
      <section className="w-[60%] h-full relative border-r border-white/[0.08]">
        <DualSenseScene
          controller={controller}
          telemetry={telemetry}
          audioActive={audioActive}
        />
      </section>

      {/* Right Control Bay (~40%): Dual-Track Haptic Console */}
      <aside className="w-[40%] h-full bg-[#0E1014] flex flex-col p-5 gap-4 overflow-hidden">
        {/* Top Segmented Control */}
        <div className="rounded-xl border border-white/[0.08] bg-[#090A0C] p-1 grid grid-cols-2 gap-1 shrink-0">
          <button
            type="button"
            onClick={() => setMode("apo")}
            className={`rounded-lg py-2.5 px-3 flex items-center justify-center gap-2 text-xs font-medium transition-all ${
              mode === "apo"
                ? "bg-[#1A1E26] text-white shadow-[inset_0_1px_0_rgba(255,255,255,0.1)]"
                : "text-white/45 hover:text-white/80"
            }`}
          >
            <Sliders className="h-3.5 w-3.5 text-[#FF5A1F]" />
            <span>原生增强 (APO)</span>
          </button>

          <button
            type="button"
            onClick={() => setMode("boost")}
            className={`rounded-lg py-2.5 px-3 flex items-center justify-center gap-2 text-xs font-medium transition-all ${
              mode === "boost"
                ? "bg-[#1A1E26] text-white shadow-[inset_0_1px_0_rgba(255,255,255,0.1)]"
                : "text-white/45 hover:text-white/80"
            }`}
          >
            <Waves className="h-3.5 w-3.5 text-sky-400" />
            <span>低频助推 (非原生)</span>
            {audioActive && (
              <span className="h-1.5 w-1.5 rounded-full bg-[#FF5A1F] animate-pulse" />
            )}
          </button>
        </div>

        {/* Active Console Track */}
        <div className="flex-1 min-h-0 flex flex-col">
          {mode === "apo" ? (
            <ApoPanel />
          ) : (
            <AudioBoostPanel
              telemetry={telemetry}
              onActiveChange={setAudioActive}
            />
          )}
        </div>

        {/* Minimalist hardware safety footer */}
        <footer className="shrink-0 pt-2 border-t border-white/[0.06] flex items-center justify-between font-mono text-[10px] text-white/30">
          <span>HID READ-ONLY · ZERO TRIGGER INTERFERENCE</span>
          <span>v0.2.0</span>
        </footer>
      </aside>
    </main>
  );
};

export default App;
