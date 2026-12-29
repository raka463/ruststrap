use crate::config::FlagValue;
use crate::roblox;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Built-in strict allowlist of permitted FastFlags.
pub const DEFAULT_ALLOWED_FLAGS: &[&str] = &[
    "DFIntCSGLevelOfDetailSwitchingDistance",
    "DFIntCSGLevelOfDetailSwitchingDistanceL12",
    "DFIntCSGLevelOfDetailSwitchingDistanceL23",
    "DFIntCSGLevelOfDetailSwitchingDistanceL34",
    "FIntGrassMovementReducedMotionFactor",
    "DFFlagDisableDPIScale",
];

/// Source used to build the active [`Allowlist`].
#[derive(Debug, Clone)]
pub enum AllowlistSource {
    BuiltIn,
    External(PathBuf),
}

impl AllowlistSource {
    pub fn label(&self) -> String {
        match self {
            Self::BuiltIn => "built-in".to_string(),
            Self::External(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string()),
        }
    }
}

/// Active FastFlag allowlist (built-in defaults or overridden by `allowlist.json`).
#[derive(Debug, Clone)]
pub struct Allowlist {
    entries: BTreeSet<String>,
    pub source: AllowlistSource,
}

impl Allowlist {
    /// Returns the built-in strict allowlist.
    pub fn built_in() -> Self {
        Self {
            entries: DEFAULT_ALLOWED_FLAGS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            source: AllowlistSource::BuiltIn,
        }
    }

    /// Loads `allowlist.json` from `base_dir` (or cwd) when present; otherwise falls back to built-in.
    /// Expects a JSON array of flag name strings, e.g. `["DFIntCSGLevelOfDetailSwitchingDistance"]`.
    pub fn load(base_dir: Option<&Path>) -> Self {
        let mut candidates = Vec::new();
        if let Some(dir) = base_dir
            && !dir.as_os_str().is_empty()
        {
            candidates.push(dir.join("allowlist.json"));
        }
        candidates.push(PathBuf::from("allowlist.json"));

        for path in candidates {
            if !path.is_file() {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&path)
                && let Ok(list) = serde_json::from_str::<Vec<String>>(&raw)
            {
                let entries: BTreeSet<String> = list
                    .into_iter()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                return Self {
                    entries,
                    source: AllowlistSource::External(path),
                };
            }
        }

        Self::built_in()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(String::as_str)
    }
}

/// Validation status returned by [`check_flag`] and [`check_flag_raw`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlagCheckResult {
    Allowed { reason: String },
    Blocked { reason: String },
    Invalid { reason: String },
}

impl FlagCheckResult {
    pub const fn badge(&self) -> &'static str {
        match self {
            Self::Allowed { .. } => "ALLOWED",
            Self::Blocked { .. } => "BLOCKED",
            Self::Invalid { .. } => "INVALID",
        }
    }

    pub fn reason(&self) -> &str {
        match self {
            Self::Allowed { reason } | Self::Blocked { reason } | Self::Invalid { reason } => {
                reason
            }
        }
    }
}

/// Checks a flag key and typed value against the allowlist and prefix type rules.
pub fn check_flag(key: &str, value: &FlagValue, allowlist: &Allowlist) -> FlagCheckResult {
    let key = key.trim();
    if let Err(reason) = validate_key_syntax(key) {
        return FlagCheckResult::Invalid { reason };
    }
    if !allowlist.contains(key) {
        return FlagCheckResult::Blocked {
            reason: format!("not in {} allowlist", allowlist.source.label()),
        };
    }

    if is_int_flag(key) {
        return match value {
            FlagValue::Int(n) => {
                if key == "FIntGrassMovementReducedMotionFactor" && *n < 0 {
                    FlagCheckResult::Invalid {
                        reason: "expected non-negative integer".into(),
                    }
                } else {
                    FlagCheckResult::Allowed {
                        reason: "allowlisted int flag".into(),
                    }
                }
            }
            _ => FlagCheckResult::Invalid {
                reason: "expected integer value".into(),
            },
        };
    }

    if is_bool_flag(key) {
        return match value {
            FlagValue::Bool(_) => FlagCheckResult::Allowed {
                reason: "allowlisted bool flag".into(),
            },
            _ => FlagCheckResult::Invalid {
                reason: "expected boolean value".into(),
            },
        };
    }

    FlagCheckResult::Allowed {
        reason: "allowlisted flag".into(),
    }
}

