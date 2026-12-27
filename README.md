# ruststrap

A fast, lightweight, low-memory Windows Roblox bootstrapper written in Rust, inspired by Bloxstrap.

`ruststrap` applies allowlisted geometry LOD FastFlags, mirrors local asset mods, configures Windows graphics/process optimizations, launches the latest `RobloxPlayerBeta.exe` with forwarded `roblox-player:` protocol arguments, and exits immediately so it consumes zero memory while you play.

## Features

- **Minimal dependencies**: `serde`, `toml`, `serde_json`, and `windows` (minimal `Win32_Foundation`, `Win32_Security`, `Win32_System_Registry`, and `Win32_System_Threading` features).
- **Allowlisted FastFlags** (`src/flags.rs`): Writes only allowlisted geometry LOD switching distance flags to `<version>\ClientSettings\ClientAppSettings.json` atomically:
  - `DFIntCSGLevelOfDetailSwitchingDistance`
  - `DFIntCSGLevelOfDetailSwitchingDistanceL12`
  - `DFIntCSGLevelOfDetailSwitchingDistanceL23`
  - `DFIntCSGLevelOfDetailSwitchingDistanceL34`
- **Mod Mirroring** (`src/mods.rs`): Recursively mirrors files from `./mods` into the active Roblox version folder, skipping files that are already up to date.
- **System Optimizer** (`src/optimizer.rs`):
  - Sets `GpuPreference=2;` in `HKCU\Software\Microsoft\DirectX\UserGpuPreferences` (High Performance GPU).
  - Disables Fullscreen Optimizations via `HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers` (preserving existing flags).
  - Sets spawned `RobloxPlayerBeta.exe` process priority to `Normal`, `AboveNormal`, or `High`.
  - Updates `FramerateCap` in `%LocalAppData%\Roblox\GlobalBasicSettings_13.xml`.
- **Protocol Forwarding** (`src/roblox.rs`): Locates the newest `RobloxPlayerBeta.exe` in `%LocalAppData%\Roblox\Versions` by modification timestamp and forwards `roblox-player:` CLI arguments.

## Project Structure

```text
ruststrap/
├── Cargo.toml
├── config.toml
├── src/
│   ├── main.rs        # Bootstrapper entrypoint
│   ├── config.rs      # config.toml loading and defaults
│   ├── roblox.rs      # Roblox version discovery and process launch
│   ├── flags.rs       # Allowlisted ClientAppSettings.json writer
│   ├── mods.rs        # Recursive ./mods mirroring
│   └── optimizer.rs   # Registry, priority, and XML FPS cap optimizations
└── mods/              # Optional user asset overrides (ignored by git)
```

## Configuration

Place `config.toml` next to `ruststrap.exe` (or in the current working directory):

```toml
[mods]
enabled = true
dir = "mods"

[optimizer]
high_performance_gpu = true
disable_fullscreen_optimizations = true
process_priority = "above_normal" # "normal" | "above_normal" | "high"
fps_cap = 240

[flags]
DFIntCSGLevelOfDetailSwitchingDistance = 250
DFIntCSGLevelOfDetailSwitchingDistanceL12 = 500
DFIntCSGLevelOfDetailSwitchingDistanceL23 = 750
DFIntCSGLevelOfDetailSwitchingDistanceL34 = 1000
```

Any flag key outside the geometry LOD allowlist is ignored with a warning.

## Building

```powershell
cargo check
cargo build --release
```

The release profile optimizes for small binary size and fast startup (`opt-level = "z"`, fat LTO, single codegen unit, `panic = "abort"`, stripped symbols).

## Usage

```powershell
.\target\release\ruststrap.exe "roblox-player:1+launchmode:play+..."
```

Or run without arguments to launch the Roblox desktop app directly.
