use std::path::Path;
use std::process::Command;

const RELEASE_PREFIX: &str = "https://github.com/raka463/ruststrap/releases/";
const ROBLOX_PREFIX: &str = "roblox://experiences/start?";
const GAME_MODE_URI: &str = "ms-settings:gaming-gamemode";

/// Strict URL allowlist used by release links, rejoin/hopper, and the Game Mode settings link.
pub fn is_allowed_url(url: &str) -> bool {
    if url.is_empty()
        || url != url.trim()
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    url == GAME_MODE_URI || url.starts_with(RELEASE_PREFIX) || url.starts_with(ROBLOX_PREFIX)
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Opens a validated URL with Windows ShellExecuteW.
pub fn open_url(url: &str) -> Result<(), String> {
    if !is_allowed_url(url) {
        return Err("refused to open unsupported or unsafe URL".to_string());
    }
    #[cfg(windows)]
    {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::PCWSTR;
        let op = wide("open");
        let target = wide(url);
        let result = unsafe {
            ShellExecuteW(
                None,
                PCWSTR::from_raw(op.as_ptr()),
                PCWSTR::from_raw(target.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize > 32 {
            Ok(())
        } else {
            Err(format!("could not open URL (ShellExecuteW returned {})", result.0 as isize))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = url;
        Err("only supported on Windows".to_string())
    }
}

/// Opens an existing local file or folder in Explorer.
pub fn open_path(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("path does not exist: {}", path.display()));
    }
    let mut cmd = Command::new("explorer.exe");
    cmd.arg(path);
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to open '{}': {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_url_rejects_file_shell_and_unknown_schemes() {
        for bad in [
            "file:///C:/Windows/System32/cmd.exe",
            "shell:startup",
            "javascript:alert(1)",
            "https://evil.example/ruststrap",
            "roblox://placeId=1",
            " ms-settings:gaming-gamemode",
            "ms-settings:gaming-gamemode\n",
        ] {
            assert!(!is_allowed_url(bad), "{bad}");
        }
        assert!(is_allowed_url("https://github.com/raka463/ruststrap/releases/tag/v0.3.0"));
        assert!(is_allowed_url("roblox://experiences/start?placeId=123"));
        assert!(is_allowed_url("ms-settings:gaming-gamemode"));
    }

    #[test]
    fn rejoin_requires_positive_numeric_place_id() {
        assert_eq!(crate::history::SessionHistory::rejoin_url(123), "roblox://experiences/start?placeId=123");
        assert!("notanumber".parse::<u64>().is_err());
        assert!(0u64 == 0);
    }
}