/// Parses a raw string value from UI/CLI input and validates it via [`check_flag`].
pub fn check_flag_raw(key: &str, raw_value: &str, allowlist: &Allowlist) -> FlagCheckResult {
    let key = key.trim();
    if let Err(reason) = validate_key_syntax(key) {
        return FlagCheckResult::Invalid { reason };
    }
    if !allowlist.contains(key) {
        return FlagCheckResult::Blocked {
            reason: format!("not in {} allowlist", allowlist.source.label()),
        };
    }

    let raw = raw_value.trim();
    if is_int_flag(key) {
        return match raw.parse::<i64>() {
            Ok(n) => check_flag(key, &FlagValue::Int(n), allowlist),
            Err(_) => FlagCheckResult::Invalid {
                reason: "value must be an integer".into(),
            },
        };
    }
    if is_bool_flag(key) {
        return match raw.to_ascii_lowercase().as_str() {
            "true" => check_flag(key, &FlagValue::Bool(true), allowlist),
            "false" => check_flag(key, &FlagValue::Bool(false), allowlist),
            _ => FlagCheckResult::Invalid {
                reason: "value must be true or false".into(),
            },
        };
    }
    if raw.is_empty() {
        return FlagCheckResult::Invalid {
            reason: "value cannot be empty".into(),
        };
    }
    check_flag(key, &FlagValue::String(raw.to_string()), allowlist)
}

fn validate_key_syntax(key: &str) -> Result<(), String> {
    if key.is_empty() {
        return Err("flag name is empty".into());
    }
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return Err("flag name is empty".into());
    };
    if !first.is_ascii_alphabetic() {
        return Err("flag name must start with a letter".into());
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("flag name contains invalid characters".into());
    }
    Ok(())
}

fn is_int_flag(key: &str) -> bool {
    key.starts_with("DFInt") || key.starts_with("FInt") || key.starts_with("SFInt")
}

fn is_bool_flag(key: &str) -> bool {
    key.starts_with("DFFlag") || key.starts_with("FFlag") || key.starts_with("SFFlag")
}

/// Summary of applying FastFlags.
#[derive(Debug, Default)]
pub struct FlagApplyReport {
    pub path: Option<PathBuf>,
    pub written: usize,
    pub rejected: Vec<String>,
}

/// Splits configured flags into `(allowlisted_and_valid, rejected_names_with_reason)`.
pub fn filter_allowlisted(
    flags: &BTreeMap<String, FlagValue>,
    allowlist: &Allowlist,
) -> (BTreeMap<String, FlagValue>, Vec<String>) {
    let mut allowed = BTreeMap::new();
    let mut rejected = Vec::new();

    for (key, value) in flags {
        match check_flag(key, value, allowlist) {
            FlagCheckResult::Allowed { .. } => {
                allowed.insert(key.clone(), value.clone());
            }
            FlagCheckResult::Blocked { reason } | FlagCheckResult::Invalid { reason } => {
                rejected.push(format!("{key} ({reason})"));
            }
        }
    }

    (allowed, rejected)
}

/// Writes allowlisted flags to `<version_dir>\ClientSettings\ClientAppSettings.json`.
pub fn apply_flags(
    version_dir: &Path,
    flags: &BTreeMap<String, FlagValue>,
    allowlist: &Allowlist,
    dry_run: bool,
) -> Result<FlagApplyReport, String> {
    let (allowed, rejected) = filter_allowlisted(flags, allowlist);
    if allowed.is_empty() {
        return Ok(FlagApplyReport {
            path: None,
            written: 0,
            rejected,
        });
    }

    let settings_dir = version_dir.join("ClientSettings");
    let target = settings_dir.join("ClientAppSettings.json");
    if dry_run {
        return Ok(FlagApplyReport {
            path: Some(target),
            written: allowed.len(),
            rejected,
        });
    }

    fs::create_dir_all(&settings_dir).map_err(|e| {
        format!(
            "failed to create ClientSettings dir '{}': {e}",
            settings_dir.display()
        )
    })?;

    let json = serde_json::to_string_pretty(&allowed)
        .map_err(|e| format!("failed to serialize ClientAppSettings.json: {e}"))?;
    crate::persist::atomic_write(&target, format!("{json}\n").as_bytes())?;

    Ok(FlagApplyReport {
        path: Some(target),
        written: allowed.len(),
        rejected,
    })
}

