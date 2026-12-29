use crate::config::{OptimizerConfig, ProcessPriority};
use crate::roblox;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

const GPU_PREFS_SUBKEY: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
const APP_COMPAT_LAYERS_SUBKEY: &str =
    r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
const DISABLE_FSO_FLAG: &str = "DISABLEDXMAXIMIZEDWINDOWEDMODE";
const FRAMERATE_CAP_OPEN: &str = r#"<int name="FramerateCap">"#;
const FRAMERATE_CAP_CLOSE: &str = "</int>";

/// Report of pre-launch optimizations (applied or simulated in dry-run mode).
#[derive(Debug, Default)]
pub struct PrelaunchReport {
    pub actions: Vec<String>,
    pub warnings: Vec<String>,
}

/// Framerate cap preset chips offered in the Performance view.
pub const FPS_CAP_PRESETS: [u32; 5] = [60, 120, 144, 240, 999];

/// Value used by the "Uncapped" preset (Roblox treats 999 as no practical cap).
pub const FPS_CAP_UNCAPPED: u32 = 999;

/// Applies (or simulates when `dry_run` is true) registry and XML optimizations.
///
/// When `borderless_required` is true (server region popup enabled), Fullscreen
/// Optimizations are kept ON: `DISABLEDXMAXIMIZEDWINDOWEDMODE` is never written and
/// is stripped from the existing Roblox compatibility entry if present.
pub fn apply_prelaunch_optimizations(
    exe_path: &Path,
    cfg: &OptimizerConfig,
    borderless_required: bool,
    dry_run: bool,
) -> PrelaunchReport {
    let mut report = PrelaunchReport::default();

    if cfg.high_performance_gpu {
        if dry_run {
            report.actions.push(format!(
                "[dry-run] set GpuPreference=2; for {}",
                exe_path.display()
            ));
        } else {
            match set_gpu_preference(exe_path) {
                Ok(()) => report.actions.push("GPU preference set to high performance".into()),
                Err(e) => report.warnings.push(format!("GPU preference: {e}")),
            }
        }
    }

    if borderless_required {
        if dry_run {
            report.actions.push(format!(
                "[dry-run] keep Fullscreen Optimizations ON for {} (borderless mode)",
                exe_path.display()
            ));
        } else {
            match strip_fullscreen_optimization_override(exe_path) {
                Ok(true) => report
                    .actions
                    .push("borderless mode: removed Fullscreen Optimizations override".into()),
                Ok(false) => report
                    .actions
                    .push("borderless mode: Fullscreen Optimizations kept ON".into()),
                Err(e) => report
                    .warnings
                    .push(format!("borderless compatibility: {e}")),
            }
        }
    } else if cfg.disable_fullscreen_optimizations {
        if dry_run {
            report.actions.push(format!(
                "[dry-run] ensure {DISABLE_FSO_FLAG} in AppCompatFlags\\Layers for {}",
                exe_path.display()
            ));
        } else {
            match disable_fullscreen_optimizations(exe_path) {
                Ok(()) => report.actions.push("fullscreen optimizations disabled".into()),
                Err(e) => report.warnings.push(format!("Fullscreen optimizations: {e}")),
            }
        }
    }

    if let Some(fps_cap) = cfg.fps_cap {
        if dry_run {
            report.actions.push(format!(
                "[dry-run] set FramerateCap={fps_cap} in GlobalBasicSettings_13.xml"
            ));
        } else {
            match update_fps_cap(fps_cap) {
                Ok(true) => report.actions.push(format!("FramerateCap updated to {fps_cap}")),
                Ok(false) => report.actions.push(format!("FramerateCap unchanged ({fps_cap})")),
                Err(e) => report.warnings.push(format!("FPS cap: {e}")),
            }
        }
    }

    report
}

