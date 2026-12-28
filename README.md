<p align="center">
  <img src="assets/icon.png" width="88" alt="ruststrap icon" />
</p>

# ruststrap

A fast, lightweight, low-memory Windows Roblox bootstrapper written in Rust with a dual-mode architecture: headless protocol launcher for `roblox-player:` URIs and a minimalist Industrial / Swiss Utility `egui` interface.

## Modes & CLI Flags

| Command | Behavior |
|---|---|
| `ruststrap.exe` or `--ui` | Opens the compact `egui` control panel (Launch, Client & Flags, Network, Mods). |
| `ruststrap.exe "roblox-player:..."` | Headless mode: applies tweaks/flags/mods, launches `RobloxPlayerBeta.exe`, sets priority, exits immediately. |
| `--dry-run` | Logs every bootstrapper action without modifying files, registry, or launching Roblox. |
| `--register` | Binds `HKCU\Software\Classes\roblox-player\shell\open\command` to `ruststrap.exe`. |
| `--unregister` | Removes the `HKCU\Software\Classes\roblox-player` handler key. |
| `--verify-flags` | Scans the newest `.log` in `%LocalAppData%\Roblox\logs` and reports accepted vs. rejected configured FastFlags. |

## Modules

- `src/config.rs` — Reads and atomically saves `config.toml` (GPU, FSO, priority `Normal`/`AboveNormal`/`High`, FPS cap, mods, flags).
- `src/roblox.rs` — Finds the newest `RobloxPlayerBeta.exe` under `%LocalAppData%\Roblox\Versions` (skipping folders containing `RobloxStudioBeta.exe`), manages URI registration, and forwards launch args.
- `src/flags.rs` — Strict allowlist (`DFIntCSGLevelOfDetailSwitchingDistance*`, `FIntGrassMovementReducedMotionFactor`) with optional `allowlist.json` override (JSON string array), `check_flag` (`Allowed`/`Blocked`/`Invalid`), atomic `ClientAppSettings.json` writes, and Roblox log verification.
- `src/mods.rs` — Recursively mirrors `./mods` into the active Roblox version directory (skipping up-to-date files).
- `src/optimizer.rs` — Sets `GpuPreference=2;`, disables Fullscreen Optimizations (preserving existing `AppCompatFlags\Layers`), sets process priority (never `Realtime`), and updates `FramerateCap` in `%LocalAppData%\Roblox\GlobalBasicSettings_13.xml`.
- `src/network.rs` — Background read-only probes (DNS lookup, 5-sample TCP latency/jitter to `www.roblox.com:443` and `assetgame.roblox.com:443`, active adapter/link speed, TCP auto-tuning/RSS, Firewall rule) plus opt-in actions with DNS backup/revert (UAC prompted only on click).
- `src/ui.rs` — Matte `#0E0E10` Industrial / Swiss Utility `egui` UI with `modern-egui` + `egui-phosphor`.

## Build & Test

```powershell
cargo check
cargo test
cargo build --release
```

## Notes

- Running `cargo check` inside restricted environments may require loading MSVC `vcvars64.bat`.
- `network.rs` never disables TCP auto-tuning; it only warns and offers to restore `normal` if currently disabled.
- Optional `allowlist.json` placed next to `config.toml` (or cwd) overrides the built-in FastFlag allowlist.
