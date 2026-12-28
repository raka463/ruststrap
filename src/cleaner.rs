use crate::config::{Config, FlagValue};
use crate::roblox;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MASTER_VOLUME_OPEN: &str = r#"<float name="MasterVolume">"#;
const MASTER_VOLUME_CLOSE: &str = "</float>";
const FRAMERATE_CAP_OPEN: &str = r#"<int name="FramerateCap">"#;

/// Status snapshot of `GlobalBasicSettings_13.xml` and its `.bak` vault.
#[derive(Debug, Clone)]
pub struct XmlVaultStatus {
    pub xml_path: PathBuf,
    pub backup_path: PathBuf,
    pub exists: bool,
    pub backup_exists: bool,
    pub master_volume: Option<f32>,
    pub framerate_cap: Option<u32>,
    pub reset_detected: bool,
}

/// Inspects `GlobalBasicSettings_13.xml` and checks for unexpected resets vs `.bak`.
pub fn inspect_xml_vault() -> Result<XmlVaultStatus, String> {
    let root = roblox::roblox_root_dir()?;
    let xml_path = root.join("GlobalBasicSettings_13.xml");
    let backup_path = root.join("GlobalBasicSettings_13.xml.bak");
    Ok(inspect_xml_vault_at(&xml_path, &backup_path))
}

pub(crate) fn inspect_xml_vault_at(xml_path: &Path, backup_path: &Path) -> XmlVaultStatus {
    let exists = xml_path.is_file();
    let backup_exists = backup_path.is_file();
    let content = fs::read_to_string(xml_path).unwrap_or_default();
    let bak_content = fs::read_to_string(backup_path).unwrap_or_default();

    let master_volume = parse_master_volume_xml(&content);
    let framerate_cap = parse_framerate_cap_xml(&content);

    let reset_detected = if backup_exists {
        !exists
            || (bak_content.len() > 200 && content.len() + 100 < bak_content.len())
            || (parse_framerate_cap_xml(&bak_content).is_some() && framerate_cap.is_none())
    } else {
        false
    };

    XmlVaultStatus {
        xml_path: xml_path.to_path_buf(),
        backup_path: backup_path.to_path_buf(),
        exists,
        backup_exists,
        master_volume,
        framerate_cap,
        reset_detected,
    }
}

/// Creates or refreshes `GlobalBasicSettings_13.xml.bak`.
pub fn backup_xml_vault() -> Result<PathBuf, String> {
    let root = roblox::roblox_root_dir()?;
    let xml = root.join("GlobalBasicSettings_13.xml");
    let bak = root.join("GlobalBasicSettings_13.xml.bak");
    if !xml.is_file() {
        return Err("GlobalBasicSettings_13.xml not found".to_string());
    }
    fs::copy(&xml, &bak).map_err(|e| format!("failed to backup XML vault: {e}"))?;
    Ok(bak)
}

/// Restores `GlobalBasicSettings_13.xml` from `.bak`.
pub fn restore_xml_vault() -> Result<(), String> {
    let root = roblox::roblox_root_dir()?;
    let xml = root.join("GlobalBasicSettings_13.xml");
    let bak = root.join("GlobalBasicSettings_13.xml.bak");
    if !bak.is_file() {
        return Err("backup file GlobalBasicSettings_13.xml.bak not found".to_string());
    }
    fs::copy(&bak, &xml).map_err(|e| format!("failed to restore XML vault: {e}"))?;
    Ok(())
}

/// Updates `<float name="MasterVolume">` (clamped to `0.00..=1.00`) in `GlobalBasicSettings_13.xml`.
pub fn set_master_volume(volume: f32) -> Result<bool, String> {
    let root = roblox::roblox_root_dir()?;
    let xml = root.join("GlobalBasicSettings_13.xml");
    let bak = root.join("GlobalBasicSettings_13.xml.bak");
    if !xml.is_file() {
        return Ok(false);
    }
    if !bak.is_file() {
        let _ = fs::copy(&xml, &bak);
    }
    let content = fs::read_to_string(&xml)
        .map_err(|e| format!("failed to read '{}': {e}", xml.display()))?;
    let (updated, changed) = patch_master_volume_xml(&content, volume)?;
    if !changed {
        return Ok(false);
    }
    atomic_write(&xml, &updated)?;
    Ok(true)
}

