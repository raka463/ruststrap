use std::fs;
use std::path::Path;

/// Summary of files mirrored from `./mods` into the active Roblox version directory.
#[derive(Debug, Default)]
pub struct ModMirrorReport {
    pub copied: usize,
    pub skipped: usize,
}

/// Recursively mirrors all files from `mods_dir` into `version_dir`.
///
/// Missing `mods_dir` is treated as a no-op. Existing destination files with the same
/// size and an equal or newer modification time are skipped for faster startups.
pub fn mirror_mods(mods_dir: &Path, version_dir: &Path) -> Result<ModMirrorReport, String> {
    if !mods_dir.exists() {
        return Ok(ModMirrorReport::default());
    }
    if !mods_dir.is_dir() {
        return Err(format!(
            "mods path '{}' exists but is not a directory",
            mods_dir.display()
        ));
    }

    let mut report = ModMirrorReport::default();
    mirror_dir_recursive(mods_dir, version_dir, &mut report)?;
    Ok(report)
}

fn mirror_dir_recursive(
    src_dir: &Path,
    dst_dir: &Path,
    report: &mut ModMirrorReport,
) -> Result<(), String> {
    let entries = fs::read_dir(src_dir)
        .map_err(|e| format!("failed to read mod dir '{}': {e}", src_dir.display()))?;

    for entry in entries {
        let entry = entry
            .map_err(|e| format!("failed to iterate mod dir '{}': {e}", src_dir.display()))?;
        let file_type = entry
            .file_type()
            .map_err(|e| format!("failed to inspect '{}': {e}", entry.path().display()))?;

        let src_path = entry.path();
        let dst_path = dst_dir.join(entry.file_name());

        if file_type.is_dir() {
            mirror_dir_recursive(&src_path, &dst_path, report)?;
        } else if file_type.is_file() {
            if is_up_to_date(&src_path, &dst_path) {
                report.skipped += 1;
                continue;
            }

            if let Some(parent) = dst_path.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("failed to create mod target dir '{}': {e}", parent.display())
                })?;
            }

            fs::copy(&src_path, &dst_path).map_err(|e| {
                format!(
                    "failed to copy mod '{}' -> '{}': {e}",
                    src_path.display(),
                    dst_path.display()
                )
            })?;
            report.copied += 1;
        }
    }

    Ok(())
}

fn is_up_to_date(src: &Path, dst: &Path) -> bool {
    let (Ok(src_meta), Ok(dst_meta)) = (fs::metadata(src), fs::metadata(dst)) else {
        return false;
    };
    if src_meta.len() != dst_meta.len() {
        return false;
    }
    match (src_meta.modified(), dst_meta.modified()) {
        (Ok(src_time), Ok(dst_time)) => dst_time >= src_time,
        _ => false,
    }
}
