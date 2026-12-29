use crate::persist;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontPack {
    pub id: String,
    pub name: String,
    pub files: usize,
}

#[derive(Debug, Clone, Default)]
pub struct FontSwapReport {
    pub applied: usize,
    pub reverted: usize,
    pub unchanged: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct FontManifest {
    version_dir: String,
    pack_id: String,
    files: BTreeMap<String, BackedUpFont>,
}

impl Default for FontManifest {
    fn default() -> Self {
        Self { version_dir: String::new(), pack_id: String::new(), files: BTreeMap::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BackedUpFont {
    backup_path: String,
    installed_hash: u64,
    installed_len: u64,
}

fn safe_rel(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|c| matches!(c, Component::Normal(_)))
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn fingerprint(path: &Path) -> Option<(u64, u64)> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path).ok()?.read_to_end(&mut bytes).ok()?;
    Some((fnv1a(&bytes), bytes.len() as u64))
}

fn version_name(version_dir: &Path) -> String {
    version_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty() && !s.contains(['/', '\\']))
        .unwrap_or_else(|| "version".into())
}

pub fn manifest_path(backup_root: &Path, version_dir: &Path) -> PathBuf {
    backup_root.join(version_name(version_dir)).join("manifest.json")
}

fn load_manifest(path: &Path, version_dir: &Path) -> Option<FontManifest> {
    let manifest: FontManifest = fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())?;
    (manifest.version_dir == version_dir.display().to_string()).then_some(manifest)
}

pub fn list_font_packs(packs_dir: &Path) -> Result<Vec<FontPack>, String> {
    if !packs_dir.exists() {
        return Ok(Vec::new());
    }
    if !packs_dir.is_dir() {
        return Err("font pack path is not a directory".into());
    }
    let mut packs = Vec::new();
    for entry in fs::read_dir(packs_dir).map_err(|e| format!("failed to read font packs: {e}"))?.flatten() {
        let ft = entry.file_type().map_err(|e| format!("failed to inspect font pack: {e}"))?;
        if !ft.is_dir() || ft.is_symlink() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().into_owned();
        let mut files = 0;
        count_pack_files(&entry.path(), &mut files)?;
        packs.push(FontPack { name: id.clone(), id, files });
    }
    packs.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(packs)
}

fn count_pack_files(dir: &Path, files: &mut usize) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("failed to read '{}': {e}", dir.display()))?.flatten() {
        let ft = entry.file_type().map_err(|e| format!("failed to inspect '{}': {e}", entry.path().display()))?;
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            count_pack_files(&entry.path(), files)?;
        } else if ft.is_file() {
            *files += 1;
        }
    }
    Ok(())
}

fn validate_pack_id(pack_id: &str) -> Result<(), String> {
    if pack_id.is_empty() || pack_id == "." || pack_id == ".." || pack_id.contains(['/', '\\']) || pack_id.chars().any(|c| c.is_control()) {
        return Err("invalid font pack id".into());
    }
    Ok(())
}

/// Maps pack files to existing `content/fonts` files; rejects traversal, symlinks, and new destinations.
pub fn planned_targets(
    packs_dir: &Path,
    pack_id: &str,
    version_dir: &Path,
) -> Result<BTreeSet<PathBuf>, String> {
    validate_pack_id(pack_id)?;
    let pack_dir = packs_dir.join(pack_id);
    if !pack_dir.is_dir() {
        return Err(format!("font pack '{pack_id}' not found"));
    }
    let fonts_root = version_dir.join("content").join("fonts");
    if !fonts_root.is_dir() {
        return Err("Roblox content/fonts directory not found".into());
    }
    let mut out = BTreeSet::new();
    collect_targets(&pack_dir, Path::new(""), &fonts_root, &mut out)?;
    if out.is_empty() {
        return Err("font pack contains no replaceable files".into());
    }
    Ok(out)
}