/// Sets `GpuPreference=2;` (High Performance GPU) for `exe_path` in
/// `HKCU\Software\Microsoft\DirectX\UserGpuPreferences`.
#[cfg(windows)]
pub fn set_gpu_preference(exe_path: &Path) -> Result<(), String> {
    let value_name = exe_path.to_string_lossy();
    reg_set_sz(GPU_PREFS_SUBKEY, Some(&value_name), "GpuPreference=2;")
}

#[cfg(not(windows))]
pub fn set_gpu_preference(_exe_path: &Path) -> Result<(), String> {
    Err("only supported on Windows".to_string())
}

/// Disables Fullscreen Optimizations for `exe_path` via
/// `HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers`,
/// preserving any existing compatibility flags.
#[cfg(windows)]
pub fn disable_fullscreen_optimizations(exe_path: &Path) -> Result<(), String> {
    let value_name = exe_path.to_string_lossy();
    let existing = reg_get_sz(APP_COMPAT_LAYERS_SUBKEY, Some(&value_name));
    let updated = merge_compat_layer(existing.as_deref());
    if existing.as_deref() == Some(updated.as_str()) {
        return Ok(());
    }
    reg_set_sz(APP_COMPAT_LAYERS_SUBKEY, Some(&value_name), &updated)
}

#[cfg(not(windows))]
pub fn disable_fullscreen_optimizations(_exe_path: &Path) -> Result<(), String> {
    Err("only supported on Windows".to_string())
}

/// Removes `DISABLEDXMAXIMIZEDWINDOWEDMODE` from an existing compat-layer string.
/// Returns `None` when nothing meaningful remains (the value should be deleted).
pub fn strip_disable_fso_flag(existing: &str) -> Option<String> {
    let trimmed = existing.trim();
    if trimmed.is_empty() {
        return None;
    }
    let kept: Vec<&str> = trimmed
        .split_whitespace()
        .filter(|tok| !tok.eq_ignore_ascii_case(DISABLE_FSO_FLAG))
        .collect();
    let has_tilde = kept.iter().any(|tok| *tok == "~");
    if kept.is_empty() || (has_tilde && kept.len() == 1) {
        return None;
    }
    if has_tilde {
        Some(kept.join(" "))
    } else {
        Some(format!("~ {}", kept.join(" ")))
    }
}

/// Strips the Fullscreen Optimizations override for `exe_path`, preserving other flags.
/// Returns `Ok(true)` when the registry value was changed or removed.
#[cfg(windows)]
pub fn strip_fullscreen_optimization_override(exe_path: &Path) -> Result<bool, String> {
    let value_name = exe_path.to_string_lossy();
    let Some(existing) = reg_get_sz(APP_COMPAT_LAYERS_SUBKEY, Some(&value_name)) else {
        return Ok(false);
    };
    match strip_disable_fso_flag(&existing) {
        Some(updated) if updated == existing.trim() => Ok(false),
        Some(updated) => {
            reg_set_sz(APP_COMPAT_LAYERS_SUBKEY, Some(&value_name), &updated)?;
            Ok(true)
        }
        None => {
            reg_delete_value(APP_COMPAT_LAYERS_SUBKEY, Some(&value_name))?;
            Ok(true)
        }
    }
}

#[cfg(not(windows))]
pub fn strip_fullscreen_optimization_override(_exe_path: &Path) -> Result<bool, String> {
    Err("only supported on Windows".to_string())
}

/// Sets the priority class of the spawned Roblox process.
/// Never supports `Realtime` priority.
#[cfg(windows)]
pub fn set_process_priority(pid: u32, priority: ProcessPriority) -> Result<(), String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, OpenProcess,
        PROCESS_SET_INFORMATION, SetPriorityClass,
    };

    let class = match priority {
        ProcessPriority::Normal => NORMAL_PRIORITY_CLASS,
        ProcessPriority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
        ProcessPriority::High => HIGH_PRIORITY_CLASS,
    };

    unsafe {
        let handle = OpenProcess(PROCESS_SET_INFORMATION, false, pid)
            .map_err(|e| format!("OpenProcess({pid}) failed: {e}"))?;
        let res = SetPriorityClass(handle, class)
            .map_err(|e| format!("SetPriorityClass({pid}) failed: {e}"));
        let _ = CloseHandle(handle);
        res
    }
}

