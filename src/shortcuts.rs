use crate::persist;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutLocation {
    Desktop,
    StartMenu,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutSpec {
    pub name: String,
    pub location: ShortcutLocation,
    pub place_id: Option<u64>,
}

impl ShortcutSpec {
    pub fn arguments(&self) -> String {
        match self.place_id {
            Some(id) => format!("--rejoin {id}"),
            None => "--ui".to_string(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct ShortcutManifest {
    entries: Vec<PathBuf>,
}

/// Validates a user-facing shortcut name without allowing separators or device names.
pub fn validate_shortcut_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err("shortcut name must be 1..=64 characters".into());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-' | '.'))
    {
        return Err("shortcut name may contain only letters, digits, spaces, _ - .".into());
    }
    if trimmed.starts_with('.') || trimmed.ends_with('.') || trimmed.ends_with(' ') {
        return Err("shortcut name cannot start with a dot or end with a dot/space".into());
    }
    let base = trimmed.split('.').next().unwrap_or(trimmed).to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"];
    if reserved.contains(&base.as_str()) {
        return Err("shortcut name uses a reserved Windows device name".into());
    }
    Ok(trimmed.to_string())
}

fn known_roots(location: ShortcutLocation) -> Result<(PathBuf, PathBuf), String> {
    let user_profile = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or_else(|| "USERPROFILE is not set".to_string())?;
    let desktop = user_profile.join("Desktop");
    let appdata = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| "APPDATA is not set".to_string())?;
    let start_menu_all = appdata.join("Microsoft").join("Windows").join("Start Menu").join("Programs");
    let start_menu = start_menu_all.join("ruststrap");
    match location {
        ShortcutLocation::Desktop => Ok((desktop.clone(), desktop)),
        ShortcutLocation::StartMenu => Ok((start_menu, start_menu_all)),
    }
}

fn destination_for(spec: &ShortcutSpec) -> Result<PathBuf, String> {
    let name = validate_shortcut_name(&spec.name)?;
    let (root, _) = known_roots(spec.location)?;
    Ok(root.join(format!("{name}.lnk")))
}

fn path_is_safe_removal(path: &Path) -> bool {
    if path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("lnk")) != Some(true) {
        return false;
    }
    if path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return false;
    }
    let Ok((desktop, desktop_root)) = known_roots(ShortcutLocation::Desktop) else { return false };
    let Ok((start_owned, start_root)) = known_roots(ShortcutLocation::StartMenu) else { return false };
    let under_desktop = path.starts_with(&desktop) && path.parent() == Some(desktop.as_path());
    let under_start = path.starts_with(&start_owned) && path.parent() == Some(start_owned.as_path());
    let _ = desktop_root;
    let _ = start_root;
    under_desktop || under_start
}

#[cfg(windows)]
fn hidden_command(script: &str, envs: &[(&str, String)]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().map_err(|e| format!("failed to run shortcut helper: {e}"))?;
    if !out.status.success() {
        return Err(format!("shortcut helper failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(not(windows))]
fn hidden_command(_script: &str, _envs: &[(&str, String)]) -> Result<String, String> {
    Err("only supported on Windows".to_string())
}

fn shortcut_target(path: &Path) -> Option<PathBuf> {
    let script = "$w=New-Object -ComObject WScript.Shell; $s=$w.CreateShortcut($env:RS_LNK); Write-Output $s.TargetPath";
    hidden_command(script, &[("RS_LNK", path.display().to_string())])
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
}

fn same_exe(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    norm(a) == norm(b)
}

/// Creates a `.lnk` shortcut targeting the current ruststrap.exe with its embedded icon.
pub fn create_shortcut(spec: &ShortcutSpec, exe: &Path, manifest_path: &Path) -> Result<PathBuf, String> {
    if let Some(id) = spec.place_id
        && id == 0
    {
        return Err("place ID must be greater than zero".into());
    }
    let destination = destination_for(spec)?;
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create shortcut folder: {e}"))?;
    }
    if destination.exists() {
        let current = shortcut_target(&destination);
        if !current.as_deref().is_some_and(|t| same_exe(t, exe)) {
            return Err(format!("a different shortcut already exists at '{}'", destination.display()));
        }
    }
    let script = "$w=New-Object -ComObject WScript.Shell; $s=$w.CreateShortcut($env:RS_LNK); $s.TargetPath=$env:RS_TARGET; $s.Arguments=$env:RS_ARGS; $s.WorkingDirectory=$env:RS_WORKDIR; $s.IconLocation=$env:RS_ICON; $s.Description=$env:RS_DESC; $s.Save(); Write-Output 'ok'";
    let workdir = exe.parent().map(|p| p.display().to_string()).unwrap_or_default();
    hidden_command(
        script,
        &[
            ("RS_LNK", destination.display().to_string()),
            ("RS_TARGET", exe.display().to_string()),
            ("RS_ARGS", spec.arguments()),
            ("RS_WORKDIR", workdir),
            ("RS_ICON", format!("{},0", exe.display())),
            ("RS_DESC", format!("ruststrap — {}", spec.name)),
        ],
    )?;
    let mut manifest = load_manifest(manifest_path);
    if !manifest.entries.iter().any(|p| same_exe(p, &destination)) {
        manifest.entries.push(destination.clone());
    }
    save_manifest(manifest_path, &manifest)?;
    Ok(destination)
}

fn load_manifest(manifest_path: &Path) -> ShortcutManifest {
    fs::read_to_string(manifest_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_manifest(manifest_path: &Path, manifest: &ShortcutManifest) -> Result<(), String> {
    persist::atomic_write_json(manifest_path, manifest)
}

pub fn list_generated(manifest_path: &Path) -> Vec<PathBuf> {
    load_manifest(manifest_path).entries
}

/// Removes only manifest-owned `.lnk` files in known roots whose target is the current exe.
pub fn remove_generated(manifest_path: &Path) -> Result<usize, String> {
    let exe = std::env::current_exe().map_err(|e| format!("failed to locate current exe: {e}"))?;
    let manifest = load_manifest(manifest_path);
    let mut kept = Vec::new();
    let mut removed = 0usize;
    for path in manifest.entries {
        if !path_is_safe_removal(&path) || !path.is_file() {
            continue;
        }
        let target = shortcut_target(&path);
        if target.as_deref().is_some_and(|t| same_exe(t, &exe)) {
            if fs::remove_file(&path).is_ok() {
                removed += 1;
            } else {
                kept.push(path);
            }
        } else {
            kept.push(path);
        }
    }
    save_manifest(manifest_path, &ShortcutManifest { entries: kept })?;
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_name_rejects_traversal_and_reserved_names() {
        for bad in ["", "..\\evil", "a/b", "CON", "nul.txt", "com1", ".hidden", "trail.", "x".repeat(65).as_str()] {
            assert!(validate_shortcut_name(bad).is_err(), "{bad}");
        }
        assert_eq!(validate_shortcut_name("Roblox - Main").unwrap(), "Roblox - Main");
        assert_eq!(validate_shortcut_name("Place 123").unwrap(), "Place 123");
    }

    #[test]
    fn remove_generated_ignores_outside_and_non_lnk_manifest_entries() {
        let dir = std::env::temp_dir().join(format!("ruststrap_shortcuts_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let outside = dir.join("outside.lnk");
        fs::write(&outside, b"x").unwrap();
        let not_lnk = dir.join("notes.txt");
        fs::write(&not_lnk, b"x").unwrap();
        let manifest = dir.join("shortcuts.json");
        save_manifest(&manifest, &ShortcutManifest { entries: vec![outside.clone(), not_lnk.clone()] }).unwrap();
        let removed = remove_generated(&manifest).unwrap();
        assert_eq!(removed, 0);
        assert!(outside.exists() && not_lnk.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn shortcut_arguments_use_ui_or_rejoin() {
        assert_eq!(ShortcutSpec { name: "A".into(), location: ShortcutLocation::Desktop, place_id: None }.arguments(), "--ui");
        assert_eq!(ShortcutSpec { name: "A".into(), location: ShortcutLocation::StartMenu, place_id: Some(42) }.arguments(), "--rejoin 42");
    }
}