pub fn parse_master_volume_xml(xml: &str) -> Option<f32> {
    let start = xml.find(MASTER_VOLUME_OPEN)? + MASTER_VOLUME_OPEN.len();
    let end = start + xml[start..].find(MASTER_VOLUME_CLOSE)?;
    xml[start..end].trim().parse::<f32>().ok()
}

pub fn parse_framerate_cap_xml(xml: &str) -> Option<u32> {
    let start = xml.find(FRAMERATE_CAP_OPEN)? + FRAMERATE_CAP_OPEN.len();
    let end = start + xml[start..].find("</int>")?;
    xml[start..end].trim().parse::<u32>().ok()
}

pub fn patch_master_volume_xml(xml: &str, volume: f32) -> Result<(String, bool), String> {
    let clamped = volume.clamp(0.0, 1.0);
    let formatted = format!("{clamped:.2}");
    if let Some(start) = xml.find(MASTER_VOLUME_OPEN) {
        let val_start = start + MASTER_VOLUME_OPEN.len();
        let rel_end = xml[val_start..]
            .find(MASTER_VOLUME_CLOSE)
            .ok_or_else(|| "malformed MasterVolume tag".to_string())?;
        let end = val_start + rel_end;
        if xml[val_start..end].trim() == formatted {
            return Ok((xml.to_string(), false));
        }
        let mut out = String::with_capacity(xml.len() + 8);
        out.push_str(&xml[..val_start]);
        out.push_str(&formatted);
        out.push_str(&xml[end..]);
        return Ok((out, true));
    }

    if let Some(close_props) = xml.find("</Properties>") {
        let nl = if xml.contains("\r\n") { "\r\n" } else { "\n" };
        let mut out = String::with_capacity(xml.len() + 64);
        out.push_str(&xml[..close_props]);
        out.push_str(&format!(
            "\t\t\t{MASTER_VOLUME_OPEN}{formatted}{MASTER_VOLUME_CLOSE}{nl}"
        ));
        out.push_str(&xml[close_props..]);
        return Ok((out, true));
    }

    Err("could not locate MasterVolume or </Properties>".to_string())
}

fn atomic_write(path: &Path, body: &str) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, body).map_err(|e| format!("failed to write '{}': {e}", tmp.display()))?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed to replace '{}': {e}", path.display()));
    }
    Ok(())
}

/// Preview entry for one cache/disk cleanup target.
#[derive(Debug, Clone)]
pub struct CleanTarget {
    pub label: String,
    pub path: PathBuf,
    pub files: usize,
    pub bytes: u64,
}

/// Result of running cache/disk cleanup.
#[derive(Debug, Clone, Default)]
pub struct CleanReport {
    pub removed_files: usize,
    pub removed_dirs: usize,
    pub freed_bytes: u64,
    pub errors: Vec<String>,
}

/// Enumerates safe cleanup targets with sizes respecting `min_age_days`.
/// Never includes the active Player version directory or any Roblox Studio version folder.
pub fn scan_clean_targets(min_age_days: u32) -> Vec<CleanTarget> {
    let mut targets = Vec::new();
    let active_player = roblox::find_latest().ok().map(|i| i.version_dir);
    let cutoff = age_cutoff(min_age_days);

    if let Ok(temp_dir) = std::env::var("TEMP") {
        let p = PathBuf::from(temp_dir).join("Roblox");
        if p.is_dir() {
            let (files, bytes) = dir_size_older_than(&p, cutoff);
            targets.push(CleanTarget {
                label: "%Temp%\\Roblox".into(),
                path: p,
                files,
                bytes,
            });
        }
    }

    if let Ok(root) = roblox::roblox_root_dir() {
        for name in ["logs", "http", "Downloads", "rbx-storage-sc"] {
            let p = root.join(name);
            if p.is_dir() {
                let (files, bytes) = dir_size_older_than(&p, cutoff);
                targets.push(CleanTarget {
                    label: format!("Roblox\\{name}"),
                    path: p,
                    files,
                    bytes,
                });
            }
        }

        let versions = root.join("Versions");
        if versions.is_dir()
            && let Ok(entries) = fs::read_dir(&versions)
        {
            for entry in entries.flatten() {
                let p = entry.path();
                if is_safe_superseded_version(&p, active_player.as_deref()) {
                    let (files, bytes) = dir_size_older_than(&p, cutoff);
                    if files > 0 || bytes > 0 {
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        targets.push(CleanTarget {
                            label: format!("Superseded {name}"),
                            path: p,
                            files,
                            bytes,
                        });
                    }
                }
            }
        }
    }

    targets
}