#[cfg(not(windows))]
pub fn set_process_priority(_pid: u32, _priority: ProcessPriority) -> Result<(), String> {
    Err("only supported on Windows".to_string())
}

/// Applies an explicit process affinity bitmask (used for opt-in Intel hybrid P-core affinity).
#[cfg(windows)]
pub fn set_process_affinity_mask(pid: u32, mask: usize) -> Result<(), String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SET_INFORMATION, SetProcessAffinityMask,
    };

    if mask == 0 {
        return Err("affinity mask cannot be zero".to_string());
    }
    unsafe {
        let handle = OpenProcess(PROCESS_SET_INFORMATION, false, pid)
            .map_err(|e| format!("OpenProcess({pid}) failed: {e}"))?;
        let res = SetProcessAffinityMask(handle, mask)
            .map_err(|e| format!("SetProcessAffinityMask({pid}) failed: {e}"));
        let _ = CloseHandle(handle);
        res
    }
}

#[cfg(not(windows))]
pub fn set_process_affinity_mask(_pid: u32, _mask: usize) -> Result<(), String> {
    Err("only supported on Windows".to_string())
}

/// Returns the currently active Windows power scheme GUID via `powercfg /getactivescheme`.
#[cfg(windows)]
pub fn get_active_power_plan_guid() -> Option<String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let out = Command::new("powercfg")
        .arg("/getactivescheme")
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    // Format: "Power Scheme GUID: xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx  (Balanced)"
    for token in text.split_whitespace() {
        if token.len() == 36 && token.chars().filter(|c| *c == '-').count() == 4 {
            return Some(token.to_ascii_lowercase());
        }
    }
    None
}

#[cfg(not(windows))]
pub fn get_active_power_plan_guid() -> Option<String> {
    None
}

/// Switches the active Windows power scheme using `powercfg /setactive <guid>`.
#[cfg(windows)]
pub fn set_active_power_plan(guid: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let out = Command::new("powercfg")
        .args(["/setactive", guid])
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| format!("powercfg failed: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!("powercfg /setactive failed: {}", err.trim()))
    }
}

#[cfg(not(windows))]
pub fn set_active_power_plan(_guid: &str) -> Result<(), String> {
    Err("only supported on Windows".to_string())
}

/// Applies the requested temporary power plan if permitted by CPU guard rules.
/// Returns `Ok(Some(previous_guid))` when switched so the watcher can auto-revert on exit.
pub fn maybe_switch_power_plan(
    cpu: crate::config::CpuProfile,
    requested: crate::config::PowerPlanMode,
    dry_run: bool,
) -> (Option<String>, Option<String>) {
    let (allowed, guard_note) = crate::hardware::resolve_allowed_power_plan(cpu, requested);
    let Some(target_guid) = allowed.guid() else {
        return (None, guard_note.map(str::to_string));
    };

    let prev = get_active_power_plan_guid();
    if prev.as_deref() == Some(target_guid) {
        return (None, Some(format!("power plan already {}", allowed.as_label())));
    }

    if dry_run {
        return (
            prev,
            Some(format!(
                "[dry-run] switch power plan to {} (auto-revert on exit)",
                allowed.as_label()
            )),
        );
    }

    match set_active_power_plan(target_guid) {
        Ok(()) => (
            prev,
            Some(format!(
                "power plan switched to {} (auto-revert on exit)",
                allowed.as_label()
            )),
        ),
        Err(e) => (None, Some(format!("power plan skipped: {e}"))),
    }
}

