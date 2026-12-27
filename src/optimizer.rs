use crate::config::{OptimizerConfig, ProcessPriority};
use crate::roblox;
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

/// Applies (or simulates when `dry_run` is true) registry and XML optimizations.
pub fn apply_prelaunch_optimizations(
    exe_path: &Path,
    cfg: &OptimizerConfig,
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

    if cfg.disable_fullscreen_optimizations {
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

/// Updates `<int name="FramerateCap">...</int>` in `%LocalAppData%\Roblox\GlobalBasicSettings_13.xml`.
///
/// Returns `Ok(true)` if the file was modified, or `Ok(false)` if missing or already up to date.
pub fn update_fps_cap(fps_cap: u32) -> Result<bool, String> {
    let xml_path = roblox::roblox_root_dir()?.join("GlobalBasicSettings_13.xml");
    if !xml_path.is_file() {
        return Ok(false);
    }

    let content = fs::read_to_string(&xml_path)
        .map_err(|e| format!("failed to read '{}': {e}", xml_path.display()))?;
    let (updated, changed) = patch_framerate_cap_xml(&content, fps_cap)?;
    if !changed {
        return Ok(false);
    }

    let tmp = xml_path.with_extension("xml.tmp");
    fs::write(&tmp, updated)
        .map_err(|e| format!("failed to write temp settings '{}': {e}", tmp.display()))?;
    if let Err(e) = fs::rename(&tmp, &xml_path) {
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

fn patch_framerate_cap_xml(xml: &str, fps_cap: u32) -> Result<(String, bool), String> {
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
pub(crate) fn reg_set_sz(subkey: &str, value_name: Option<&str>, data: &str) -> Result<(), String> {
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
pub(crate) fn reg_get_sz(subkey: &str, value_name: Option<&str>) -> Option<String> {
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

/// Deletes `HKCU\<subkey>` and all its child keys. Missing keys are treated as success.
#[cfg(windows)]
pub(crate) fn reg_delete_tree(subkey: &str) -> Result<(), String> {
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
}
