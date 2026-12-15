import React, { useRef, useState } from "react";
import { Check, Download, Upload } from "lucide-react";
import { HapticPreset } from "../types";
import { parseImportedPresetJson } from "../presets";

interface PresetsPageProps {
  presets: HapticPreset[];
  activePresetId: string | null;
  onApplyPreset: (preset: HapticPreset) => Promise<void>;
  onImportPreset: (preset: HapticPreset) => Promise<void>;
  onExportCurrent: () => void;
}

export const PresetsPage: React.FC<PresetsPageProps> = ({
  presets,
  activePresetId,
  onApplyPreset,
  onImportPreset,
  onExportCurrent,
}) => {
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const [notice, setNotice] = useState<{ text: string; error?: boolean } | null>(
    null
  );
  const [applyingId, setApplyingId] = useState<string | null>(null);

  const showNotice = (text: string, error = false) => {
    setNotice({ text, error });
    window.setTimeout(() => {
      setNotice((prev) => (prev?.text === text ? null : prev));
    }, 2600);
  };

  const handleApply = async (preset: HapticPreset) => {
    setApplyingId(preset.id);
    try {
      await onApplyPreset(preset);
      showNotice(`已应用「${preset.name}」`);
    } catch (err) {
      showNotice(String(err), true);
    } finally {
      setApplyingId(null);
    }
  };

  const handleFileChange = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    try {
      const text = await file.text();
      const imported = parseImportedPresetJson(text);
      await onImportPreset(imported);
      showNotice(`已导入并应用「${imported.name}」`);
    } catch (err) {
      showNotice(err instanceof Error ? err.message : String(err), true);
    }
  };

  const handleExport = () => {
    onExportCurrent();
    showNotice("已导出当前配置 JSON");
  };

  return (
    <div className="h-full w-full flex flex-col px-8 py-6 max-w-5xl mx-auto gap-5 min-h-0">
      {/* Top Action Bar */}
      <div className="flex items-center justify-between shrink-0">
        <div className="flex items-center gap-3">
          <h2 className="text-base font-semibold text-white/95">预设库</h2>
          {notice && (
            <span
              className={`rounded-full px-3 py-0.5 text-xs ${
                notice.error
                  ? "bg-red-500/15 text-red-300"
                  : "bg-[#ff5500]/15 text-[#ff8547]"
              }`}
            >
              {notice.text}
            </span>
          )}
        </div>

        <div className="flex items-center gap-2">
          <input
            ref={fileInputRef}
            type="file"
            accept=".json,application/json"
            onChange={(e) => void handleFileChange(e)}
            className="hidden"
          />
          <button
            type="button"
            onClick={() => fileInputRef.current?.click()}
            className="inline-flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#101217] px-3 py-1.5 text-xs text-white/80 hover:border-white/25 hover:text-white transition-colors"
          >
            <Upload className="h-3.5 w-3.5" />
            <span>导入配置 (JSON)</span>
          </button>
          <button
            type="button"
            onClick={handleExport}
            className="inline-flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#101217] px-3 py-1.5 text-xs text-white/80 hover:border-white/25 hover:text-white transition-colors"
          >
            <Download className="h-3.5 w-3.5" />
            <span>导出当前配置</span>
          </button>
        </div>
      </div>

      {/* 2-Column Clean Preset Card Grid */}
      <div className="thin-scroll flex-1 overflow-y-auto pr-1">
        <div className="grid grid-cols-2 gap-4 pb-2">
          {presets.map((preset) => {
            const isActive = activePresetId === preset.id;
            const isApplying = applyingId === preset.id;

            return (
              <div
                key={preset.id}
                className={`rounded-2xl border p-5 flex flex-col justify-between gap-4 transition-all ${
                  isActive
                    ? "border-[#ff5500]/60 bg-[#161312] shadow-[0_0_24px_rgba(255,85,0,0.08)]"
                    : "border-white/[0.08] bg-[#101217] hover:border-white/15"
                }`}
              >
                <div className="flex flex-col gap-2">
                  <div className="flex items-center justify-between gap-2">
                    <h3 className="text-sm font-semibold text-white/95 truncate">
                      {preset.name}
                    </h3>
                    <span
                      className={`shrink-0 rounded-md px-2 py-0.5 text-[11px] font-medium ${
                        preset.mode === "apo"
                          ? "bg-[#ff5500]/15 text-[#ff7b3b]"
                          : "bg-sky-500/15 text-sky-300"
                      }`}
                    >
                      {preset.gameTag}
                    </span>
                  </div>
                  <p className="text-xs text-white/55 leading-relaxed">
                    {preset.description}
                  </p>
                </div>

                <div className="flex justify-end">
                  <button
                    type="button"
                    disabled={isApplying}
                    onClick={() => void handleApply(preset)}
                    className={`inline-flex items-center gap-1.5 rounded-lg px-3.5 py-1.5 text-xs font-medium transition-all ${
                      isActive
                        ? "bg-[#ff5500] text-white"
                        : "border border-white/12 bg-[#181B22] text-white/85 hover:border-[#ff5500]/60 hover:text-white"
                    }`}
                  >
                    {isActive && <Check className="h-3.5 w-3.5" />}
                    <span>{isActive ? "当前生效" : "一键应用"}</span>
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
};
