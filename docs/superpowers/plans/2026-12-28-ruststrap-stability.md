# Ruststrap Stability Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix quit and toast failures, retain only reversible measured optimizations, and verify existing UI/config work.

**Architecture:** Keep process-lifecycle decisions in a small pure UI helper with unit coverage. Keep toast dispatch/error reporting in watcher pipeline. Reuse existing config, optimizer, hardware, and UI structures; no new crates.

**Tech Stack:** Rust 2024, eframe/egui, Windows APIs, serde TOML.

**Spec:** User request, 2026-12-28.

## Global Constraints

- Never read `src/ui.rs` or `src/i18n.rs` whole; use targeted ranges only.
- Do not change `opencode.json`.
- No new crates unless strictly required.
- Keep Windows changes reversible; never disable TCP auto-tuning or use Realtime priority.
- Config fields use serde defaults and atomic `Config::save`.

## Review Focus

- Quit command followed by next-frame close request must exit, never hide to tray.
- UI and CLI toast test must log actionable Windows notification failures.
- Power-plan changes must retain previous GUID for watcher rollback.
- Legacy config must load with defaults and round-trip new UI fields.
- Hidden tray window must not schedule idle repaint loops.

---

### Task 1: Quit lifecycle

**Files:**
- Modify: `src/ui.rs`
- Test: `src/ui.rs`

- [ ] Add failing pure-state unit test for a started quit with `close_to_tray=true`.
- [ ] Run `cargo test quit` and confirm missing/wrong state behavior.
- [ ] Gate quit signal consumption and close-to-tray interception on `quit_started`.
- [ ] Run targeted test.

### Task 2: Toast dispatch

**Files:**
- Modify: `src/watcher.rs`, `src/main.rs`, `src/ui.rs`
- Test: `src/watcher.rs`

- [ ] Trace AUMID registration and dispatch result.
- [ ] Add failing test for notification-blocked diagnostic classification.
- [ ] Make dispatch registration/status explicit; preserve watcher log output.
- [ ] Run targeted tests and CLI smoke test.

### Task 3: Safe optimization/config audit

**Files:**
- Inspect: `src/optimizer.rs`, `src/flags.rs`, `src/network.rs`, `src/hardware.rs`, `src/config.rs`

- [ ] Confirm existing behavior is reversible, guarded, and non-placebo.
- [ ] Add only a small verified gap if found, with test.
- [ ] Run config round-trip tests.

### Task 4: UI and release verification

**Files:**
- Inspect: targeted sections of `src/ui.rs`, `src/i18n.rs`

- [ ] Confirm existing persisted UI customization controls use config defaults and minimal repaint behavior.
- [ ] Create differential review report for Win32/registry/file/optimizer diff.
- [ ] Run `cargo fmt --check`, `cargo check`, `cargo test`, `cargo build --release`, and `target\release\ruststrap.exe --test-toast`.
