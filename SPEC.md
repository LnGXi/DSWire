# DSWire — Project Specification & Agent Instructions

## 1. Product Identity
- **Name:** `DSWire` (`dswire.exe`)
- **Goal:** A lightweight, **wired-only (USB)** DualSense haptics & adaptive trigger enhancement engine for Windows 10/11, written in pure Rust.
- **Core Philosophy:** Zero Bluetooth code, zero wireless compromise, zero virtual audio cables (no VB-CABLE), low CPU (<1%), single-binary distribution.

## 2. Hard Constraints & Safety Rules
1. **OS & Hardware:** Windows 10/11 (`x86_64`), USB-connected DualSense (`VID: 0x054C`, `PID: 0x0CE6` / DualSense Edge `0x0DF2`). Do NOT implement Bluetooth transport.
2. **License Hygiene (MIT Only):**
   - Project license: MIT.
   - You may reference design concepts from MIT-licensed projects (`MaximumFreak/dsz`, `Yugalmg/dsz-usb-audio`, `WujekFoliarz/DualSenseY-v2`) and MUST log attributions in `THIRD_PARTY_NOTICES.txt`.
   - **STRICTLY FORBIDDEN:** Do NOT copy or integrate any GPL-3.0 code (e.g., `viiper_host`).
3. **Actuator Hardware Safety (MANDATORY):**
   - DualSense voice coil motors (VCM) can overheat or clip if fed DC offset or sustained maxed-out signals.
   - Every audio path outputting to DualSense channels 3 & 4 MUST pass through:
     1. **20 Hz High-Pass Filter** (DC offset removal).
     2. **Soft Limiter (`tanh` or ceiling clamp `[-0.95, 0.95]`)** so even 200% gain never hard-clips.
4. **Windows Crate Stability:**
   - Before writing COM/WASAPI boilerplate, verify exact API signatures for the chosen `windows` / `wasapi` crate versions in `Cargo.toml` so `cargo check` passes cleanly without version mismatch loops.

---

## 3. Core Technical Architecture

### Key Mechanism: Native + Subtle Audio Overlay (Zero-Hook Hybrid Mode)
To enhance games that ALREADY have native DualSense support (e.g., *The Last of Us Part II*, where native haptics only fire on big events while footsteps/dialogue are silent) WITHOUT breaking native adaptive triggers or native event haptics:
- **Capture:** Use Windows **WASAPI Application Loopback Capture** (`AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`) targeting ONLY the active game's PID. (Isolates game audio from Discord/browser/music and keeps Dolby Atmos/Bluetooth headphones undisturbed).
- **DSP Pipeline (48 kHz stereo float):**
  1. `HPF @ 20Hz` (protect VCM).
  2. `LPF @ 160Hz–220Hz` (configurable; keeps footsteps, voice chest resonance, and impacts while cutting harsh treble).
  3. **Upward/Downward Dynamics Compressor** (configurable threshold & ratio): boosts quiet micro-details (footsteps, dialogue rumble) while restraining loud explosions.
  4. **Gain (`0.0` to `2.0`)** + **Soft Limiter (`tanh`)**.
- **Output (Critical):**
  - Locate the playback audio endpoint containing `"DualSense"` / `"Wireless Controller"`.
  - Open it in **WASAPI Shared Mode** at **4 channels (Quadraphonic), 48 kHz**.
  - Write `0.0` to Channels 1 & 2 (Front L/R — controller speaker/headphone jack) and write the processed stereo haptics to **Channels 3 & 4 (Back L/R — left/right VCM actuators)**.
  - *Why Shared Mode?* Windows Audio Engine automatically mixes DSWire's subtle texture layer right on top of the game's native 3/4 haptics with ~10ms latency and zero DLL injection.

---

