# Differential Review Report

## Executive Summary

| Severity | Count |
|---|---:|
| Critical | 0 |
| High | 0 |
| Medium | 1 fixed |
| Low | 0 |

**Overall risk:** Medium.  
**Recommendation:** Conditional approval after final Windows manual checks.

Reviewed Win32 registry/file/process/network paths, toast dispatch, and optimizer changes. No auth, crypto, or remote code execution surface added. One unsafe DNS rollback condition found and fixed: unreadable DNS state no longer defaults to DHCP.

## What Changed

Baseline: `7b43f12` (`Add onboarding UI, dark/light mode, and Player log filter`).

| Area | Risk | Review result |
|---|---|---|
| `src/optimizer.rs` | High | Registry writes scoped to HKCU; FSO override removes only owned token; FPS XML writes atomically and creates backup; process priority excludes Realtime. |
| `src/hardware.rs` | Medium | X3D dual-CCD guard forces Balanced, preventing core-parking regression. |
| `src/network.rs` | High | DNS save/revert requires explicit button and UAC. Fixed unreadable backup path to abort before mutation. TCP auto-tuning is restore-only. |
| `src/watcher.rs` | Medium | Toast AUMID registers on demand; PowerShell fallback retained; error exposes actionable Windows notification steps. |
| `src/main.rs` | Medium | GUI mutex guard drops after `run_gui` returns; CLI toast writes watcher status. |
| `src/ui.rs` | Low | Quit path no longer reconsumes quit signal after shutdown starts; close-to-tray is gated on `quit_started`. |

## Finding

### Medium: DNS write could proceed after unreadable backup

**File:** `src/network.rs:343-364`  
**Blast radius:** `set_dns_preset` has 3 references, low.  
**Status:** Fixed and covered by `rejects_unreadable_dns_backup_instead_of_assuming_dhcp`.

Old behavior swallowed PowerShell/JSON errors and saved a synthetic DHCP backup. A later revert could have changed a static-DNS adapter to DHCP. `ensure_dns_backup` now returns an error before `netsh` mutates DNS unless actual state parses.

## Test Coverage

| Behavior | Coverage |
|---|---|
| Quit vs close-to-tray | `started_quit_never_hides_to_tray_on_close_request` |
| Toast target priority | `toast_targets_use_ruststrap_when_aum_id_registration_succeeds` |
| Toast block guidance | `toast_error_tells_user_how_to_unblock_notifications` |
| UI config legacy/default/round-trip | config unit tests, including `ui_preferences_roundtrip_with_scale_clamp` |
| FSO token removal | `strips_fullscreen_optimization_flag_preserving_others` |
| FPS XML write/backup | `fps_cap_writes_presets_and_preserves_surrounding_xml` |
| X3D power plan guard | `x3d_power_plan_guard_blocks_high_and_ultimate` |
| DNS parse fail safety | `rejects_unreadable_dns_backup_instead_of_assuming_dhcp` |

## Blast Radius

| Function | References | Risk |
|---|---:|---|
| `show_test_toast` | 3 | Medium |
| `show_toast` | 4 | Medium |
| `apply_prelaunch_optimizations` | 3 | High |
| `maybe_switch_power_plan` | 3 | High |
| `set_active_power_plan` | 4 | High |
| `set_dns_preset` | 3 | High |
| `revert_dns` | 2 | High |

All reviewed high-risk changes have low caller counts.

## Historical Context

Baseline commit `9012bca` introduced optimizer registry/XML flow. No removed authorization or security-validation code found. `src/watcher.rs`, `src/hardware.rs`, `src/network.rs`, and `src/cleaner.rs` are untracked worktree files, so prior Git history is unavailable; review covered current code and direct callers only.

## Remaining Manual Checks

1. Click **Quit** with close-to-tray enabled. Confirm `ruststrap.exe` disappears from Task Manager within several seconds.
2. Run `target\release\ruststrap.exe --test-toast`; inspect `%LocalAppData%\ruststrap\watcher.log` and `watcher_status.json`.
3. Block notifications or enable Focus assist. Confirm UI reports Windows Settings notification/Focus assist instructions.
4. Change DNS only on a disposable/test adapter, then use Reset DNS; confirm original static/DHCP state returns.

## Methodology

Focused review of relevant Win32, registry, file, subprocess, and UI state flows. Used diff inspection, Git blame where tracked, direct caller counts, and unit-test mapping. No external dependency source audit or physical Windows interaction performed.
