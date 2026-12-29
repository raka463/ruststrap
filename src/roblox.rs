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

/// Roblox installation flavor selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RobloxKind {
    Player,
    Studio,
}

/// Finds the newest Roblox Player under `%LocalAppData%\Roblox\Versions`,
/// skipping any version folder that contains `RobloxStudioBeta.exe`.
pub fn find_latest() -> Result<RobloxInstallation, String> {
    find_latest_for(RobloxKind::Player)
}

pub fn find_latest_for(kind: RobloxKind) -> Result<RobloxInstallation, String> {
    let dir = versions_dir()?;
    find_latest_in(&dir, kind)
}

/// Testable discovery in an explicit Versions directory.
pub fn find_latest_in(dir: &Path, kind: RobloxKind) -> Result<RobloxInstallation, String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("failed to read Roblox versions dir '{}': {e}", dir.display()))?;

    let mut latest: Option<(SystemTime, RobloxInstallation)> = None;
    for entry in entries.flatten() {
        let version_dir = entry.path();
        if !version_dir.is_dir() {
            continue;
        }
        let has_studio = version_dir.join(STUDIO_EXE_NAME).exists();
        let exe_name = match kind {
            RobloxKind::Player => {
                if has_studio {
                    continue;
                }
                ROBLOX_EXE_NAME
            }
            RobloxKind::Studio => STUDIO_EXE_NAME,
        };
        let exe_path = version_dir.join(exe_name);
        if !exe_path.is_file() {
            continue;
        }
        let modified = fs::metadata(&exe_path)
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if latest.as_ref().is_none_or(|(best, _)| modified > *best) {
            latest = Some((modified, RobloxInstallation { version_dir, exe_path }));
        }
    }

    latest.map(|(_, install)| install).ok_or_else(|| {
        format!(
            "no {} found in '{}'",
            match kind {
                RobloxKind::Player => ROBLOX_EXE_NAME,
                RobloxKind::Studio => STUDIO_EXE_NAME,
            },
            dir.display()
        )
    })
}

/// Saved original Roblox protocol handler values so reset can restore the official handler.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ProtocolBackup {
    pub description: Option<String>,
    pub has_url_protocol: bool,
    pub command: Option<String>,
}

fn protocol_backup_path(base_dir: &Path) -> PathBuf {
    base_dir.join("protocol_backup.json")
}

/// Captures the existing non-ruststrap `roblox-player` handler before overwriting it.
pub fn backup_protocol_handler(base_dir: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let current = optimizer::reg_get_sz(PROTOCOL_CMD_KEY, None);
        if current.as_deref().is_some_and(|c| c.to_ascii_lowercase().contains("ruststrap")) {
            return Ok(());
        }
        if current.is_none() && optimizer::reg_get_sz(PROTOCOL_KEY, None).is_none() {
            return Ok(());
        }
        let backup = ProtocolBackup {
            description: optimizer::reg_get_sz(PROTOCOL_KEY, None),
            has_url_protocol: optimizer::reg_get_sz(PROTOCOL_KEY, Some("URL Protocol")).is_some(),
            command: current,
        };
        crate::persist::atomic_write_json(&protocol_backup_path(base_dir), &backup)
    }
    #[cfg(not(windows))]
    {
        let _ = base_dir;
        Ok(())
    }
}

/// Restores the saved original handler, or removes ruststrap's handler when no backup exists.
pub fn restore_protocol_handler(base_dir: &Path) -> Result<String, String> {
    #[cfg(windows)]
    {
        let path = protocol_backup_path(base_dir);
        if let Ok(raw) = fs::read_to_string(&path) {
            let backup: ProtocolBackup = serde_json::from_str(&raw)
                .map_err(|e| format!("invalid protocol backup: {e}"))?;
            if let Some(cmd) = &backup.command {
                optimizer::reg_set_sz(PROTOCOL_KEY, None, backup.description.as_deref().unwrap_or("URL:Roblox Protocol"))?;
                if backup.has_url_protocol {
                    optimizer::reg_set_sz(PROTOCOL_KEY, Some("URL Protocol"), "")?;
                }
                optimizer::reg_set_sz(PROTOCOL_CMD_KEY, None, cmd)?;
                let _ = fs::remove_file(&path);
                return Ok("restored saved Roblox protocol handler".into());
            }
        }
    }
    unregister_protocol_handler()?;
    Ok("removed ruststrap protocol handler".into())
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
    let config_path = crate::config::Config::default_path();
    if let Some(dir) = config_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        let _ = backup_protocol_handler(dir);
    }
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