/// Updates `<int name="FramerateCap">...</int>` in `%LocalAppData%\Roblox\GlobalBasicSettings_13.xml`.
///
/// Returns `Ok(true)` if the file was modified, or `Ok(false)` if missing or already up to date.
pub fn update_fps_cap(fps_cap: u32) -> Result<bool, String> {
    let xml_path = roblox::roblox_root_dir()?.join("GlobalBasicSettings_13.xml");
    write_fps_cap(&xml_path, fps_cap, is_roblox_running())
}

/// Returns `true` while a `RobloxPlayerBeta.exe` process is running.
/// Roblox rewrites `GlobalBasicSettings_13.xml` on exit, so edits made while it runs are lost.
#[cfg(windows)]
pub fn is_roblox_running() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut running = false;
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                if name.eq_ignore_ascii_case("RobloxPlayerBeta.exe") {
                    running = true;
                    break;
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        running
    }
}

#[cfg(not(windows))]
pub fn is_roblox_running() -> bool {
    false
}

/// Writes the FPS cap to a specific `GlobalBasicSettings_13.xml`, refusing while Roblox
/// is running. Creates a `.bak` vault beside the file when none exists yet.
pub fn write_fps_cap(xml_path: &Path, fps_cap: u32, roblox_running: bool) -> Result<bool, String> {
    if roblox_running {
        return Err(
            "Roblox is running — close it before changing the FPS cap (Roblox overwrites the XML on exit)"
                .to_string(),
        );
    }
    if !xml_path.is_file() {
        return Ok(false);
    }

    let content = fs::read_to_string(xml_path)
        .map_err(|e| format!("failed to read '{}': {e}", xml_path.display()))?;
    let (updated, changed) = patch_framerate_cap_xml(&content, fps_cap)?;
    if !changed {
        return Ok(false);
    }

    let backup = xml_path.with_extension("xml.bak");
    if !backup.is_file() {
        let _ = fs::write(&backup, &content);
    }

    let tmp = xml_path.with_extension("xml.tmp");
    fs::write(&tmp, updated)
        .map_err(|e| format!("failed to write temp settings '{}': {e}", tmp.display()))?;
    if let Err(e) = fs::rename(&tmp, xml_path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed to replace '{}': {e}", xml_path.display()));
    }

    Ok(true)
}

fn merge_compat_layer(existing: Option<&str>) -> String {
    let Some(raw) = existing.map(str::trim).filter(|s| !s.is_empty()) else {
        return format!("~ {DISABLE_FSO_FLAG}");
    };

    if raw
        .split_whitespace()
        .any(|tok| tok.eq_ignore_ascii_case(DISABLE_FSO_FLAG))
    {
        return raw.to_string();
    }

    if raw.starts_with('~') {
        format!("{raw} {DISABLE_FSO_FLAG}")
    } else {
        format!("~ {raw} {DISABLE_FSO_FLAG}")
    }
}