/// Strictly guards whether a `Versions\*` directory is safe to delete:
/// must NOT be the active Player dir and must NOT contain `RobloxStudioBeta.exe`.
pub(crate) fn is_safe_superseded_version(dir: &Path, active_player: Option<&Path>) -> bool {
    if !dir.is_dir() {
        return false;
    }
    if dir.join("RobloxStudioBeta.exe").exists() {
        return false;
    }
    if let Some(active) = active_player
        && same_path(dir, active)
    {
        return false;
    }
    // Only touch folders containing RobloxPlayerBeta.exe or old version-* naming.
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    name.starts_with("version-")
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn age_cutoff(min_age_days: u32) -> Option<SystemTime> {
    if min_age_days == 0 {
        return None;
    }
    SystemTime::now().checked_sub(Duration::from_secs(u64::from(min_age_days) * 86_400))
}

fn is_eligible(meta: &fs::Metadata, cutoff: Option<SystemTime>) -> bool {
    let Some(cutoff) = cutoff else {
        return true;
    };
    meta.modified().map(|m| m <= cutoff).unwrap_or(false)
}

fn dir_size_older_than(dir: &Path, cutoff: Option<SystemTime>) -> (usize, u64) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    let Ok(entries) = fs::read_dir(dir) else {
        return (0, 0);
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            let (f, b) = dir_size_older_than(&p, cutoff);
            files += f;
            bytes += b;
        } else if meta.is_file() && is_eligible(&meta, cutoff) {
            files += 1;
            bytes += meta.len();
        }
    }
    (files, bytes)
}

/// Deletes eligible files in all scanned cache targets.
pub fn run_cleanup(min_age_days: u32, dry_run: bool) -> CleanReport {
    let targets = scan_clean_targets(min_age_days);
    let cutoff = age_cutoff(min_age_days);
    let active_player = roblox::find_latest().ok().map(|i| i.version_dir);
    let mut report = CleanReport::default();

    for t in targets {
        if t.label.starts_with("Superseded ")
            && !is_safe_superseded_version(&t.path, active_player.as_deref())
        {
            continue;
        }
        delete_eligible_in_dir(&t.path, cutoff, dry_run, &mut report);
        if !dry_run
            && t.label.starts_with("Superseded ")
            && is_dir_empty(&t.path)
            && fs::remove_dir(&t.path).is_ok()
        {
            report.removed_dirs += 1;
        }
    }

    report
}

fn delete_eligible_in_dir(
    dir: &Path,
    cutoff: Option<SystemTime>,
    dry_run: bool,
    report: &mut CleanReport,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            delete_eligible_in_dir(&p, cutoff, dry_run, report);
            if !dry_run && is_dir_empty(&p) && fs::remove_dir(&p).is_ok() {
                report.removed_dirs += 1;
            }
        } else if meta.is_file() && is_eligible(&meta, cutoff) {
            let len = meta.len();
            if dry_run {
                report.removed_files += 1;
                report.freed_bytes += len;
            } else {
                match fs::remove_file(&p) {
                    Ok(()) => {
                        report.removed_files += 1;
                        report.freed_bytes += len;
                    }
                    Err(e) => report.errors.push(format!("{}: {e}", p.display())),
                }
            }
        }
    }
}

fn is_dir_empty(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|mut it| it.next().is_none())
        .unwrap_or(false)
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

/// Undo ledger entry persisted in `state.json` beside `config.toml`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LedgerEntry {
    pub timestamp_unix: u64,
    pub action: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StateLedger {
    pub entries: Vec<LedgerEntry>,
}

