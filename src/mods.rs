use crate::persist;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModEntry {
    pub id: String,
    pub files: usize,
    pub bytes: u64,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModConflict {
    pub relative_path: PathBuf,
    pub mods: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ModScan {
    pub mods: Vec<ModEntry>,
    pub conflicts: Vec<ModConflict>,
}

#[derive(Debug, Clone, Default)]
pub struct ModSyncReport {
    pub copied: usize,
    pub unchanged: usize,
    pub restored: usize,
    pub removed: usize,
    pub conflicts: Vec<ModConflict>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct ModManifest {
    version_dir: String,
    files: BTreeMap<String, ManagedFile>,
}

impl Default for ModManifest {
    fn default() -> Self {
        Self { version_dir: String::new(), files: BTreeMap::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ManagedFile {
    mod_id: String,
    original_existed: bool,
    #[serde(default)]
    backup_path: Option<String>,
    installed_hash: u64,
    installed_len: u64,
}

/// Counts regular files recursively inside `mods_dir`. Returns `0` if missing.
pub fn count_mod_files(mods_dir: &Path) -> usize {
    if !mods_dir.is_dir() {
        return 0;
    }
    let mut count = 0;
    count_recursive(mods_dir, &mut count);
    count
}

fn count_recursive(dir: &Path, count: &mut usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            count_recursive(&entry.path(), count);
        } else if ft.is_file() {
            *count += 1;
        }
    }
}

fn safe_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path.components().all(|c| matches!(c, Component::Normal(_)))
}

fn rel_string(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\")
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn file_fingerprint(path: &Path) -> Option<(u64, u64)> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let mut file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some((fnv1a(&bytes), bytes.len() as u64))
}

fn scan_source(
    mods_dir: &Path,
) -> Result<(Vec<ModEntry>, BTreeMap<String, Vec<(String, PathBuf)>>, Vec<String>), String> {
    let entries = fs::read_dir(mods_dir)
        .map_err(|e| format!("failed to read mod dir '{}': {e}", mods_dir.display()))?;
    let mut mods = Vec::new();
    let mut targets: BTreeMap<String, Vec<(String, PathBuf)>> = BTreeMap::new();
    let mut warnings = Vec::new();

    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to iterate mod dir: {e}"))?;
        let ft = entry.file_type().map_err(|e| format!("failed to inspect mod entry: {e}"))?;
        if ft.is_symlink() || (!ft.is_file() && !ft.is_dir()) {
            warnings.push(format!("skipped non-regular mod entry '{}'", entry.file_name().to_string_lossy()));
            continue;
        }
        let id = entry.file_name().to_string_lossy().into_owned();
        if id.is_empty() {
            continue;
        }
        let mut files = 0usize;
        let mut bytes = 0u64;
        if ft.is_file() {
            let path = entry.path();
            let meta = fs::metadata(&path).map_err(|e| format!("failed to stat '{}': {e}", path.display()))?;
            files = 1;
            bytes = meta.len();
            targets.entry(id.clone()).or_default().push((id.clone(), path));
        } else {
            collect_dir(&entry.path(), Path::new(""), &id, &mut files, &mut bytes, &mut targets, &mut warnings)?;
        }
        mods.push(ModEntry { id, files, bytes, enabled: true });
    }
    mods.sort_by(|a, b| a.id.cmp(&b.id));
    Ok((mods, targets, warnings))
}

fn collect_dir(
    src_dir: &Path,
    rel_prefix: &Path,
    mod_id: &str,
    files: &mut usize,
    bytes: &mut u64,
    targets: &mut BTreeMap<String, Vec<(String, PathBuf)>>,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let entries = fs::read_dir(src_dir).map_err(|e| format!("failed to read '{}': {e}", src_dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to iterate '{}': {e}", src_dir.display()))?;
        let ft = entry.file_type().map_err(|e| format!("failed to inspect '{}': {e}", entry.path().display()))?;
        if ft.is_symlink() || (!ft.is_file() && !ft.is_dir()) {
            warnings.push(format!("skipped non-regular mod file '{}'", entry.path().display()));
            continue;
        }
        let name = entry.file_name();
        let rel = rel_prefix.join(&name);
        if !safe_relative(&rel) {
            warnings.push(format!("skipped unsafe mod path '{}'", rel.display()));
            continue;
        }
        if ft.is_dir() {
            collect_dir(&entry.path(), &rel, mod_id, files, bytes, targets, warnings)?;
        } else {
            let path = entry.path();
            let meta = fs::metadata(&path).map_err(|e| format!("failed to stat '{}': {e}", path.display()))?;
            *files += 1;
            *bytes += meta.len();
            targets.entry(rel_string(&rel)).or_default().push((mod_id.to_string(), path));
        }
    }
    Ok(())
}

fn scan_with_reserved(
    mods_dir: &Path,
    disabled: &BTreeSet<String>,
    reserved: &BTreeSet<PathBuf>,
) -> Result<(ModScan, BTreeMap<String, (String, PathBuf)>, Vec<String>), String> {
    if !mods_dir.exists() {
        return Ok((ModScan::default(), BTreeMap::new(), Vec::new()));
    }
    if !mods_dir.is_dir() {
        return Err(format!("mods path '{}' exists but is not a directory", mods_dir.display()));
    }
    let (mut mods, targets, warnings) = scan_source(mods_dir)?;
    for m in &mut mods {
        m.enabled = !disabled.contains(&m.id);
    }
    let mut conflicts = Vec::new();
    let mut desired = BTreeMap::new();
    for (rel, providers) in &targets {
        let enabled: Vec<&(String, PathBuf)> = providers
            .iter()
            .filter(|(id, _)| !disabled.contains(id))
            .collect();
        if enabled.is_empty() {
            continue;
        }
        let rel_path = PathBuf::from(rel);
        if reserved.contains(&rel_path) {
            conflicts.push(ModConflict { relative_path: rel_path, mods: enabled.iter().map(|(id, _)| (*id).clone()).collect() });
            continue;
        }
        if enabled.len() > 1 {
            conflicts.push(ModConflict {
                relative_path: rel_path,
                mods: enabled.iter().map(|(id, _)| (*id).clone()).collect(),
            });
        } else {
            let (id, path) = enabled[0];
            desired.insert(rel.clone(), (id.clone(), path.clone()));
        }
    }
    let scan = ModScan { mods, conflicts };
    Ok((scan, desired, warnings))
}

/// Scans top-level mods, per-mod state, and conflicts with each other or reserved targets.
pub fn scan_mods(
    mods_dir: &Path,
    disabled: &BTreeSet<String>,
    reserved: &BTreeSet<PathBuf>,
) -> Result<ModScan, String> {
    scan_with_reserved(mods_dir, disabled, reserved).map(|(scan, _, _)| scan)
}

fn load_manifest(state_path: &Path, version_dir: &Path) -> ModManifest {
    let mut manifest: ModManifest = fs::read_to_string(state_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if manifest.version_dir != version_dir.display().to_string() {
        manifest = ModManifest { version_dir: version_dir.display().to_string(), files: BTreeMap::new() };
    }
    manifest
}

/// Atomically mirrors enabled mods with backups, restores disabled/removed files, and blocks conflicts.
pub fn sync_mods(
    mods_dir: &Path,
    disabled: &BTreeSet<String>,
    reserved: &BTreeSet<PathBuf>,
    version_dir: &Path,
    state_path: &Path,
    backup_root: &Path,
    dry_run: bool,
) -> Result<ModSyncReport, String> {
    let (scan, desired, warnings) = scan_with_reserved(mods_dir, disabled, reserved)?;
    if !scan.conflicts.is_empty() {
        return Ok(ModSyncReport { conflicts: scan.conflicts, warnings, ..Default::default() });
    }
    let mut manifest = load_manifest(state_path, version_dir);
    let mut report = ModSyncReport { warnings: Vec::new(), ..Default::default() };
    if manifest.version_dir.is_empty() {
        manifest.version_dir = version_dir.display().to_string();
    }

    for (rel, (mod_id, src)) in &desired {
        let dest = version_dir.join(rel);
        let src_bytes = fs::read(src).map_err(|e| format!("failed to read mod '{}': {e}", src.display()))?;
        let src_hash = fnv1a(&src_bytes);
        let src_len = src_bytes.len() as u64;
        if let Some(managed) = manifest.files.get(rel) {
            if managed.mod_id == *mod_id
                && managed.installed_hash == src_hash
                && managed.installed_len == src_len
                && file_fingerprint(&dest) == Some((src_hash, src_len))
            {
                report.unchanged += 1;
                continue;
            }
            if file_fingerprint(&dest) != Some((managed.installed_hash, managed.installed_len)) && dest.exists() {
                report.warnings.push(format!("left externally changed file '{rel}' untouched; kept backup"));
                continue;
            }
            if dry_run {
                report.copied += 1;
                continue;
            }
            persist::atomic_write(&dest, &src_bytes)?;
            if let Some(entry) = manifest.files.get_mut(rel) {
                entry.mod_id = mod_id.clone();
                entry.installed_hash = src_hash;
                entry.installed_len = src_len;
            }
            report.copied += 1;
            continue;
        }

        let existing_meta = fs::symlink_metadata(&dest).ok();
        if existing_meta.as_ref().is_some_and(|m| !m.file_type().is_file()) {
            report.warnings.push(format!("skipped non-regular destination '{rel}'"));
            continue;
        }
        if dry_run {
            report.copied += 1;
            continue;
        }
        let original_existed = existing_meta.is_some();
        let backup_rel = if original_existed {
            let bytes = fs::read(&dest).map_err(|e| format!("failed to back up '{}': {e}", dest.display()))?;
            let backup_path = backup_root.join(rel);
            persist::atomic_write(&backup_path, &bytes)?;
            Some(rel.clone())
        } else {
            None
        };
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        persist::atomic_write(&dest, &src_bytes)?;
        manifest.files.insert(
            rel.clone(),
            ManagedFile {
                mod_id: mod_id.clone(),
                original_existed,
                backup_path: backup_rel,
                installed_hash: src_hash,
                installed_len: src_len,
            },
        );
        report.copied += 1;
    }

    let managed_keys: Vec<String> = manifest.files.keys().cloned().collect();
    for rel in managed_keys {
        if desired.contains_key(&rel) {
            continue;
        }
        let Some(managed) = manifest.files.get(&rel).cloned() else { continue };
        let rel_path = PathBuf::from(&rel);
        if !safe_relative(&rel_path) {
            manifest.files.remove(&rel);
            continue;
        }
        let dest = version_dir.join(&rel);
        let dest_state = file_fingerprint(&dest);
        if dest.exists() && dest_state != Some((managed.installed_hash, managed.installed_len)) {
            report.warnings.push(format!("left externally changed file '{rel}' untouched; kept backup"));
            continue;
        }
        if dry_run {
            if managed.original_existed { report.restored += 1; } else { report.removed += 1; }
            continue;
        }
        if managed.original_existed {
            let backup = managed
                .backup_path
                .as_ref()
                .map(|p| backup_root.join(PathBuf::from(p)));
            let Some(backup) = backup else {
                report.warnings.push(format!("missing backup path for '{rel}'"));
                continue;
            };
            let bytes = fs::read(&backup)
                .map_err(|e| format!("failed to read backup for '{rel}': {e}"))?;
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            persist::atomic_write(&dest, &bytes)?;
            let _ = fs::remove_file(&backup);
            report.restored += 1;
        } else {
            if dest.exists() {
                fs::remove_file(&dest).map_err(|e| format!("failed to remove '{}': {e}", dest.display()))?;
            }
            report.removed += 1;
        }
        manifest.files.remove(&rel);
    }

    if !dry_run {
        persist::atomic_write_json(state_path, &manifest)?;
    }
    report.warnings.extend(warnings);
    Ok(report)
}

/// Legacy compatibility wrapper used only by callers that do not need persistent rollback state.
pub fn mirror_mods(mods_dir: &Path, version_dir: &Path, dry_run: bool) -> Result<ModSyncReport, String> {
    let state_dir = std::env::temp_dir().join("ruststrap_legacy_mods");
    let state = state_dir.join("state.json");
    let backups = state_dir.join("backups");
    sync_mods(mods_dir, &BTreeSet::new(), &BTreeSet::new(), version_dir, &state, &backups, dry_run)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ruststrap_mods_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn conflicting_mods_block_all_writes() {
        let dir = temp("conflict");
        let mods = dir.join("mods");
        fs::create_dir_all(mods.join("a")).unwrap();
        fs::create_dir_all(mods.join("b")).unwrap();
        fs::write(mods.join("a/asset.txt"), b"A").unwrap();
        fs::write(mods.join("b/asset.txt"), b"B").unwrap();
        let version = dir.join("version");
        fs::create_dir_all(&version).unwrap();
        let rep = sync_mods(
            &mods,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &version,
            &dir.join("state.json"),
            &dir.join("backups"),
            false,
        )
        .unwrap();
        assert_eq!(rep.conflicts.len(), 1);
        assert!(!version.join("asset.txt").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn disable_restores_original_and_removes_created_file() {
        let dir = temp("restore");
        let mods = dir.join("mods");
        fs::create_dir_all(mods.join("one")).unwrap();
        fs::write(mods.join("one/replace.txt"), b"NEW").unwrap();
        fs::write(mods.join("one/added.txt"), b"ADDED").unwrap();
        let version = dir.join("version");
        fs::create_dir_all(&version).unwrap();
        fs::write(version.join("replace.txt"), b"OLD").unwrap();
        let state = dir.join("state.json");
        let backups = dir.join("backups");
        let rep = sync_mods(&mods, &BTreeSet::new(), &BTreeSet::new(), &version, &state, &backups, false).unwrap();
        assert_eq!(rep.copied, 2);
        assert_eq!(fs::read(version.join("replace.txt")).unwrap(), b"NEW");
        assert!(version.join("added.txt").exists());
        let disabled = BTreeSet::from(["one".to_string()]);
        let rep = sync_mods(&mods, &disabled, &BTreeSet::new(), &version, &state, &backups, false).unwrap();
        assert_eq!(rep.restored, 1);
        assert_eq!(rep.removed, 1);
        assert_eq!(fs::read(version.join("replace.txt")).unwrap(), b"OLD");
        assert!(!version.join("added.txt").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn externally_modified_destination_is_not_overwritten_on_rollback() {
        let dir = temp("external");
        let mods = dir.join("mods");
        fs::create_dir_all(mods.join("one")).unwrap();
        fs::write(mods.join("one/file.txt"), b"MOD").unwrap();
        let version = dir.join("version");
        fs::create_dir_all(&version).unwrap();
        fs::write(version.join("file.txt"), b"ORIG").unwrap();
        let state = dir.join("state.json");
        let backups = dir.join("backups");
        sync_mods(&mods, &BTreeSet::new(), &BTreeSet::new(), &version, &state, &backups, false).unwrap();
        fs::write(version.join("file.txt"), b"CHANGED OUTSIDE").unwrap();
        let disabled = BTreeSet::from(["one".to_string()]);
        let rep = sync_mods(&mods, &disabled, &BTreeSet::new(), &version, &state, &backups, false).unwrap();
        assert!(rep.warnings.iter().any(|w| w.contains("externally changed")));
        assert_eq!(fs::read(version.join("file.txt")).unwrap(), b"CHANGED OUTSIDE");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn reserved_font_targets_conflict() {
        let dir = temp("reserved");
        let mods = dir.join("mods");
        fs::create_dir_all(mods.join("one")).unwrap();
        fs::write(mods.join("one/asset.txt"), b"A").unwrap();
        let reserved = BTreeSet::from([PathBuf::from("asset.txt")]);
        let scan = scan_mods(&mods, &BTreeSet::new(), &reserved).unwrap();
        assert_eq!(scan.conflicts.len(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn relative_paths_reject_parent_and_absolute_components() {
        assert!(safe_relative(Path::new("a/b.txt")));
        assert!(!safe_relative(Path::new("../a.txt")));
        assert!(!safe_relative(Path::new("C:/a.txt")));
        assert!(!safe_relative(Path::new("")));
    }
}