pub(crate) fn patch_framerate_cap_xml(xml: &str, fps_cap: u32) -> Result<(String, bool), String> {
    let new_tag = format!("{FRAMERATE_CAP_OPEN}{fps_cap}{FRAMERATE_CAP_CLOSE}");

    if let Some(start) = xml.find(FRAMERATE_CAP_OPEN) {
        let value_start = start + FRAMERATE_CAP_OPEN.len();
        let rel_end = xml[value_start..]
            .find(FRAMERATE_CAP_CLOSE)
            .ok_or_else(|| "malformed FramerateCap tag in GlobalBasicSettings_13.xml".to_string())?;
        let end = value_start + rel_end;
        let current = xml[value_start..end].trim();
        if current == fps_cap.to_string() {
            return Ok((xml.to_string(), false));
        }

        let mut out = String::with_capacity(xml.len() + 8);
        out.push_str(&xml[..value_start]);
        out.push_str(&fps_cap.to_string());
        out.push_str(&xml[end..]);
        return Ok((out, true));
    }

    if let Some(close_props) = xml.find("</Properties>") {
        let newline = if xml.contains("\r\n") { "\r\n" } else { "\n" };
        let mut out = String::with_capacity(xml.len() + new_tag.len() + 16);
        out.push_str(&xml[..close_props]);
        out.push_str("\t\t\t");
        out.push_str(&new_tag);
        out.push_str(newline);
        out.push_str(&xml[close_props..]);
        return Ok((out, true));
    }

    Err("could not locate FramerateCap or </Properties> in GlobalBasicSettings_13.xml".to_string())
}

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Sets a `REG_SZ` value under `HKCU\<subkey>`. `value_name = None` targets the `(Default)` value.
#[cfg(windows)]
pub fn reg_set_sz(subkey: &str, value_name: Option<&str>, data: &str) -> Result<(), String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    use windows::core::PCWSTR;

    let subkey_w = to_wide_null(subkey);
    let name_w = value_name.map(to_wide_null);
    let data_w = to_wide_null(data);
    let data_bytes = unsafe {
        std::slice::from_raw_parts(data_w.as_ptr() as *const u8, data_w.len() * size_of::<u16>())
    };

    unsafe {
        let mut key = HKEY::default();
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR::from_raw(subkey_w.as_ptr()),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        );
        if status != ERROR_SUCCESS {
            return Err(format!(
                "RegCreateKeyExW('HKCU\\{subkey}') failed with error {}",
                status.0
            ));
        }

        let name_ptr = name_w
            .as_ref()
            .map_or(PCWSTR::null(), |v| PCWSTR::from_raw(v.as_ptr()));
        let set_status = RegSetValueExW(key, name_ptr, None, REG_SZ, Some(data_bytes));
        let _ = RegCloseKey(key);

        if set_status != ERROR_SUCCESS {
            return Err(format!(
                "RegSetValueExW('{}') failed with error {}",
                value_name.unwrap_or("(Default)"),
                set_status.0
            ));
        }
    }

    Ok(())
}

/// Reads a `REG_SZ` value under `HKCU\<subkey>`. `value_name = None` reads the `(Default)` value.
#[cfg(windows)]
pub fn reg_get_sz(subkey: &str, value_name: Option<&str>) -> Option<String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
        RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::PCWSTR;

    let subkey_w = to_wide_null(subkey);
    let name_w = value_name.map(to_wide_null);

    unsafe {
        let mut key = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR::from_raw(subkey_w.as_ptr()),
            None,
            KEY_QUERY_VALUE,
            &mut key,
        );
        if status != ERROR_SUCCESS {
            return None;
        }

        let name_ptr = name_w
            .as_ref()
            .map_or(PCWSTR::null(), |v| PCWSTR::from_raw(v.as_ptr()));
        let mut value_type = REG_VALUE_TYPE::default();
        let mut byte_len: u32 = 0;
        let query_len = RegQueryValueExW(
            key,
            name_ptr,
            None,
            Some(&mut value_type),
            None,
            Some(&mut byte_len),
        );
        if query_len != ERROR_SUCCESS || value_type != REG_SZ || byte_len == 0 {
            let _ = RegCloseKey(key);
            return None;
        }

        let mut buf = vec![0u8; byte_len as usize];
        let query_data = RegQueryValueExW(
            key,
            name_ptr,
            None,
            Some(&mut value_type),
            Some(buf.as_mut_ptr()),
            Some(&mut byte_len),
        );
        let _ = RegCloseKey(key);

        if query_data != ERROR_SUCCESS {
            return None;
        }

        let u16_len = (byte_len as usize) / 2;
        let mut wide = Vec::with_capacity(u16_len);
        for chunk in buf[..u16_len * 2].chunks_exact(2) {
            wide.push(u16::from_le_bytes([chunk[0], chunk[1]]));
        }
        while wide.last() == Some(&0) {
            wide.pop();
        }
        Some(String::from_utf16_lossy(&wide))
    }
}