impl StateLedger {
    pub fn path_for(config_path: &Path) -> PathBuf {
        config_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|d| d.join("state.json"))
            .unwrap_or_else(|| PathBuf::from("state.json"))
    }

    pub fn record(config_path: &Path, action: impl Into<String>, detail: impl Into<String>) {
        let path = Self::path_for(config_path);
        let mut ledger = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .unwrap_or_default();
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        ledger.entries.push(LedgerEntry {
            timestamp_unix: ts,
            action: action.into(),
            detail: detail.into(),
        });
        if ledger.entries.len() > 200 {
            let drain = ledger.entries.len() - 200;
            ledger.entries.drain(..drain);
        }
        if let Ok(json) = serde_json::to_string_pretty(&ledger) {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = atomic_write(&path, &json);
        }
    }

    pub fn load_count(config_path: &Path) -> usize {
        let path = Self::path_for(config_path);
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .map(|l| l.entries.len())
            .unwrap_or(0)
    }
}

/// One-click **TOS Safe Mode**: disables mods + watcher, clears mods folder,
/// unregisters custom `roblox-player:` URI handler so Roblox's official handler takes over.
pub fn apply_tos_safe_mode(cfg: &mut Config, config_path: &Path) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    cfg.mods.enabled = false;
    cfg.watcher.server_region_toast = false;
    cfg.watcher.ipinfo_fallback = false;
    cfg.optimizer.intel_pcore_affinity = false;
    cfg.flags.clear();
    cfg.save(config_path)?;
    notes.push("disabled mods, watcher, affinity, and FastFlags".into());

    let mods_dir = cfg.resolve_mods_dir(config_path);
    if mods_dir.is_dir() {
        let mut removed = 0usize;
        if let Ok(entries) = fs::read_dir(&mods_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    if fs::remove_dir_all(&p).is_ok() {
                        removed += 1;
                    }
                } else if fs::remove_file(&p).is_ok() {
                    removed += 1;
                }
            }
        }
        notes.push(format!("cleared {removed} item(s) from mods folder"));
    }

    if let Err(e) = roblox::unregister_protocol_handler() {
        notes.push(format!("URI handler note: {e}"));
    } else {
        notes.push("restored default roblox-player: URI slot".into());
    }
    let _ = crate::watcher::unregister_toast_aum_id();

    StateLedger::record(config_path, "tos_safe_mode", notes.join("; "));
    Ok(notes)
}

/// Kills any lingering `RobloxPlayerBeta.exe` processes.
#[cfg(windows)]
pub fn kill_lingering_roblox() -> Result<String, String> {
    let mut cmd = Command::new("taskkill");
    cmd.args(["/F", "/IM", "RobloxPlayerBeta.exe"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("failed to run taskkill: {e}"))?;
    if out.status.success() {
        Ok("terminated lingering RobloxPlayerBeta.exe process(es)".to_string())
    } else {
        Ok("no lingering RobloxPlayerBeta.exe process found".to_string())
    }
}

#[cfg(not(windows))]
pub fn kill_lingering_roblox() -> Result<String, String> {
    Err("only supported on Windows".to_string())
}

/// Parses JSON or TOML FastFlag text into a typed map for diff preview / import.
pub fn parse_flags_import(input: &str) -> Result<BTreeMap<String, FlagValue>, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("paste JSON or TOML flags first".to_string());
    }
    if trimmed.starts_with('{') {
        return serde_json::from_str::<BTreeMap<String, FlagValue>>(trimmed)
            .map_err(|e| format!("invalid JSON: {e}"));
    }
    toml::from_str::<BTreeMap<String, FlagValue>>(trimmed)
        .map_err(|e| format!("invalid TOML: {e}"))
}

/// Total size in bytes of every file under `dir` (recursive, best-effort, ignores errors).
pub fn dir_total_bytes(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            total += dir_total_bytes(&p);
        } else if meta.is_file() {
            total += meta.len();
        }
    }
    total
}

/// Bytes occupied by ruststrap's own local data (logs, history, state) beside `config.toml`.
pub fn app_log_bytes(config_path: &Path) -> u64 {
    config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(dir_total_bytes)
        .unwrap_or(0)
}

/// Keep only the newest ~32 KB of `watcher.log` (used by the one-click disk saver).
pub const APP_LOG_KEEP_BYTES: usize = 32 * 1024;