fn collect_targets(
    dir: &Path,
    rel: &Path,
    fonts_root: &Path,
    out: &mut BTreeSet<PathBuf>,
) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("failed to read font pack: {e}"))?.flatten() {
        let ft = entry.file_type().map_err(|e| format!("failed to inspect font pack file: {e}"))?;
        if ft.is_symlink() {
            return Err(format!("font pack contains symlink '{}'", entry.path().display()));
        }
        let child_rel = rel.join(entry.file_name());
        if !safe_rel(&child_rel) {
            return Err("font pack contains unsafe relative path".into());
        }
        if ft.is_dir() {
            collect_targets(&entry.path(), &child_rel, fonts_root, out)?;
        } else if ft.is_file() {
            let dest = fonts_root.join(&child_rel);
            let meta = fs::symlink_metadata(&dest)
                .map_err(|_| format!("font pack targets a file not present in Roblox: '{}'", child_rel.display()))?;
            if !meta.file_type().is_file() {
                return Err(format!("font target '{}' is not a regular file", child_rel.display()));
            }
            out.insert(PathBuf::from("content").join("fonts").join(&child_rel));
        }
    }
    Ok(())
}

pub fn apply_font_pack(
    packs_dir: &Path,
    pack_id: &str,
    version_dir: &Path,
    backup_root: &Path,
    dry_run: bool,
) -> Result<FontSwapReport, String> {
    validate_pack_id(pack_id)?;
    let targets = planned_targets(packs_dir, pack_id, version_dir)?;
    if dry_run {
        return Ok(FontSwapReport { applied: targets.len(), ..Default::default() });
    }
    // Switching packs always restores the previous pack's originals first.
    let _ = revert_font_pack(version_dir, backup_root, false)?;
    let manifest_path = manifest_path(backup_root, version_dir);
    let backup_dir = manifest_path.parent().unwrap().join("files");
    let pack_dir = packs_dir.join(pack_id);
    let mut manifest = FontManifest {
        version_dir: version_dir.display().to_string(),
        pack_id: pack_id.to_string(),
        files: BTreeMap::new(),
    };
    for rel in &targets {
        let rel_str = rel.to_string_lossy().replace('/', "\\");
        let rel_inside = rel.strip_prefix("content").map_err(|_| "unsafe target".to_string())?;
        let pack_file = pack_dir.join(rel_inside.strip_prefix("fonts").map_err(|_| "unsafe target".to_string())?);
        let dest = version_dir.join(rel);
        let original = fs::read(&dest).map_err(|e| format!("failed to read font '{}': {e}", dest.display()))?;
        let backup_path = backup_dir.join(rel_inside.strip_prefix("fonts").unwrap_or(rel_inside));
        persist::atomic_write(&backup_path, &original)?;
        let new_bytes = fs::read(&pack_file).map_err(|e| format!("failed to read font pack file: {e}"))?;
        let hash = fnv1a(&new_bytes);
        let len = new_bytes.len() as u64;
        persist::atomic_write(&dest, &new_bytes)?;
        manifest.files.insert(
            rel_str,
            BackedUpFont {
                backup_path: backup_path.display().to_string(),
                installed_hash: hash,
                installed_len: len,
            },
        );
    }
    persist::atomic_write_json(&manifest_path, &manifest)?;
    Ok(FontSwapReport { applied: targets.len(), ..Default::default() })
}