/// Results from scanning the newest Roblox log for FastFlag acceptance/rejection.
#[derive(Debug, Clone, Default)]
pub struct LogVerifyReport {
    pub log_path: PathBuf,
    pub accepted: Vec<String>,
    pub rejected: Vec<(String, String)>,
    pub other_warnings: Vec<String>,
}

/// Scans the newest `.log` file under `%LocalAppData%\Roblox\logs`.
pub fn verify_flags_from_latest_log(
    configured: &BTreeMap<String, FlagValue>,
    allowlist: &Allowlist,
) -> Result<LogVerifyReport, String> {
    let dir = roblox::logs_dir()?;
    let log_path = find_latest_log(&dir)?;
    let content = fs::read_to_string(&log_path)
        .map_err(|e| format!("failed to read log '{}': {e}", log_path.display()))?;
    let mut report = scan_log_for_flags(&content, configured, allowlist);
    report.log_path = log_path;
    Ok(report)
}

fn find_latest_log(logs_dir: &Path) -> Result<PathBuf, String> {
    let entries = fs::read_dir(logs_dir)
        .map_err(|e| format!("failed to read Roblox logs dir '{}': {e}", logs_dir.display()))?;

    let mut latest: Option<(SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_log = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("log"));
        if !is_log {
            continue;
        }
        let is_crash_handler = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name.to_ascii_lowercase().contains("crashhandler"));
        if is_crash_handler {
            continue;
        }
        let modified = fs::metadata(&path)
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if latest.as_ref().is_none_or(|(best, _)| modified > *best) {
            latest = Some((modified, path));
        }
    }

    latest
        .map(|(_, p)| p)
        .ok_or_else(|| format!("no .log files found in '{}'", logs_dir.display()))
}

fn scan_log_for_flags(
    content: &str,
    configured: &BTreeMap<String, FlagValue>,
    allowlist: &Allowlist,
) -> LogVerifyReport {
    let mut rejected: Vec<(String, String)> = Vec::new();
    let mut rejected_keys = BTreeSet::new();
    let mut other_warnings = Vec::new();

    for line in content.lines() {
        let lower = line.to_ascii_lowercase();
        let mentions_flag = lower.contains("fflag")
            || lower.contains("dfint")
            || lower.contains("fint")
            || lower.contains("fastflag")
            || lower.contains("clientappsettings");
        if !mentions_flag {
            continue;
        }

        let is_problem = lower.contains("reject")
            || lower.contains("ignor")
            || lower.contains("unknown")
            || lower.contains("disallow")
            || lower.contains("not allowed")
            || lower.contains("invalid")
            || lower.contains("skip");
        if !is_problem {
            continue;
        }

        let snippet = truncate_line(line.trim(), 120);
        let mut matched_configured = false;
        for key in configured.keys() {
            if line.contains(key.as_str()) {
                matched_configured = true;
                if rejected_keys.insert(key.clone()) {
                    rejected.push((key.clone(), snippet.clone()));
                }
            }
        }
        if !matched_configured && other_warnings.len() < 12 {
            other_warnings.push(snippet);
        }
    }

    let mut accepted = Vec::new();
    for (key, value) in configured {
        if rejected_keys.contains(key) {
            continue;
        }
        match check_flag(key, value, allowlist) {
            FlagCheckResult::Allowed { .. } => accepted.push(key.clone()),
            FlagCheckResult::Blocked { reason } | FlagCheckResult::Invalid { reason } => {
                rejected.push((key.clone(), format!("blocked locally: {reason}")));
            }
        }
    }

    LogVerifyReport {
        log_path: PathBuf::new(),
        accepted,
        rejected,
        other_warnings,
    }
}

fn truncate_line(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(3)).collect();
    out.push_str("...");
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagValueKind {
    Int,
    Bool,
    String,
}

#[derive(Debug, Clone, Copy)]
pub struct FlagInfo {
    pub name: &'static str,
    pub description: &'static str,
    pub kind: FlagValueKind,
}

