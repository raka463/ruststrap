use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::SystemTime;

const ROBLOX_EXE_NAME: &str = "RobloxPlayerBeta.exe";

/// Located Roblox player installation inside `%LocalAppData%\Roblox\Versions`.
#[derive(Debug, Clone)]
pub struct RobloxInstallation {
    pub version_dir: PathBuf,
    pub exe_path: PathBuf,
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

/// Finds the newest `RobloxPlayerBeta.exe` under `%LocalAppData%\Roblox\Versions`
/// by executable modification timestamp.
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

/// Filters/collects CLI arguments to forward to `RobloxPlayerBeta.exe`, preserving
/// `roblox-player:` protocol URIs and any additional launch flags.
pub fn collect_launch_args<I>(raw_args: I) -> Vec<String>
where
    I: IntoIterator<Item = String>,
{
    raw_args
        .into_iter()
        .filter(|arg| !arg.is_empty())
        .collect()
}

/// Returns true if the argument list contains a `roblox-player:` protocol URI.
pub fn has_protocol_uri(args: &[String]) -> bool {
    args.iter().any(|arg| {
        arg.len() >= 14 && arg[..14].eq_ignore_ascii_case("roblox-player:")
    })
}

impl RobloxInstallation {
    /// Launches `RobloxPlayerBeta.exe` from its version directory with the supplied CLI args.
    pub fn launch(&self, args: &[String]) -> Result<Child, String> {
        let mut cmd = Command::new(&self.exe_path);
        cmd.current_dir(&self.version_dir).args(args);

        cmd.spawn()
            .map_err(|e| format!("failed to launch '{}': {e}", self.exe_path.display()))
    }
}