pub fn revert_font_pack(
    version_dir: &Path,
    backup_root: &Path,
    dry_run: bool,
) -> Result<FontSwapReport, String> {
    let manifest_path = manifest_path(backup_root, version_dir);
    let Some(mut manifest) = load_manifest(&manifest_path, version_dir) else {
        return Ok(FontSwapReport::default());
    };
    let mut report = FontSwapReport::default();
    let keys: Vec<String> = manifest.files.keys().cloned().collect();
    for rel in keys {
        let Some(entry) = manifest.files.get(&rel).cloned() else { continue };
        let rel_path = PathBuf::from(&rel);
        if !safe_rel(&rel_path) {
            report.warnings.push(format!("skipped unsafe manifest path '{rel}'"));
            continue;
        }
        let dest = version_dir.join(&rel_path);
        let backup = PathBuf::from(&entry.backup_path);
        if !backup.is_file() {
            report.warnings.push(format!("missing font backup for '{rel}'"));
            continue;
        }
        let current = fingerprint(&dest);
        if current.is_some() && current != Some((entry.installed_hash, entry.installed_len)) {
            report.warnings.push(format!("left externally changed font file '{rel}' untouched; kept backup"));
            continue;
        }
        if dry_run {
            report.reverted += 1;
            continue;
        }
        let original = fs::read(&backup).map_err(|e| format!("failed to read font backup: {e}"))?;
        persist::atomic_write(&dest, &original)?;
        let _ = fs::remove_file(&backup);
        manifest.files.remove(&rel);
        report.reverted += 1;
    }
    if !dry_run {
        if manifest.files.is_empty() {
            let _ = fs::remove_file(&manifest_path);
        } else {
            persist::atomic_write_json(&manifest_path, &manifest)?;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("ruststrap_fonts_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let version = dir.join("version-test");
        let fonts = version.join("content/fonts");
        fs::create_dir_all(&fonts).unwrap();
        fs::write(fonts.join("arial.ttf"), b"ORIGINAL").unwrap();
        (dir, version, fonts)
    }

    #[test]
    fn apply_rejects_traversal_and_new_destination_files() {
        let (dir, version, fonts) = setup("bad");
        let packs = dir.join("packs");
        fs::create_dir_all(packs.join("bad")).unwrap();
        fs::write(packs.join("bad/newfont.ttf"), b"X").unwrap();
        assert!(apply_font_pack(&packs, "bad", &version, &dir.join("backup"), false).is_err());
        fs::write(fonts.join("arial.ttf"), b"ORIGINAL").unwrap();
        assert!(!version.join("content/fonts/newfont.ttf").exists());
        assert!(planned_targets(&packs, "../bad", &version).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn revert_restores_original_bytes_and_leaves_no_manifest() {
        let (dir, version, fonts) = setup("clean");
        let packs = dir.join("packs");
        fs::create_dir_all(packs.join("clean")).unwrap();
        fs::write(packs.join("clean/arial.ttf"), b"PACK").unwrap();
        let backup = dir.join("backup");
        let rep = apply_font_pack(&packs, "clean", &version, &backup, false).unwrap();
        assert_eq!(rep.applied, 1);
        assert_eq!(fs::read(fonts.join("arial.ttf")).unwrap(), b"PACK");
        let rep = revert_font_pack(&version, &backup, false).unwrap();
        assert_eq!(rep.reverted, 1);
        assert_eq!(fs::read(fonts.join("arial.ttf")).unwrap(), b"ORIGINAL");
        assert!(!manifest_path(&backup, &version).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn switching_pack_reverts_previous_before_apply() {
        let (dir, version, fonts) = setup("switch");
        let packs = dir.join("packs");
        fs::create_dir_all(packs.join("a")).unwrap();
        fs::create_dir_all(packs.join("b")).unwrap();
        fs::write(packs.join("a/arial.ttf"), b"A").unwrap();
        fs::write(packs.join("b/arial.ttf"), b"B").unwrap();
        let backup = dir.join("backup");
        apply_font_pack(&packs, "a", &version, &backup, false).unwrap();
        apply_font_pack(&packs, "b", &version, &backup, false).unwrap();
        assert_eq!(fs::read(fonts.join("arial.ttf")).unwrap(), b"B");
        revert_font_pack(&version, &backup, false).unwrap();
        assert_eq!(fs::read(fonts.join("arial.ttf")).unwrap(), b"ORIGINAL");
        let _ = fs::remove_dir_all(dir);
    }
}