const FLAG_INFO: &[FlagInfo] = &[
    FlagInfo {
        name: "DFIntCSGLevelOfDetailSwitchingDistance",
        description: "Distance where Roblox simplifies distant CSG geometry; higher keeps detail farther away.",
        kind: FlagValueKind::Int,
    },
    FlagInfo {
        name: "DFIntCSGLevelOfDetailSwitchingDistanceL12",
        description: "LOD switching distance for lower-detail CSG levels.",
        kind: FlagValueKind::Int,
    },
    FlagInfo {
        name: "DFIntCSGLevelOfDetailSwitchingDistanceL23",
        description: "LOD switching distance for medium-detail CSG levels.",
        kind: FlagValueKind::Int,
    },
    FlagInfo {
        name: "DFIntCSGLevelOfDetailSwitchingDistanceL34",
        description: "LOD switching distance for high-detail CSG levels.",
        kind: FlagValueKind::Int,
    },
    FlagInfo {
        name: "FIntGrassMovementReducedMotionFactor",
        description: "Reduces grass motion; 0 disables grass movement.",
        kind: FlagValueKind::Int,
    },
    FlagInfo {
        name: "DFFlagDisableDPIScale",
        description: "Disables Roblox DPI scaling; may sharpen or shrink the UI on high-DPI screens.",
        kind: FlagValueKind::Bool,
    },
];

pub fn describe_flag(name: &str) -> Option<&'static FlagInfo> {
    FLAG_INFO.iter().find(|info| info.name == name)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlagChange {
    pub key: String,
    pub before: Option<FlagValue>,
    pub after: Option<FlagValue>,
}