/// Trims `watcher.log` down to the newest ~32 KB and returns the freed byte count.
pub fn trim_app_logs(config_path: &Path) -> u64 {
    let path = crate::watcher::watcher_log_path(config_path);
    let Ok(bytes) = fs::read(&path) else {
        return 0;
    };
    if bytes.len() <= APP_LOG_KEEP_BYTES {
        return 0;
    }
    let start = crate::watcher::keep_tail_start(&bytes, APP_LOG_KEEP_BYTES);
    if fs::write(&path, &bytes[start..]).is_ok() {
        start as u64
    } else {
        0
    }
}

/// One-click "Clean Caches & Old Logs": deletes eligible Roblox cache files older than
/// `min_age_days` and trims the local watcher log. Returns `(report, log_bytes_freed)`.
pub fn clean_caches_and_old_logs(min_age_days: u32, config_path: &Path) -> (CleanReport, u64) {
    let report = run_cleanup(min_age_days, false);
    let log_freed = trim_app_logs(config_path);
    (report, log_freed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleaner_path_guard_protects_active_and_studio() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("ruststrap_clean_guard_{nanos}"));
        let active = base.join("version-active");
        let studio = base.join("version-studio");
        let old = base.join("version-old");
        fs::create_dir_all(&active).unwrap();
        fs::create_dir_all(&studio).unwrap();
        fs::create_dir_all(&old).unwrap();
        fs::write(studio.join("RobloxStudioBeta.exe"), b"").unwrap();

        assert!(!is_safe_superseded_version(&active, Some(&active)));
        assert!(!is_safe_superseded_version(&studio, Some(&active)));
        assert!(is_safe_superseded_version(&old, Some(&active)));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn xml_vault_volume_and_reset_detection() {
        let xml = r#"<Properties><int name="FramerateCap">144</int><float name="MasterVolume">0.50</float></Properties>"#;
        assert_eq!(parse_master_volume_xml(xml), Some(0.50));
        assert_eq!(parse_framerate_cap_xml(xml), Some(144));

        let (updated, changed) = patch_master_volume_xml(xml, 0.85).unwrap();
        assert!(changed);
        assert!(updated.contains(r#"<float name="MasterVolume">0.85</float>"#));

        let (_, changed_again) = patch_master_volume_xml(&updated, 0.85).unwrap();
        assert!(!changed_again);

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ruststrap_xml_vault_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let xml_path = dir.join("GlobalBasicSettings_13.xml");
        let bak_path = dir.join("GlobalBasicSettings_13.xml.bak");
        fs::write(&bak_path, format!("{xml}{}", " ".repeat(260))).unwrap();
        fs::write(&xml_path, "<Properties></Properties>").unwrap();

        let status = inspect_xml_vault_at(&xml_path, &bak_path);
        assert!(status.reset_detected);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dir_total_bytes_and_trim_app_logs() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ruststrap_disk_saver_{nanos}"));
        let nested = dir.join("nested");
        fs::create_dir_all(&nested).unwrap();
        fs::write(dir.join("a.bin"), vec![1u8; 1000]).unwrap();
        fs::write(nested.join("b.bin"), vec![2u8; 2500]).unwrap();
        assert_eq!(dir_total_bytes(&dir), 3500);

        let cfg = dir.join("config.toml");
        assert_eq!(app_log_bytes(&cfg), 3500);

        // watcher.log above the 32 KB keep limit is trimmed on a line boundary.
        let log_path = crate::watcher::watcher_log_path(&cfg);
        let line = format!("[2026-01-01 00:00] {}\n", "y".repeat(500));
        let mut big = String::new();
        while big.len() < 60 * 1024 {
            big.push_str(&line);
        }
        big.push_str("[2026-01-01 00:09] LAST LINE\n");
        fs::write(&log_path, &big).unwrap();

        let freed = trim_app_logs(&cfg);
        assert!(freed > 20_000, "freed={freed}");
        let after = fs::read_to_string(&log_path).unwrap();
        assert!(after.len() <= APP_LOG_KEEP_BYTES);
        assert!(after.starts_with('['));
        assert!(after.ends_with("LAST LINE\n"));
        assert_eq!(trim_app_logs(&cfg), 0, "second trim is a no-op");

        let _ = fs::remove_dir_all(&dir);
    }
}