/// Deletes a single value under `HKCU\<subkey>`. Missing values are treated as success.
#[cfg(windows)]
pub fn reg_delete_value(subkey: &str, value_name: Option<&str>) -> Result<(), String> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
    };
    use windows::core::PCWSTR;

    let subkey_w = to_wide_null(subkey);
    let name_w = value_name.map(to_wide_null);

    unsafe {
        let mut key = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR::from_raw(subkey_w.as_ptr()),
            None,
            KEY_SET_VALUE,
            &mut key,
        );
        if status != ERROR_SUCCESS {
            return Ok(());
        }
        let name_ptr = name_w
            .as_ref()
            .map_or(PCWSTR::null(), |v| PCWSTR::from_raw(v.as_ptr()));
        let del = RegDeleteValueW(key, name_ptr);
        let _ = RegCloseKey(key);
        if del != ERROR_SUCCESS && del != ERROR_FILE_NOT_FOUND {
            return Err(format!(
                "RegDeleteValueW('{}') failed with error {}",
                value_name.unwrap_or("(Default)"),
                del.0
            ));
        }
    }
    Ok(())
}

/// Deletes `HKCU\<subkey>` and all its child keys. Missing keys are treated as success.
#[cfg(windows)]
pub fn reg_delete_tree(subkey: &str) -> Result<(), String> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
    use windows::core::PCWSTR;

    let subkey_w = to_wide_null(subkey);
    let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR::from_raw(subkey_w.as_ptr())) };
    if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
        return Err(format!(
            "RegDeleteTreeW('HKCU\\{subkey}') failed with error {}",
            status.0
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameModeStatus {
    Enabled,
    Disabled,
    Unknown,
}

pub fn parse_game_mode_value(value: Option<u32>) -> GameModeStatus {
    match value {
        Some(1) => GameModeStatus::Enabled,
        Some(0) => GameModeStatus::Disabled,
        _ => GameModeStatus::Unknown,
    }
}

#[cfg(windows)]
fn reg_get_dword(subkey: &str, value_name: &str) -> Option<u32> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::PCWSTR;
    let sub = to_wide_null(subkey);
    let name = to_wide_null(value_name);
    let mut data = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR::from_raw(sub.as_ptr()),
            PCWSTR::from_raw(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut _ as *mut std::ffi::c_void),
            Some(&mut size),
        )
    };
    (status == ERROR_SUCCESS).then_some(data)
}

/// Read-only Windows Game Mode status (never writes the GameBar registry key).
pub fn game_mode_status() -> GameModeStatus {
    #[cfg(windows)]
    {
        parse_game_mode_value(reg_get_dword(r"Software\Microsoft\GameBar", "AutoGameModeEnabled"))
    }
    #[cfg(not(windows))]
    {
        GameModeStatus::Unknown
    }
}

/// Reads the current per-app GPU preference value if present.
pub fn gpu_preference_status(exe_path: &Path) -> Option<String> {
    #[cfg(windows)]
    {
        reg_get_sz(GPU_PREFS_SUBKEY, Some(&exe_path.to_string_lossy()))
    }
    #[cfg(not(windows))]
    {
        let _ = exe_path;
        None
    }
}

/// Reads whether ruststrap's fullscreen-optimizations-disable token is present.
pub fn fso_status(exe_path: &Path) -> bool {
    #[cfg(windows)]
    {
        reg_get_sz(APP_COMPAT_LAYERS_SUBKEY, Some(&exe_path.to_string_lossy()))
            .map(|v| {
                v.split_whitespace()
                    .any(|t| t.eq_ignore_ascii_case(DISABLE_FSO_FLAG))
            })
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = exe_path;
        false
    }
}

