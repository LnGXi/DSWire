import React, { useEffect, useState } from "react";
import {
  AudioTelemetry,
  ControllerState,
  formatSignedPct,
  stickToPercent,
  triggerToPercent,
} from "../types";

interface ControllerDetectPageProps {
  controller: ControllerState;
  telemetry: AudioTelemetry;
  audioActive: boolean;
}

const ACCENT = "#ff5500";

export const ControllerDetectPage: React.FC<ControllerDetectPageProps> = ({
  controller,
  telemetry,
  audioActive,
}) => {
  const [wireframe, setWireframe] = useState<boolean>(false);
  const [pageHidden, setPageHidden] = useState<boolean>(
    typeof document !== "undefined" ? document.hidden : false
  );
  const [renderedController, setRenderedController] =
    useState<ControllerState>(controller);
  const [renderedPeak, setRenderedPeak] = useState<number>(0);

  // Pause SVG updates while window is minimized or hidden in background
  useEffect(() => {
    const onVisibility = () => {
      setPageHidden(document.hidden);
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => document.removeEventListener("visibilitychange", onVisibility);
  }, []);

  useEffect(() => {
    if (!pageHidden) {
      setRenderedController(controller);
    }
  }, [controller, pageHidden]);

  useEffect(() => {
    if (!pageHidden) {
      setRenderedPeak(audioActive ? Math.min(1, telemetry.out_peak * 1.4) : 0);
    }
  }, [telemetry.out_peak, audioActive, pageHidden]);

  const c = renderedController;

  const lxNorm = (c.lx - 128) / 127.5;
  const lyNorm = (c.ly - 128) / 127.5;
  const rxNorm = (c.rx - 128) / 127.5;
  const ryNorm = (c.ry - 128) / 127.5;

  const lxPct = stickToPercent(c.lx);
  const lyPct = stickToPercent(c.ly);
  const rxPct = stickToPercent(c.rx);
  const ryPct = stickToPercent(c.ry);
  const l2Pct = triggerToPercent(c.l2);
  const r2Pct = triggerToPercent(c.r2);

  const dUp = c.dpad === 0 || c.dpad === 1 || c.dpad === 7;
  const dRight = c.dpad === 1 || c.dpad === 2 || c.dpad === 3;
  const dDown = c.dpad === 3 || c.dpad === 4 || c.dpad === 5;
  const dLeft = c.dpad === 5 || c.dpad === 6 || c.dpad === 7;

  // Visual palette for Solid vs Wireframe modes
  const shellFill = wireframe ? "none" : "#181B22";
  const shellStroke = wireframe ? "rgba(255,255,255,0.42)" : "rgba(255,255,255,0.16)";
  const innerFill = wireframe ? "none" : "#101217";
  const innerStroke = wireframe ? "rgba(255,255,255,0.22)" : "rgba(255,255,255,0.08)";
  const btnFill = (pressed: boolean) =>
    pressed ? ACCENT : wireframe ? "none" : "#222631";
  const btnStroke = (pressed: boolean) =>
    pressed ? ACCENT : wireframe ? "rgba(255,255,255,0.38)" : "rgba(255,255,255,0.16)";
  const iconStroke = (pressed: boolean) =>
    pressed ? "#090A0C" : wireframe ? "rgba(255,255,255,0.6)" : "rgba(255,255,255,0.68)";

  const stickMaxOffset = 22;
  const lsDotX = 278 + lxNorm * stickMaxOffset;
  const lsDotY = 276 + lyNorm * stickMaxOffset;
  const rsDotX = 482 + rxNorm * stickMaxOffset;
  const rsDotY = 276 + ryNorm * stickMaxOffset;

  const lDrift = Math.abs(lxPct) >= 5 || Math.abs(lyPct) >= 5;
  const rDrift = Math.abs(rxPct) >= 5 || Math.abs(ryPct) >= 5;

  return (
    <div className="h-full w-full flex flex-col items-center justify-between px-8 py-6 max-w-5xl mx-auto">
      {/* Top-right compact Solid / Wireframe switch */}
      <div className="w-full flex justify-end">
        <div className="inline-flex rounded-lg border border-white/[0.08] bg-[#101217] p-0.5 text-xs">
          <button
            type="button"
            onClick={() => setWireframe(false)}
            className={`px-3 py-1 rounded-md transition-colors ${
              !wireframe
                ? "bg-[#20242E] text-white font-medium"
                : "text-white/45 hover:text-white/80"
            }`}
          >
            实体
          </button>
          <button
            type="button"
            onClick={() => setWireframe(true)}
            className={`px-3 py-1 rounded-md transition-colors ${
              wireframe
                ? "bg-[#20242E] text-white font-medium"
                : "text-white/45 hover:text-white/80"
            }`}
          >
            线框
          </button>
        </div>
      </div>

      {/* Centered 2D DualSense Industrial Vector Canvas */}
      <div className="flex-1 w-full flex items-center justify-center min-h-0">
        <svg
          viewBox="0 0 760 470"
          className="w-full max-w-[660px] max-h-full select-none"
          role="img"
          aria-label="DualSense 手柄实时视图"
        >
          <defs>
            <filter id="hapticGlow" x="-30%" y="-30%" width="160%" height="160%">
              <feGaussianBlur stdDeviation="12" result="blur" />
              <feMerge>
                <feMergeNode in="blur" />
                <feMergeNode in="SourceGraphic" />
              </feMerge>
            </filter>
            <clipPath id="l2Clip">
              <rect x="148" y="34" width="96" height="26" rx="9" />
            </clipPath>
            <clipPath id="r2Clip">
              <rect x="516" y="34" width="96" height="26" rx="9" />
            </clipPath>
          </defs>

          {/* Subtle haptic pulse halos along left & right grips when audio boost outputs */}
          {renderedPeak > 0.02 && (
            <g filter="url(#hapticGlow)" opacity={renderedPeak * 0.85}>
              <path
                d="M 102 220 C 78 300, 68 386, 108 426 C 142 454, 184 420, 210 356"
                fill="none"
                stroke={ACCENT}
                strokeWidth="8"
                strokeLinecap="round"
              />
              <path
                d="M 658 220 C 682 300, 692 386, 652 426 C 618 454, 576 420, 550 356"
                fill="none"
                stroke={ACCENT}
                strokeWidth="8"
                strokeLinecap="round"
              />
            </g>
          )}

          {/* L2 / R2 Analog Triggers (top blocks with linear fill) */}
          <g>
            <rect
              x="148"
              y="34"
              width="96"
              height="26"
              rx="9"
              fill={wireframe ? "none" : "#14171E"}
              stroke={c.l2 > 4 ? ACCENT : shellStroke}
              strokeWidth="1.5"
            />
            {c.l2 > 0 && (
              <rect
                x="148"
                y={34 + 26 * (1 - c.l2 / 255)}
                width="96"
                height={26 * (c.l2 / 255)}
                fill={ACCENT}
                opacity="0.9"
                clipPath="url(#l2Clip)"
              />
            )}
            <text
              x="196"
              y="51"
              textAnchor="middle"
              className="font-mono text-[11px] font-semibold"
              fill={c.l2 > 130 ? "#090A0C" : "rgba(255,255,255,0.6)"}
            >
              L2
            </text>

            <rect
              x="516"
              y="34"
              width="96"
              height="26"
              rx="9"
              fill={wireframe ? "none" : "#14171E"}
              stroke={c.r2 > 4 ? ACCENT : shellStroke}
              strokeWidth="1.5"
            />
            {c.r2 > 0 && (
              <rect
                x="516"
                y={34 + 26 * (1 - c.r2 / 255)}
                width="96"
                height={26 * (c.r2 / 255)}
                fill={ACCENT}
                opacity="0.9"
                clipPath="url(#r2Clip)"
              />
            )}
            <text
              x="564"
              y="51"
              textAnchor="middle"
              className="font-mono text-[11px] font-semibold"
              fill={c.r2 > 130 ? "#090A0C" : "rgba(255,255,255,0.6)"}
            >
              R2
            </text>
          </g>

          {/* L1 / R1 Bumpers */}
          <g>
            <path
              d="M 138 82 Q 196 64 252 78 L 248 96 Q 196 86 142 98 Z"
              fill={btnFill(c.l1)}
              stroke={btnStroke(c.l1)}
              strokeWidth="1.5"
            />
            <path
              d="M 622 82 Q 564 64 508 78 L 512 96 Q 564 86 618 98 Z"
              fill={btnFill(c.r1)}
              stroke={btnStroke(c.r1)}
              strokeWidth="1.5"
            />
          </g>

          {/* Main DualSense Body Silhouette */}
          <path
            d="M 244 96
               L 516 96
               C 586 96, 636 124, 656 184
               C 678 250, 694 358, 666 412
               C 648 446, 606 446, 582 414
               L 530 338
               C 516 322, 496 316, 474 316
               L 286 316
               C 264 316, 244 322, 230 338
               L 178 414
               C 154 446, 112 446, 94 412
               C 66 358, 82 250, 104 184
               C 124 124, 174 96, 244 96 Z"
            fill={shellFill}
            stroke={shellStroke}
            strokeWidth="2"
          />

          {/* Inner Lower Black Trim (Two-tone DualSense signature contour) */}
          <path
            d="M 232 224
               C 256 218, 504 218, 528 224
               L 556 326
               C 542 332, 524 328, 510 316
               L 250 316
               C 236 328, 218 332, 204 326 Z"
            fill={innerFill}
            stroke={innerStroke}
            strokeWidth="1.25"
          />

          {/* Touchpad + Side Lightbars */}
          <g>
            <path
              d="M 274 99 L 486 99 L 474 202 Q 472 210 464 210 L 296 210 Q 288 210 286 202 Z"
              fill={c.touchpad ? ACCENT : wireframe ? "none" : "#13161D"}
              stroke={c.touchpad ? ACCENT : shellStroke}
              strokeWidth="1.6"
            />
            {/* Lightbar strips */}
            <line
              x1="270"
              y1="104"
              x2="282"
              y2="202"
              stroke={c.touchpad ? ACCENT : c.connected ? "#38BDF8" : "rgba(255,255,255,0.16)"}
              strokeWidth="3.5"
              strokeLinecap="round"
            />
            <line
              x1="490"
              y1="104"
              x2="478"
              y2="202"
              stroke={c.touchpad ? ACCENT : c.connected ? "#38BDF8" : "rgba(255,255,255,0.16)"}
              strokeWidth="3.5"
              strokeLinecap="round"
            />
          </g>

          {/* Create & Options Buttons */}
          <rect
            x="244"
            y="124"
            width="12"
            height="28"
            rx="6"
            transform="rotate(-10 250 138)"
            fill={btnFill(c.create)}
            stroke={btnStroke(c.create)}
            strokeWidth="1.4"
          />
          <rect
            x="504"
            y="124"
            width="12"
            height="28"
            rx="6"
            transform="rotate(10 510 138)"
            fill={btnFill(c.options)}
            stroke={btnStroke(c.options)}
            strokeWidth="1.4"
          />

          {/* D-Pad Cluster (Left) */}
          <g transform="translate(182, 196)">
            {/* Up */}
            <path
              d="M -14 -44 L 14 -44 Q 16 -44 16 -41 L 16 -16 L 0 -4 L -16 -16 L -16 -41 Q -16 -44 -14 -44 Z"
              fill={btnFill(dUp)}
              stroke={btnStroke(dUp)}
              strokeWidth="1.4"
            />
            {/* Down */}
            <path
              d="M -14 44 L 14 44 Q 16 44 16 41 L 16 16 L 0 4 L -16 16 L -16 41 Q -16 44 -14 44 Z"
              fill={btnFill(dDown)}
              stroke={btnStroke(dDown)}
              strokeWidth="1.4"
            />
            {/* Left */}
            <path
              d="M -44 -14 L -44 14 Q -44 16 -41 16 L -16 16 L -4 0 L -16 -16 L -41 -16 Q -44 -16 -44 -14 Z"
              fill={btnFill(dLeft)}
              stroke={btnStroke(dLeft)}
              strokeWidth="1.4"
            />
            {/* Right */}
            <path
              d="M 44 -14 L 44 14 Q 44 16 41 16 L 16 16 L 4 0 L 16 -16 L 41 -16 Q 44 -16 44 -14 Z"
              fill={btnFill(dRight)}
              stroke={btnStroke(dRight)}
              strokeWidth="1.4"
            />
          </g>

          {/* Face Buttons Cluster (Right: Triangle, Circle, Cross, Square) */}
          <g transform="translate(578, 196)">
            {/* Triangle (Top) */}
            <g transform="translate(0, -34)">
              <circle
                r="17"
                fill={btnFill(c.triangle)}
                stroke={btnStroke(c.triangle)}
                strokeWidth="1.5"
              />
              <polygon
                points="0,-8 8,6 -8,6"
                fill="none"
                stroke={iconStroke(c.triangle)}
                strokeWidth="1.8"
                strokeLinejoin="round"
              />
            </g>

            {/* Circle (Right) */}
            <g transform="translate(34, 0)">
              <circle
                r="17"
                fill={btnFill(c.circle)}
                stroke={btnStroke(c.circle)}
                strokeWidth="1.5"
              />
              <circle
                r="7.5"
                fill="none"
                stroke={iconStroke(c.circle)}
                strokeWidth="1.8"
              />
            </g>

            {/* Cross (Bottom) */}
            <g transform="translate(0, 34)">
              <circle
                r="17"
                fill={btnFill(c.cross)}
                stroke={btnStroke(c.cross)}
                strokeWidth="1.5"
              />
              <path
                d="M -6.5 -6.5 L 6.5 6.5 M 6.5 -6.5 L -6.5 6.5"
                stroke={iconStroke(c.cross)}
                strokeWidth="1.9"
                strokeLinecap="round"
              />
            </g>

            {/* Square (Left) */}
            <g transform="translate(-34, 0)">
              <circle
                r="17"
                fill={btnFill(c.square)}
                stroke={btnStroke(c.square)}
                strokeWidth="1.5"
              />
              <rect
                x="-6.5"
                y="-6.5"
                width="13"
                height="13"
                rx="1"
                fill="none"
                stroke={iconStroke(c.square)}
                strokeWidth="1.8"
              />
            </g>
          </g>

          {/* Left Analog Stick (Well + Crosshair + Live Position Dot) */}
          <g>
            <circle
              cx="278"
              cy="276"
              r="36"
              fill={wireframe ? "none" : "#0D0F14"}
              stroke={c.l3 ? ACCENT : shellStroke}
              strokeWidth={c.l3 ? "2.4" : "1.5"}
            />
            {/* Crosshair */}
            <line
              x1="278"
              y1="246"
              x2="278"
              y2="306"
              stroke="rgba(255,255,255,0.12)"
              strokeWidth="1"
            />
            <line
              x1="248"
              y1="276"
              x2="308"
              y2="276"
              stroke="rgba(255,255,255,0.12)"
              strokeWidth="1"
            />
            {/* Drift vector line */}
            <line
              x1="278"
              y1="276"
              x2={lsDotX}
              y2={lsDotY}
              stroke={ACCENT}
              strokeWidth="1.5"
              opacity={lDrift ? 0.75 : 0.25}
            />
            {/* Live stick dot */}
            <circle
              cx={lsDotX}
              cy={lsDotY}
              r={c.l3 ? "11" : "8.5"}
              fill={c.l3 || lDrift ? ACCENT : "#ECEFF4"}
            />
          </g>

          {/* Right Analog Stick (Well + Crosshair + Live Position Dot) */}
          <g>
            <circle
              cx="482"
              cy="276"
              r="36"
              fill={wireframe ? "none" : "#0D0F14"}
              stroke={c.r3 ? ACCENT : shellStroke}
              strokeWidth={c.r3 ? "2.4" : "1.5"}
            />
            <line
              x1="482"
              y1="246"
              x2="482"
              y2="306"
              stroke="rgba(255,255,255,0.12)"
              strokeWidth="1"
            />
            <line
              x1="452"
              y1="276"
              x2="512"
              y2="276"
              stroke="rgba(255,255,255,0.12)"
              strokeWidth="1"
            />
            <line
              x1="482"
              y1="276"
              x2={rsDotX}
              y2={rsDotY}
              stroke={ACCENT}
              strokeWidth="1.5"
              opacity={rDrift ? 0.75 : 0.25}
            />
            <circle
              cx={rsDotX}
              cy={rsDotY}
              r={c.r3 ? "11" : "8.5"}
              fill={c.r3 || rDrift ? ACCENT : "#ECEFF4"}
            />
          </g>

          {/* Center PS & Mute Buttons */}
          <circle
            cx="380"
            cy="266"
            r="15"
            fill={btnFill(c.ps)}
            stroke={btnStroke(c.ps)}
            strokeWidth="1.5"
          />
          <text
            x="380"
            y="270"
            textAnchor="middle"
            className="font-mono text-[9px] font-bold"
            fill={iconStroke(c.ps)}
          >
            PS
          </text>

          <rect
            x="366"
            y="292"
            width="28"
            height="8"
            rx="4"
            fill={btnFill(c.mute)}
            stroke={btnStroke(c.mute)}
            strokeWidth="1.2"
          />
        </svg>
      </div>

      {/* Bottom Clean Large Numeric Readouts (LS / RS + L2 / R2 Linear Bars) */}
      <div className="w-full grid grid-cols-4 gap-3 pt-2">
        {/* L2 Bar */}
        <div className="rounded-xl border border-white/[0.07] bg-[#101217] px-4 py-3 flex flex-col gap-2">
          <div className="flex items-baseline justify-between">
            <span className="font-mono text-xs text-white/45">L2</span>
            <span className="font-mono text-lg font-semibold tabular-nums text-white/90">
              {l2Pct}%
            </span>
          </div>
          <div className="h-1.5 w-full rounded-full bg-[#1C2029] overflow-hidden">
            <div
              className="h-full rounded-full bg-[#ff5500] transition-[width] duration-75"
              style={{ width: `${l2Pct}%` }}
            />
          </div>
        </div>

        {/* LS Coordinates */}
        <div className="rounded-xl border border-white/[0.07] bg-[#101217] px-4 py-3 flex flex-col justify-between">
          <span className="font-mono text-xs text-white/45">LS</span>
          <div
            className={`font-mono text-lg font-semibold tabular-nums ${
              lDrift ? "text-[#ff5500]" : "text-white/90"
            }`}
          >
            {formatSignedPct(lxPct)} / {formatSignedPct(lyPct)}
          </div>
        </div>

        {/* RS Coordinates */}
        <div className="rounded-xl border border-white/[0.07] bg-[#101217] px-4 py-3 flex flex-col justify-between">
          <span className="font-mono text-xs text-white/45">RS</span>
          <div
            className={`font-mono text-lg font-semibold tabular-nums ${
              rDrift ? "text-[#ff5500]" : "text-white/90"
            }`}
          >
            {formatSignedPct(rxPct)} / {formatSignedPct(ryPct)}
          </div>
        </div>

        {/* R2 Bar */}
        <div className="rounded-xl border border-white/[0.07] bg-[#101217] px-4 py-3 flex flex-col gap-2">
          <div className="flex items-baseline justify-between">
            <span className="font-mono text-xs text-white/45">R2</span>
            <span className="font-mono text-lg font-semibold tabular-nums text-white/90">
              {r2Pct}%
            </span>
          </div>
          <div className="h-1.5 w-full rounded-full bg-[#1C2029] overflow-hidden">
            <div
              className="h-full rounded-full bg-[#ff5500] transition-[width] duration-75"
              style={{ width: `${r2Pct}%` }}
            />
          </div>
        </div>
      </div>
    </div>
  );
};
