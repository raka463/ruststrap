# ADR 0001: Slint Windows Backend and Licensing

## Status
Accepted for v0.3.0 (Phase 2 cutover).

## Decision
- Use **Slint `~1.19.1`** for the native UI, compiled from modular `.slint` files by `slint-build`.
- On Windows use Slint's **`backend-winit`** with the **`renderer-femtovg`** OpenGL renderer.
- Runtime features are selected with `default-features = false`:
  - enabled: `compat-1-2`, `std`, `backend-winit`, `renderer-femtovg`, `accessibility`, `unstable-winit-030`
  - intentionally not enabled: `renderer-software`, `renderer-skia`, `renderer-vello`, `backend-qt`, Slint's `system-tray`, and WebView/Chromium runtimes.
- Keep `tray-icon` for the system tray and `winrt-toast-reborn` for Windows toasts. Slint only renders the window; tray/quit lifecycle stays in Rust.
- Embed `assets/icon.ico` with `build.rs` + `winres`; decode `assets/icon.png` once through Slint's PNG decoder, assign it to `Window.icon`, and reuse the same RGBA pixels for `tray_icon::Icon`.

## Why this backend
- **No WebView2/Chromium**: startup and idle memory stay low, and no web runtime or Node toolchain is shipped.
- **FemtoVG/OpenGL over software**: the software renderer lacks some path/rotation/scaling and CJK text coverage needed by ruststrap's translated UI. FemtoVG works with the Windows OpenGL driver stack and supports the vector shapes and transitions used by the UI.
- **No Skia**: Skia's build and disk footprint are much larger and unnecessary for this UI.
- **No Qt**: avoids shipping/locating Qt DLLs.
- **No Slint system-tray**: keeps the already-tested `tray-icon` + `winrt-toast-reborn` behavior and avoids two competing tray implementations.

## Startup verification (Windows)
- Built and launched on Windows with the `target\debug\ruststrap.exe` build using only `winit` + `femtovg`.
- Renderer/feature inspection confirms `renderer-software`, `renderer-skia`, `renderer-vello`, `backend-qt`, and Slint `system-tray` are not compiled.
- A software fallback is **not** compiled or selected. If OpenGL initialization fails, Slint returns a `PlatformError` and `run_gui` reports it instead of silently falling back. No fallback was needed in the test environment.

## Licensing and attribution
- ruststrap itself remains MIT-licensed.
- Slint 1.19.1 is offered under `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0`.
- This project uses the **Slint Royalty-free 2.0** option (or the then-current royalty-free terms) and provides the required **“Powered by Slint” / UI toolkit credit** in `THIRD_PARTY_NOTICES.md`, README, and the app sidebar. No GPL-3.0-only distribution of the combined work is intended.
- Before shipping binaries, the maintainer must re-check the current Slint Royalty-free terms (including attribution wording) and retain the upstream Slint copyright/license files in the source distribution. If royalty-free terms are unsuitable, the fallback is GPL-3.0-only compliance rather than silently mixing licenses.