/// Applies a safe priority class to currently running Roblox Player processes only.
#[cfg(windows)]
pub fn apply_priority_to_running_roblox(priority: crate::config::ProcessPriority) -> Result<Vec<u32>, String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    let mut changed = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
            .map_err(|e| format!("process snapshot failed: {e}"))?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let name = String::from_utf16_lossy(
                    &entry.szExeFile[..entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len())],
                );
                if name.eq_ignore_ascii_case("RobloxPlayerBeta.exe") {
                    if set_process_priority(entry.th32ProcessID, priority).is_ok() {
                        changed.push(entry.th32ProcessID);
                    }
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    Ok(changed)
}

#[cfg(not(windows))]
pub fn apply_priority_to_running_roblox(_priority: crate::config::ProcessPriority) -> Result<Vec<u32>, String> {
    Err("only supported on Windows".to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerPlanBackup {
    pub previous_guid: String,
    pub applied_guid: String,
}

pub fn should_restore_power_plan(current: Option<&str>, applied: &str) -> bool {
    current.is_some_and(|c| c.eq_ignore_ascii_case(applied))
}

pub fn save_power_backup(path: &Path, previous_guid: &str, applied_guid: &str) -> Result<(), String> {
    crate::persist::atomic_write_json(
        path,
        &PowerPlanBackup {
            previous_guid: previous_guid.to_string(),
            applied_guid: applied_guid.to_string(),
        },
    )
}

/// Restores the previous plan only when the active plan is still the one ruststrap applied.
pub fn restore_power_plan_backup(path: &Path) -> Result<Option<String>, String> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(_) => return Ok(None),
    };
    let backup: PowerPlanBackup =
        serde_json::from_str(&raw).map_err(|e| format!("invalid power backup: {e}"))?;
    let current = get_active_power_plan_guid();
    if !should_restore_power_plan(current.as_deref(), &backup.applied_guid) {
        return Ok(None);
    }
    set_active_power_plan(&backup.previous_guid)?;
    let _ = fs::remove_file(path);
    Ok(Some(backup.previous_guid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_compat_layer_flags() {
        assert_eq!(merge_compat_layer(None), "~ DISABLEDXMAXIMIZEDWINDOWEDMODE");
        assert_eq!(
            merge_compat_layer(Some("~ HIGHDPIAWARE")),
            "~ HIGHDPIAWARE DISABLEDXMAXIMIZEDWINDOWEDMODE"
        );
        assert_eq!(
            merge_compat_layer(Some("~ DISABLEDXMAXIMIZEDWINDOWEDMODE")),
            "~ DISABLEDXMAXIMIZEDWINDOWEDMODE"
        );
    }

    #[test]
    fn updates_existing_framerate_cap() {
        let xml = r#"<Properties><int name="FramerateCap">60</int></Properties>"#;
        let (out, changed) = patch_framerate_cap_xml(xml, 240).unwrap();
        assert!(changed);
        assert_eq!(
            out,
            r#"<Properties><int name="FramerateCap">240</int></Properties>"#
        );

        let (_, changed_again) = patch_framerate_cap_xml(&out, 240).unwrap();
        assert!(!changed_again);
    }

    #[test]
    fn inserts_missing_framerate_cap() {
        let xml = "<Properties>\n</Properties>";
        let (out, changed) = patch_framerate_cap_xml(xml, 144).unwrap();
        assert!(changed);
        assert!(out.contains(r#"<int name="FramerateCap">144</int>"#));
    }

    #[test]
    fn strips_fullscreen_optimization_flag_preserving_others() {
        assert_eq!(strip_disable_fso_flag("~ DISABLEDXMAXIMIZEDWINDOWEDMODE"), None);
        assert_eq!(
            strip_disable_fso_flag("~ HIGHDPIAWARE DISABLEDXMAXIMIZEDWINDOWEDMODE"),
            Some("~ HIGHDPIAWARE".to_string())
        );
        assert_eq!(
            strip_disable_fso_flag("~ HIGHDPIAWARE RUNASADMIN DISABLEDXMAXIMIZEDWINDOWEDMODE"),
            Some("~ HIGHDPIAWARE RUNASADMIN".to_string())
        );
        assert_eq!(
            strip_disable_fso_flag("DISABLEDXMAXIMIZEDWINDOWEDMODE ~ WIN7RTM"),
            Some("~ WIN7RTM".to_string())
        );
        assert_eq!(strip_disable_fso_flag("   "), None);
        assert_eq!(strip_disable_fso_flag("~ HIGHDPIAWARE"), Some("~ HIGHDPIAWARE".to_string()));
    }

    #[test]
    fn fps_cap_writes_presets_and_preserves_surrounding_xml() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ruststrap_fps_test_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let xml_path = dir.join("GlobalBasicSettings_13.xml");
        let original = "<roblox><Properties>\r\n\t\t\t<int name=\"MasterVolume\">0</int>\r\n\t\t\t<int name=\"FramerateCap\">60</int>\r\n\t\t</Properties><Other value=\"keep\"/></roblox>";
        fs::write(&xml_path, original).unwrap();

        // Blocked while Roblox is (simulated as) running.
        let err = write_fps_cap(&xml_path, 144, true).unwrap_err();
        assert!(err.contains("Roblox is running"));
        assert_eq!(fs::read_to_string(&xml_path).unwrap(), original);

        // Every preset maps to the exact FramerateCap value.
        assert!(write_fps_cap(&xml_path, 30, false).unwrap());
        for cap in FPS_CAP_PRESETS {
            let changed = write_fps_cap(&xml_path, cap, false).unwrap();
            assert!(changed);
            let after = fs::read_to_string(&xml_path).unwrap();
            assert!(after.contains(&format!(r#"<int name="FramerateCap">{cap}</int>"#)));
            assert!(after.contains(r#"<int name="MasterVolume">0</int>"#));
            assert!(after.contains(r#"<Other value="keep"/>"#));
            assert!(after.contains("\r\n"), "CRLF line endings preserved");
        }
        assert_eq!(FPS_CAP_UNCAPPED, 999);

        // Second identical write is a no-op; backup vault was created once.
        assert!(!write_fps_cap(&xml_path, FPS_CAP_UNCAPPED, false).unwrap());
        assert_eq!(
            fs::read_to_string(dir.join("GlobalBasicSettings_13.xml.bak")).unwrap(),
            original
        );

        // Missing file is reported as unchanged, not an error.
        assert!(!write_fps_cap(&dir.join("Missing.xml"), 120, false).unwrap());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn process_priority_has_no_realtime_variant() {
        for p in ProcessPriority::ALL {
            assert!(!p.as_label().to_ascii_lowercase().contains("realtime"));
            assert!(!p.as_label().to_ascii_lowercase().contains("real-time"));
        }
    }

    #[test]
    fn power_recovery_only_when_current_matches_applied() {
        assert!(should_restore_power_plan(Some("abc"), "ABC"));
        assert!(!should_restore_power_plan(Some("other"), "abc"));
        assert!(!should_restore_power_plan(None, "abc"));
        let dir = std::env::temp_dir().join(format!("ruststrap_power_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("power_backup.json");
        save_power_backup(&path, "prev", "applied").unwrap();
        let parsed: PowerPlanBackup = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(parsed.previous_guid, "prev");
        assert_eq!(parsed.applied_guid, "applied");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn game_mode_status_parses_enabled_disabled_unknown() {
        assert_eq!(parse_game_mode_value(Some(1)), GameModeStatus::Enabled);
        assert_eq!(parse_game_mode_value(Some(0)), GameModeStatus::Disabled);
        assert_eq!(parse_game_mode_value(None), GameModeStatus::Unknown);
        assert_eq!(parse_game_mode_value(Some(2)), GameModeStatus::Unknown);
    }
}
