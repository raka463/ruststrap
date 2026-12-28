use crate::optimizer;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::SystemTime;

const ROBLOX_EXE_NAME: &str = "RobloxPlayerBeta.exe";
const STUDIO_EXE_NAME: &str = "RobloxStudioBeta.exe";
const PROTOCOL_KEY: &str = r"Software\Classes\roblox-player";
const PROTOCOL_CMD_KEY: &str = r"Software\Classes\roblox-player\shell\open\command";

/// Located Roblox player installation inside `%LocalAppData%\Roblox\Versions`.
#[derive(Debug, Clone)]
pub struct RobloxInstallation {
    pub version_dir: PathBuf,
    pub exe_path: PathBuf,
}

impl RobloxInstallation {
    /// Returns the folder name (e.g., `version-xxxxxxxxxxxxxxxx`).
    pub fn version_name(&self) -> String {
        self.version_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.version_dir.display().to_string())
    }

    /// Launches `RobloxPlayerBeta.exe` from its version directory with the supplied CLI args.
    pub fn launch(&self, args: &[String]) -> Result<Child, String> {
        let mut cmd = Command::new(&self.exe_path);
        cmd.current_dir(&self.version_dir).args(args);

        cmd.spawn()
            .map_err(|e| format!("failed to launch '{}': {e}", self.exe_path.display()))
    }
}

/// Returns `%LocalAppData%`.
pub fn local_app_data() -> Result<PathBuf, String> {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| "LOCALAPPDATA environment variable is not set".to_string())
}

/// Returns `%LocalAppData%\Roblox`.
pub fn roblox_root_dir() -> Result<PathBuf, String> {
    Ok(local_app_data()?.join("Roblox"))
}

/// Returns `%LocalAppData%\Roblox\Versions`.
pub fn versions_dir() -> Result<PathBuf, String> {
    Ok(roblox_root_dir()?.join("Versions"))
}

/// Returns `%LocalAppData%\Roblox\logs`.
pub fn logs_dir() -> Result<PathBuf, String> {
    Ok(roblox_root_dir()?.join("logs"))
}

/// Finds the newest `RobloxPlayerBeta.exe` under `%LocalAppData%\Roblox\Versions`,
/// skipping any version folder that contains `RobloxStudioBeta.exe`.
pub fn find_latest() -> Result<RobloxInstallation, String> {
    let dir = versions_dir()?;
    let entries = fs::read_dir(&dir)
        .map_err(|e| format!("failed to read Roblox versions dir '{}': {e}", dir.display()))?;

    let mut latest: Option<(SystemTime, RobloxInstallation)> = None;

    for entry in entries.flatten() {
        let version_dir = entry.path();
        if !version_dir.is_dir() {
            continue;
        }

        // Skip Roblox Studio version directories.
        if version_dir.join(STUDIO_EXE_NAME).exists() {
            continue;
        }

        let exe_path = version_dir.join(ROBLOX_EXE_NAME);
        if !exe_path.is_file() {
            continue;
        }

        let modified = fs::metadata(&exe_path)
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);

        let is_newer = match &latest {
            None => true,
            Some((best_time, _)) => modified > *best_time,
        };

        if is_newer {
            latest = Some((
                modified,
                RobloxInstallation {
                    version_dir,
                    exe_path,
                },
            ));
        }
    }

    latest
        .map(|(_, install)| install)
        .ok_or_else(|| format!("no {ROBLOX_EXE_NAME} found in '{}'", dir.display()))
}

/// Returns true if the argument list contains a `roblox-player:` protocol URI.
pub fn has_protocol_uri(args: &[String]) -> bool {
    args.iter()
        .any(|arg| arg.len() >= 14 && arg[..14].eq_ignore_ascii_case("roblox-player:"))
}

/// Binds `HKCU\Software\Classes\roblox-player\shell\open\command` to the current `ruststrap.exe`
/// and registers the `ruststrap` toast AUM_ID (best-effort).
#[cfg(windows)]
pub fn register_protocol_handler() -> Result<String, String> {
    let exe = env::current_exe().map_err(|e| format!("failed to locate current exe: {e}"))?;
    let command = format!("\"{}\" \"%1\"", exe.display());
    optimizer::reg_set_sz(PROTOCOL_KEY, None, "URL:Roblox Protocol")?;
    optimizer::reg_set_sz(PROTOCOL_KEY, Some("URL Protocol"), "")?;
    optimizer::reg_set_sz(PROTOCOL_CMD_KEY, None, &command)?;
    let _ = crate::watcher::register_toast_aum_id();
    Ok(command)
}

#[cfg(not(windows))]
pub fn register_protocol_handler() -> Result<String, String> {
    Err("only supported on Windows".to_string())
}

/// Removes `HKCU\Software\Classes\roblox-player` handler registration and toast AUM_ID.
#[cfg(windows)]
pub fn unregister_protocol_handler() -> Result<(), String> {
    let _ = crate::watcher::unregister_toast_aum_id();
    optimizer::reg_delete_tree(PROTOCOL_KEY)
}

#[cfg(not(windows))]
pub fn unregister_protocol_handler() -> Result<(), String> {
    Err("only supported on Windows".to_string())
}

/// Returns `true` if `HKCU\Software\Classes\roblox-player\shell\open\command` points to this exe.
#[cfg(windows)]
pub fn is_protocol_handler_registered() -> bool {
    let Ok(exe) = env::current_exe() else {
        return false;
    };
    let Some(cmd) = optimizer::reg_get_sz(PROTOCOL_CMD_KEY, None) else {
        return false;
    };
    let exe_str = exe.to_string_lossy().to_ascii_lowercase();
    cmd.to_ascii_lowercase().contains(&exe_str)
}

#[cfg(not(windows))]
pub fn is_protocol_handler_registered() -> bool {
    false
}

/// Opens a folder in Windows Explorer (creating it first if missing).
pub fn open_folder(path: &Path) -> Result<(), String> {
    if !path.exists() {
        fs::create_dir_all(path)
            .map_err(|e| format!("failed to create dir '{}': {e}", path.display()))?;
    }
    Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .map_err(|e| format!("failed to open '{}': {e}", path.display()))?;
    Ok(())
}