## 4. Directory Layout
```text
dswire/
├── Cargo.toml
├── THIRD_PARTY_NOTICES.txt
├── profiles/
│   └── default.toml
└── src/
    ├── main.rs
    ├── audio/
    │   ├── capture.rs      # WASAPI per-PID Process Loopback capture
    │   ├── dsp.rs          # 20Hz HPF, LPF, Compressor, Gain, Soft Limiter
    │   └── output.rs       # DualSense 4-ch WASAPI Shared Mode writer (ch 3/4 only)
    ├── device/
    │   ├── hid.rs          # (Phase 2) USB HID adaptive trigger & LED packets
    │   └── health.rs       # Startup check: verify DualSense is enabled & 4-channel
    ├── engine/
    │   ├── detector.rs     # (Phase 2) Foreground process watcher & profile matcher
    │   ├── profiler.rs     # (Phase 3) 30s rustfft audio analyzer -> auto-generate .toml
    │   └── xinput_gate.rs  # (Phase 3) Virtual Xbox 360 rumble-gated audio haptics
    └── profile/
        └── schema.rs       # serde + toml profile definitions
```

---

## 5. Phased Execution Plan (STRICTLY ONE PHASE AT A TIME)

### Phase 1: MVP CLI Overlay (EXECUTE THIS FIRST)
**Goal:** A working, real-time CLI executable to test the "Native + Dialogue/Footsteps Overlay" feel on live games immediately.
- Initialize Cargo project with clean dependencies (`windows`, `biquad`, `clap`, `anyhow`, `tracing`, `serde`, `toml`).
- Implement `device/health.rs`: detect DualSense USB playback endpoint, check if it is enabled and configured as 4 channels (Quadraphonic), and print actionable diagnostics if not.
- Implement `audio/capture.rs`: WASAPI `PROCESS_LOOPBACK` capturing audio from a target `--process <name.exe>` or `--pid <PID>` (with automatic resampling to 48kHz if needed).
- Implement `audio/dsp.rs`: 20Hz HPF -> configurable LPF (default 180Hz) -> Dynamics Compressor (default tuned to bring out subtle footsteps/dialogue) -> Gain (default 0.35 for overlay, up to 2.0) -> `tanh` soft limiter.
- Implement `audio/output.rs`: low-latency ring buffer feeding DualSense 4-ch Shared Mode endpoint (Ch1/2 = `0.0`, Ch3/4 = DSP L/R).
- Implement CLI in `main.rs` supporting:
  `dswire.exe --process tlou-ii.exe --gain 0.4 --lpf 180 --compress 0.6`
  plus a `--list-devices` flag and graceful `Ctrl+C` shutdown.
- **Definition of Done for Phase 1:**
  - `cargo build --release` succeeds with zero errors.
  - Provide exact command examples to test on a running game.
  - **STOP here and wait for user real-world hardware testing before starting Phase 2.**

### Phase 2: USB HID Triggers, Auto-Detection & DSX UDP Compatibility (DO NOT START YET)
- Foreground window/process monitor auto-loading `profiles/<exe>.toml`.
- Direct USB HID output reports for DualSense adaptive triggers (`Off`, `Continuous`, `Section/Weapon`, `Vibration`) and LED bar.
- Lightweight UDP `6969` listener compatible with DSX community mod packets.

### Phase 3: Unadapted Games — XInput Rumble Gate & Auto-Profiler (DO NOT START YET)
- 30-second background `rustfft` acoustic analyzer (transient crest factor + low-frequency variance) that classifies an unknown game (Shooter/Action, Racing/Engine, Narrative/RPG) and writes `profiles/<exe>.toml` automatically.
- XInput rumble gate: modulate audio-to-haptics gain using intercepted traditional Xbox rumble so BGM/cutscenes stay quiet in unadapted games.

### Phase 4: Minimalist GUI & Community Profile Sync (DO NOT START YET)
- Single-binary `eframe/egui` UI with live Ch3/4 VU meters, 3 core sliders (Intensity, Detail Boost, Noise Gate), tray icon, and GitHub raw `index.json` profile pull/export.