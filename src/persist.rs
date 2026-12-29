use serde::Serialize;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to a unique sibling temp file, then replaces `path`.
/// On error the destination is left untouched and the temp file is removed.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|e| format!("failed to create directory '{}': {e}", parent.display()))?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("ruststrap");
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{file_name}.{}.{}.tmp", std::process::id(), sequence));

    if let Err(e) = fs::write(&tmp, bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed to write temp file '{}': {e}", tmp.display()));
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed to replace '{}': {e}", path.display()));
    }
    Ok(())
}

/// Serializes `value` as pretty JSON with a trailing newline and writes atomically.
pub fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let mut body =
        serde_json::to_string_pretty(value).map_err(|e| format!("failed to serialize JSON: {e}"))?;
    body.push('\n');
    atomic_write(path, body.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ruststrap_persist_{name}_{}_{}",
            std::process::id(),
            TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn replaces_existing_file_without_temp_leftovers() {
        let dir = temp_dir("replace");
        let path = dir.join("config.toml");
        fs::write(&path, "old").unwrap();

        atomic_write(&path, b"new").unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_serialize_leaves_original_intact() {
        let dir = temp_dir("fail");
        let path = dir.join("data.json");
        fs::write(&path, "original").unwrap();

        struct Broken;
        impl Serialize for Broken {
            fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
                Err(serde::ser::Error::custom("nope"))
            }
        }

        assert!(atomic_write_json(&path, &Broken).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "original");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn json_write_ends_with_newline() {
        let dir = temp_dir("json");
        let path = dir.join("data.json");

        atomic_write_json(&path, &vec![1, 2, 3]).unwrap();

        let body = fs::read_to_string(&path).unwrap();
        assert!(body.ends_with('\n'));
        assert_eq!(serde_json::from_str::<Vec<i32>>(&body).unwrap(), vec![1, 2, 3]);
        let _ = fs::remove_dir_all(dir);
    }
}