/// Computes the key-level diff between the current and desired flag maps.
pub fn preview_diff(
    current: &BTreeMap<String, FlagValue>,
    desired: &BTreeMap<String, FlagValue>,
) -> Vec<FlagChange> {
    let mut keys: BTreeSet<&String> = current.keys().collect();
    keys.extend(desired.keys());
    keys.into_iter()
        .filter_map(|key| {
            let before = current.get(key).cloned();
            let after = desired.get(key).cloned();
            (before != after).then(|| FlagChange {
                key: key.clone(),
                before,
                after,
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagSnapshot {
    pub timestamp_unix: u64,
    pub note: String,
    pub flags: BTreeMap<String, FlagValue>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FlagHistory {
    pub snapshots: Vec<FlagSnapshot>,
}

pub const MAX_FLAG_HISTORY: usize = 50;
pub const MAX_FLAG_IMPORT_BYTES: usize = 64 * 1024;

pub fn history_path(config_path: &Path) -> PathBuf {
    config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|d| d.join("flags_history.json"))
        .unwrap_or_else(|| PathBuf::from("flags_history.json"))
}

pub fn load_history(config_path: &Path) -> FlagHistory {
    fs::read_to_string(history_path(config_path))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Records the pre-change flag snapshot when something actually changed. Oldest entries are dropped.
pub fn record_flag_change(
    config_path: &Path,
    before: &BTreeMap<String, FlagValue>,
    after: &BTreeMap<String, FlagValue>,
    note: &str,
) -> Result<FlagHistory, String> {
    if before == after {
        return Ok(load_history(config_path));
    }
    let mut history = load_history(config_path);
    history.snapshots.push(FlagSnapshot {
        timestamp_unix: unix_now(),
        note: note.to_string(),
        flags: before.clone(),
    });
    if history.snapshots.len() > MAX_FLAG_HISTORY {
        let drain = history.snapshots.len() - MAX_FLAG_HISTORY;
        history.snapshots.drain(..drain);
    }
    crate::persist::atomic_write_json(&history_path(config_path), &history)?;
    Ok(history)
}

/// Returns the snapshot to restore after validating every flag against the current allowlist.
pub fn rollback_flags(
    config_path: &Path,
    index: usize,
    allowlist: &Allowlist,
) -> Result<BTreeMap<String, FlagValue>, String> {
    let history = load_history(config_path);
    let snapshot = history
        .snapshots
        .get(index)
        .ok_or_else(|| "flag history entry not found".to_string())?;
    for (key, value) in &snapshot.flags {
        match check_flag(key, value, allowlist) {
            FlagCheckResult::Allowed { .. } => {}
            FlagCheckResult::Blocked { reason } | FlagCheckResult::Invalid { reason } => {
                return Err(format!("cannot rollback: flag '{key}' rejected: {reason}"));
            }
        }
    }
    Ok(snapshot.flags.clone())
}

/// Strict import: oversized, invalid-type, or non-allowlisted flags reject the entire document.
pub fn import_flags_json(
    raw: &str,
    allowlist: &Allowlist,
) -> Result<BTreeMap<String, FlagValue>, String> {
    if raw.len() > MAX_FLAG_IMPORT_BYTES {
        return Err(format!("flag import exceeds {MAX_FLAG_IMPORT_BYTES} bytes"));
    }
    let parsed: BTreeMap<String, FlagValue> =
        serde_json::from_str(raw.trim()).map_err(|e| format!("invalid flag JSON: {e}"))?;
    for (key, value) in &parsed {
        match check_flag(key, value, allowlist) {
            FlagCheckResult::Allowed { .. } => {}
            FlagCheckResult::Blocked { reason } | FlagCheckResult::Invalid { reason } => {
                return Err(format!("flag '{key}' rejected: {reason}"));
            }
        }
    }
    Ok(parsed)
}

/// Exports only allowlist-valid flags as pretty JSON; invalid configuration is rejected.
pub fn export_flags_json(
    flags: &BTreeMap<String, FlagValue>,
    allowlist: &Allowlist,
) -> Result<String, String> {
    let (allowed, rejected) = filter_allowlisted(flags, allowlist);
    if !rejected.is_empty() {
        return Err(format!("cannot export invalid flags: {}", rejected.join(", ")));
    }
    let mut body = serde_json::to_string_pretty(&allowed)
        .map_err(|e| format!("failed to serialize flags: {e}"))?;
    body.push('\n');
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_checks_flags_and_types() {
        let allowlist = Allowlist::built_in();
        assert_eq!(
            check_flag(
                "DFIntCSGLevelOfDetailSwitchingDistance",
                &FlagValue::Int(250),
                &allowlist
            )
            .badge(),
            "ALLOWED"
        );
        assert_eq!(
            check_flag(
                "FIntGrassMovementReducedMotionFactor",
                &FlagValue::Int(0),
                &allowlist
            )
            .badge(),
            "ALLOWED"
        );
        assert_eq!(
            check_flag("FFlagArbitraryOverride", &FlagValue::Bool(true), &allowlist).badge(),
            "BLOCKED"
        );
        assert_eq!(
            check_flag_raw("DFIntCSGLevelOfDetailSwitchingDistance", "abc", &allowlist).badge(),
            "INVALID"
        );
        assert_eq!(
            check_flag_raw("123bad", "1", &allowlist).badge(),
            "INVALID"
        );
    }

    #[test]
    fn allowlist_validator_accepts_dpi_flag_and_blocks_restricted_flags() {
        let allowlist = Allowlist::built_in();
        assert_eq!(
            check_flag("DFFlagDisableDPIScale", &FlagValue::Bool(true), &allowlist).badge(),
            "ALLOWED"
        );
        assert_eq!(
            check_flag_raw("DFFlagDisableDPIScale", "true", &allowlist).badge(),
            "ALLOWED"
        );
        // Restricted / risky flags must never be accepted or written.
        assert_eq!(
            check_flag("DFIntTaskSchedulerTargetFps", &FlagValue::Int(240), &allowlist).badge(),
            "BLOCKED"
        );
        assert_eq!(
            check_flag(
                "FStringDebugGraphicsPreferredGPUName",
                &FlagValue::String("NVIDIA".into()),
                &allowlist
            )
            .badge(),
            "BLOCKED"
        );

        // Non-allowlisted entries are stripped from the write set.
        let mut flags = BTreeMap::new();
        flags.insert("DFFlagDisableDPIScale".into(), FlagValue::Bool(true));
        flags.insert("DFIntTaskSchedulerTargetFps".into(), FlagValue::Int(240));
        flags.insert("FStringDebugGraphicsPreferredGPUName".into(), FlagValue::String("x".into()));
        let (allowed, rejected) = filter_allowlisted(&flags, &allowlist);
        assert_eq!(allowed.len(), 1);
        assert!(allowed.contains_key("DFFlagDisableDPIScale"));
        assert_eq!(rejected.len(), 2);
    }

    #[test]
    fn log_scan_reports_accepted_and_rejected() {
        let allowlist = Allowlist::built_in();
        let mut cfg = BTreeMap::new();
        cfg.insert(
            "DFIntCSGLevelOfDetailSwitchingDistance".into(),
            FlagValue::Int(250),
        );
        cfg.insert(
            "FIntGrassMovementReducedMotionFactor".into(),
            FlagValue::Int(0),
        );
        let log = "2026-12-27 INFO ClientAppSettings ignored FIntGrassMovementReducedMotionFactor\n\
                   2026-12-27 WARN Unknown FFlagSomethingElse skipped\n";

        let report = scan_log_for_flags(log, &cfg, &allowlist);
        assert_eq!(
            report.accepted,
            vec!["DFIntCSGLevelOfDetailSwitchingDistance".to_string()]
        );
        assert_eq!(report.rejected.len(), 1);
        assert_eq!(report.rejected[0].0, "FIntGrassMovementReducedMotionFactor");
        assert_eq!(report.other_warnings.len(), 1);
    }

    #[test]
    fn find_latest_log_skips_crash_handler() {
        let dir = std::env::temp_dir().join(format!(
            "ruststrap_log_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let player_log = dir.join("0.700.0_20261227T000000Z_Player_12345_last.log");
        fs::write(&player_log, "player log").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let crash_log = dir.join("0.700.0_20261227T000001Z_CrashHandler_99999_last.log");
        fs::write(&crash_log, "crash handler log").unwrap();

        let picked = find_latest_log(&dir).unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(picked, player_log);
    }

    #[test]
    fn descriptions_exist_for_every_builtin_allowlist_flag() {
        for key in DEFAULT_ALLOWED_FLAGS {
            let info = describe_flag(key).unwrap_or_else(|| panic!("missing description for {key}"));
            assert!(!info.description.trim().is_empty());
        }
    }

    #[test]
    fn import_rejects_oversize_nested_and_non_allowlisted() {
        let allowlist = Allowlist::built_in();
        let oversize = format!("{{\"x\":\"{}\"}}", "a".repeat(MAX_FLAG_IMPORT_BYTES + 1));
        assert!(import_flags_json(&oversize, &allowlist).is_err());
        assert!(import_flags_json(r#"{"DFIntCSGLevelOfDetailSwitchingDistance":{"nested":1}}"#, &allowlist).is_err());
        assert!(import_flags_json(r#"{"NotAllowedFlag":true}"#, &allowlist).is_err());
        let ok = import_flags_json(r#"{"DFIntCSGLevelOfDetailSwitchingDistance":250}"#, &allowlist).unwrap();
        assert_eq!(ok.len(), 1);
    }

    #[test]
    fn preview_diff_reports_added_changed_removed() {
        let mut a = BTreeMap::new();
        a.insert("A".to_string(), FlagValue::Int(1));
        a.insert("B".to_string(), FlagValue::Int(2));
        let mut b = BTreeMap::new();
        b.insert("B".to_string(), FlagValue::Int(3));
        b.insert("C".to_string(), FlagValue::Int(4));
        let diff = preview_diff(&a, &b);
        assert_eq!(diff.len(), 3);
        assert!(diff.iter().any(|d| d.key == "A" && d.before.is_some() && d.after.is_none()));
        assert!(diff.iter().any(|d| d.key == "B" && d.before == Some(FlagValue::Int(2)) && d.after == Some(FlagValue::Int(3))));
        assert!(diff.iter().any(|d| d.key == "C" && d.before.is_none() && d.after.is_some()));
    }

    #[test]
    fn rollback_rejects_snapshot_with_newly_blocked_flag() {
        let dir = std::env::temp_dir().join(format!("ruststrap_flags_rollback_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("config.toml");
        let mut old = BTreeMap::new();
        old.insert("DFIntCSGLevelOfDetailSwitchingDistance".to_string(), FlagValue::Int(200));
        let new = BTreeMap::new();
        let history = record_flag_change(&cfg, &old, &new, "clear").unwrap();
        assert_eq!(history.snapshots.len(), 1);
        let allowlist = Allowlist::built_in();
        assert!(rollback_flags(&cfg, 0, &allowlist).is_ok());
        // A restricted allowlist rejects the snapshot instead of bypassing validation.
        let restricted = Allowlist {
            entries: BTreeSet::new(),
            source: AllowlistSource::BuiltIn,
        };
        assert!(rollback_flags(&cfg, 0, &restricted).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn history_caps_at_fifty_snapshots() {
        let dir = std::env::temp_dir().join(format!("ruststrap_flags_history_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("config.toml");
        for i in 0..60 {
            let before = BTreeMap::from([("A".to_string(), FlagValue::Int(i))]);
            let after = BTreeMap::from([("A".to_string(), FlagValue::Int(i + 1))]);
            record_flag_change(&cfg, &before, &after, "step").unwrap();
        }
        assert_eq!(load_history(&cfg).snapshots.len(), MAX_FLAG_HISTORY);
        let _ = fs::remove_dir_all(dir);
    }
}
