use crate::config::FlagValue;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Strict allowlist of geometry LOD FastFlags permitted in `ClientAppSettings.json`.
pub const ALLOWED_FLAGS: &[&str] = &[
    "DFIntCSGLevelOfDetailSwitchingDistance",
    "DFIntCSGLevelOfDetailSwitchingDistanceL12",
    "DFIntCSGLevelOfDetailSwitchingDistanceL23",
    "DFIntCSGLevelOfDetailSwitchingDistanceL34",
];

/// Summary of applying FastFlags.
#[derive(Debug, Default)]
pub struct FlagApplyReport {
    pub path: Option<PathBuf>,
    pub written: usize,
    pub rejected: Vec<String>,
}

/// Returns `true` only if `name` is in the geometry LOD allowlist.
pub fn is_allowed_flag(name: &str) -> bool {
    ALLOWED_FLAGS.contains(&name)
}

/// Splits configured flags into `(allowlisted, rejected_names)`.
pub fn filter_allowlisted(
    flags: &BTreeMap<String, FlagValue>,
) -> (BTreeMap<String, FlagValue>, Vec<String>) {
    let mut allowed = BTreeMap::new();
    let mut rejected = Vec::new();

    for (key, value) in flags {
        if is_allowed_flag(key) {
            allowed.insert(key.clone(), value.clone());
        } else {
            rejected.push(key.clone());
        }
    }

    (allowed, rejected)
}

/// Writes allowlisted flags to `<version_dir>\ClientSettings\ClientAppSettings.json`.
pub fn apply_flags(
    version_dir: &Path,
    flags: &BTreeMap<String, FlagValue>,
) -> Result<FlagApplyReport, String> {
    let (allowed, rejected) = filter_allowlisted(flags);
    if allowed.is_empty() {
        return Ok(FlagApplyReport {
            path: None,
            written: 0,
            rejected,
        });
    }

    let settings_dir = version_dir.join("ClientSettings");
    fs::create_dir_all(&settings_dir).map_err(|e| {
        format!(
            "failed to create ClientSettings dir '{}': {e}",
            settings_dir.display()
        )
    })?;

    let target = settings_dir.join("ClientAppSettings.json");
    let json = serde_json::to_string_pretty(&allowed)
        .map_err(|e| format!("failed to serialize ClientAppSettings.json: {e}"))?;

    // Write via a temporary file in the same directory and rename for atomic replacement.
    let tmp = settings_dir.join("ClientAppSettings.json.tmp");
    fs::write(&tmp, format!("{json}\n"))
        .map_err(|e| format!("failed to write temp file '{}': {e}", tmp.display()))?;
    if let Err(e) = fs::rename(&tmp, &target) {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "failed to replace '{}': {e}",
            target.display()
        ));
    }

    Ok(FlagApplyReport {
        path: Some(target),
        written: allowed.len(),
        rejected,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_filters_non_lod_flags() {
        let mut input = BTreeMap::new();
        input.insert(
            "DFIntCSGLevelOfDetailSwitchingDistance".to_string(),
            FlagValue::Int(250),
        );
        input.insert("FFlagArbitraryOverride".to_string(), FlagValue::Bool(true));

        let (allowed, rejected) = filter_allowlisted(&input);
        assert_eq!(allowed.len(), 1);
        assert!(allowed.contains_key("DFIntCSGLevelOfDetailSwitchingDistance"));
        assert_eq!(rejected, vec!["FFlagArbitraryOverride".to_string()]);
    }
}
