# Ly-notch

A minimal, native Dynamic Island for Windows—built with **Rust**, **Win32**, and **Direct2D / DirectComposition** for smooth spring physics and Linux-bar efficiency.

![Rust](https://img.shields.io/badge/Rust-Edition_2024-000000?style=flat&logo=rust)
![Platform](https://img.shields.io/badge/Platform-Windows_10_%2F_11-0078D6?style=flat&logo=windows)
![Renderer](https://img.shields.io/badge/Renderer-Direct2D_%2B_DirectComposition-18181B?style=flat)
![License](https://img.shields.io/badge/License-MIT-38BDF8?style=flat)

---

## Why Ly-notch?

Most desktop notch utilities bundle Electron or WebView2, keeping a browser engine resident in memory for a small overlay. **Ly-notch** talks directly to the Windows graphics and event layers around four strict engineering rules:

* **Strictly Event-Driven:** The main thread blocks on `GetMessageW` / `MsgWaitForMultipleObjects` and reacts to native OS callbacks (COM, WinRT, `SetWinEventHook`, `ReadDirectoryChangesW`, Overlapped Named Pipes)—avoiding background polling loops under 1 second.
* **On-Demand Rendering (0 FPS Idle):** Renders at monitor refresh rate via DXGI/DirectComposition only while a spring animation or active audio visualizer is running. Once motion settles within epsilon, rendering halts to target ~0% idle CPU and under 15 MB working set RAM.
* **True Spring Physics:** Width, height, corner radius, and opacity are driven by a second-order mass-spring-damper solver using semi-implicit Euler integration, allowing fluid mid-motion reversals instead of fixed-duration easing curves.
* **Surgical Click-Through & Fullscreen Hide:** Pairs `WS_EX_NOREDIRECTIONBITMAP` with `RegisterRawInputDevices` (`RIDEV_INPUTSINK`) and a rounded-rectangle Signed Distance Function (SDF) to toggle `WS_EX_TRANSPARENT` at the exact pixel curve—so clicks outside the pill pass cleanly to browser tabs underneath. Automatically hides and suspends rendering when fullscreen games or videos take focus.

---

## Features

### Power-User Extensibility
* **Waybar-Style Declarative Config (`config.toml`):** Tune spring stiffness, damping, theme tokens, corner radii, and enabled modules from a single file with live hot-reload. Modules turned off in config do not initialize their Windows hooks.
* **Universal Live Activities IPC (`\\.\pipe\ly-notch-ipc`):** Push live progress bars, build states, downloads, Git hooks, Docker jobs, or AI coding agent updates into the notch from any CLI or script via newline-delimited JSON.
* **Zero-Recompile Script Modules:** Drop a Python, PowerShell, or shell command into `config.toml` that prints single-line JSON to `stdout` (`stream` or `interval >= 1000ms` mode) to render custom pills.

### Native Windows Modules
* **Media & Audio Visualizer:** Windows SMTC integration (track info, album art, playback controls) paired with WASAPI loopback that attaches only while audio is actively playing.
* **Minimal System OSDs:** Compact morphing pills for volume/mute (CoreAudio COM), display brightness, Caps Lock, and battery status.
* **Privacy Indicator Dots:** Subtle green (camera) and orange (microphone) indicators triggered on active sensor sessions.
* **Temporary File Shelf:** Native OLE drag-and-drop shelf holding file references in memory (without duplicating files on disk) across window switches.
* **Focus Timer:** Compact live countdown visible in idle pill state.
* **Interactive Notification Pills:** Optional `UserNotificationListener` bridge (for MSIX / sparse-packaged builds).

---

## Architecture

Data flows strictly in one direction so OS plumbing, application state, and GPU rendering remain cleanly decoupled:

```text
platform/* ──▶ PlatformEvent ──▶ core::state ──▶ UiSnapshot ──▶ ui::renderer
```

```text
Ly-notch/
├── SPEC.md                 # Hard constraints, IPC contracts & milestones
├── Cargo.toml
├── config.example.toml     # Sample declarative configuration
└── src/
    ├── main.rs             # Entry point & event-loop bootstrap
    ├── core/               # Pure Rust (zero Win32/Direct2D imports; unit-testable)
    │   ├── config.rs       # TOML schema & hot-reload module diffing
    │   ├── state.rs        # Pill state machine (Idle, Compact, Expanded, Hidden)
    │   ├── events.rs       # Typed PlatformEvent & UiCommand definitions
    │   └── activities.rs   # Priority queue & TTL manager for Live Activities
    ├── platform/           # All Win32, COM, WinRT & OS I/O isolated here
    │   ├── window.rs       # Borderless HWND, GetMessageW loop, DPI, SDF click-through
    │   ├── tray.rs         # System tray icon & context menu
    │   ├── fullscreen.rs   # SetWinEventHook + SHQueryUserNotificationState
    │   ├── watcher.rs      # ReadDirectoryChangesW config hot-reload
    │   ├── ipc.rs          # Overlapped Named Pipe server (\\.\pipe\ly-notch-ipc)
    │   ├── scripts.rs      # Zero-recompile external script runner
    │   ├── smtc.rs         # SMTC media controls + on-demand WASAPI loopback
    │   ├── audio_osd.rs    # CoreAudio volume/mute, brightness, battery, Caps Lock
    │   ├── privacy.rs      # Active mic/camera session hooks
    │   └── drop_shelf.rs   # OLE IDropTarget zero-copy file shelf
    └── ui/                 # Pure physics & GPU rendering (zero WinRT/IPC imports)
        ├── spring.rs       # 2nd-order mass-spring-damper integrator
        ├── geometry.rs     # Rounded-rect SDF & morphing geometry math
        ├── renderer.rs     # D3D11 + Direct2D 1.1 + DirectComposition pipeline
        └── widgets/        # Module renderers (media, live activity, OSD, shelf, timer)
```

---

## Getting Started

### Prerequisites
* Windows 10 (1903+) or Windows 11
* [Rust](https://rustup.rs/) (stable toolchain) with the MSVC target (`x86_64-pc-windows-msvc`)
* Visual Studio Build Tools with the **Desktop development with C++** workload (Windows 10/11 SDK)

### Build & Run

```powershell
git clone https://github.com/zei-abhi-test/Ly-notch.git
cd Ly-notch

# Copy the starter configuration
New-Item -ItemType Directory -Force "$env:APPDATA\ly-notch"
Copy-Item config.example.toml "$env:APPDATA\ly-notch\config.toml"

# Build and run in release mode
cargo run --release
```

Run unit tests for the pure-Rust core, spring solver, and SDF geometry:

```powershell
cargo test
```

---

## Configuration

Edit `%APPDATA%\ly-notch\config.toml`. Changes hot-reload automatically via `ReadDirectoryChangesW` without restarting:

```toml
[general]
monitor = "primary"          # "primary" | monitor index
hide_in_fullscreen = true
top_margin = 0
titlebar_dodge = true

[physics]
stiffness = 380.0            # Higher = snappier response
damping = 28.0               # Lower = more spring overshoot
mass = 1.0

[theme]
background = "#09090B"
surface = "#18181B"
text = "#FAFAFA"
accent = "#38BDF8"
corner_radius_idle = 16.0
corner_radius_expanded = 28.0

[modules]
media = true
visualizer = true
system_osd = true
privacy_dots = true
notifications = false
file_shelf = true
timer = true
ipc = true

[[script_modules]]
id = "git-status"
command = "python"
args = ["C:/scripts/git_pill.py"]
mode = "interval"            # "stream" (event-driven stdout) | "interval" (>= 1000ms)
interval_ms = 5000
```

---

## Live Activities IPC API

Any local tool, shell script, or agent can push newline-delimited JSON to `\\.\pipe\ly-notch-ipc`:

```json
{
  "id": "cargo-build",
  "app": "Cargo",
  "title": "Compiling Ly-notch",
  "subtitle": "14/20 crates",
  "status": "running",
  "progress": 0.70,
  "accent": "#38BDF8",
  "ttl_ms": 15000
}
```

* **`status` values:** `"running"`, `"needs_attention"`, `"success"`, `"error"`, `"dismiss"`
* Sending `"status": "dismiss"` with the matching `"id"` collapses and removes the activity immediately.

### Python Example

```python
import json

payload = {
    "id": "deploy-job",
    "app": "CLI",
    "title": "Deploying build",
    "subtitle": "Uploading artifacts",
    "status": "running",
    "progress": 0.65,
    "ttl_ms": 10000,
}

with open(r"\\.\pipe\ly-notch-ipc", "w", encoding="utf-8") as pipe:
    pipe.write(json.dumps(payload) + "\n")
```

### Script Module Output Format

External commands configured under `[[script_modules]]` print single-line JSON to `stdout`:

```json
{"icon": "branch", "text": "main *2", "progress": 0.7, "urgent": false}
```

---

## Roadmap

- [ ] **Milestone 1:** Always-on-top borderless DirectComposition shell, SDF cross-process click-through, spring hover morphing, system tray
- [ ] **Milestone 2:** Fullscreen app auto-hide, Per-Monitor DPI v2 scaling, `config.toml` hot-reload
- [ ] **Milestone 3:** SMTC media module, on-demand WASAPI visualizer, CoreAudio volume OSD, mic/camera privacy dots
- [ ] **Milestone 4:** Overlapped Named Pipe Live Activities API & zero-recompile script modules
- [ ] **Milestone 5:** Focus timer, OLE zero-copy file shelf, system OSDs, optional MSIX notification bridge

---

## License

MIT © [Abhishek B K]
