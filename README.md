<p align="center">
  <img src="assets/icon.png" width="88" alt="ruststrap icon" />
</p>

# ruststrap

A fast, lightweight, low-memory Windows Roblox bootstrapper written in Rust. Core logic is UI-agnostic; the native desktop UI is built with **Slint** (winit + FemtoVG OpenGL, no WebView). **UI powered by Slint.**

## Modes & CLI Flags

| Command | Behavior |
|---|---|
| `ruststrap.exe`, `--ui`, or `--ui --minimized` | Opens the native Slint control panel (Home, Performance, Network, Storage, Settings) or starts hidden in the tray. |
| `ruststrap.exe "roblox-player:..."` | Headless launcher: applies allowlisted flags, transactional mods/font swaps, optimizer settings, launches `RobloxPlayerBeta.exe`, sets priority, and starts the watcher when needed. |
| `--dry-run` | Logs planned actions without modifying files, registry, or launching Roblox. |
| `--studio` | Launches Roblox Studio without applying Player FastFlags, mods, optimizer, power plan, watcher, or ledger. |
| `--rejoin <placeId>` | Validates a positive place ID and opens `roblox://experiences/start?placeId=...`. |
| `--register` / `--unregister` | Binds or removes the `roblox-player:` protocol handler. |
| `--verify-flags` | Scans the newest local Roblox log for accepted vs rejected FastFlags. |
| `--watch --pid <pid>` | Internal watcher subprocess for region popup, history, power-plan revert, and opt-in Discord RPC. |

## v0.3.0 Highlights

- **Slint UI:** Dark/Light/AMOLED, six accents, densities, UI scale, crisp borders, Reduce animations, settings descriptions with Impact and safety badges, animated rail/toggles/pulse.
- **Profiles & presets:** Built-in Reset to Default, Balanced, Competitive, Visual, Battery Saver plus named custom profiles with validated JSON import/export.
- **FastFlag Studio:** strict allowlist-only edits, descriptions, preview diff, timestamped history, one-click rollback, log verification, JSON import/export.
- **Mods & fonts:** per-mod enable/disable, conflict detection, atomic sync, backups/restore, rollback on disable; font pack swap restricted to existing Roblox font files.
- **Safe XML vault:** edits MasterVolume, FramerateCap, GraphicsQualityLevel, Fullscreen with exact diff preview, `.bak` protection, and refusal while Roblox runs.
- **Cache cleaner:** per-folder sizes for logs, HTTP cache, textures, temp, downloads, storage, and superseded versions; dry-run and selected-path safety.
- **Server tools:** read-only region monitor/toast/badge, public server picker with players and ping/FPS when available, one-click `gameInstanceId` join, and honest “Hop if wrong region” (no forced region lock).
- **Real tuning:** per-app high-performance GPU, AboveNormal/High priority (never Realtime), FSO toggle, read-only Game Mode status, reversible power plan, DNS benchmark with backup guard, read-only background impact list.
- **Utilities:** reset wizard, redacted diagnostics export, manual GitHub release check, Start with Windows, desktop/Start Menu shortcuts (including `--rejoin` shortcuts), opt-in Discord Rich Presence (when built with `RUSTSTRAP_DISCORD_CLIENT_ID`), session history stats/search/CSV/JSON export.

## Safety Notes

- Never disables TCP auto-tuning; never uses `Realtime` priority; no RAM-clearing loops or sketchy registry “FPS boosters”.
- FastFlags are always validated against the strict allowlist. Optional `allowlist.json` next to `config.toml` follows the existing explicit override behavior.
- Ruststrap's DNS rollback aborts if original DNS cannot be read/parsed; reset-wizard rollback skips legacy or externally changed DNS backups.
- No telemetry. Network features are opt-in or explicit-click only.

## Build & Test

```powershell
cargo check
cargo test --no-fail-fast
cargo build --release
```

See `docs/performance/v0.3.0-slint-benchmark.md`, `docs/adr/0001-slint-windows-backend.md`, `THIRD_PARTY_NOTICES.md`, and `docs/release/v0.3.0-checklist.md`.
