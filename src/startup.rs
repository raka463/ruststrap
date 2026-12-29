use crate::optimizer;
use std::path::Path;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "ruststrap";

/// Builds the HKCU Run command for the current executable.
pub fn command_for(exe: &Path) -> String {
    format!("\"{}\" --ui --minimized", exe.display())
}

#[cfg(windows)]
pub fn is_enabled() -> Result<bool, String> {
    Ok(optimizer::reg_get_sz(RUN_KEY, Some(RUN_VALUE))
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false))
}

#[cfg(not(windows))]
pub fn is_enabled() -> Result<bool, String> {
    Ok(false)
}

#[cfg(windows)]
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    if enabled {
        let exe = std::env::current_exe().map_err(|e| format!("failed to locate current exe: {e}"))?;
        optimizer::reg_set_sz(RUN_KEY, Some(RUN_VALUE), &command_for(&exe))
    } else {
        optimizer::reg_delete_value(RUN_KEY, Some(RUN_VALUE))
    }
}

#[cfg(not(windows))]
pub fn set_enabled(_enabled: bool) -> Result<(), String> {
    Err("only supported on Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_command_quotes_paths_with_spaces() {
        let cmd = command_for(Path::new(r"C:\Program Files\ruststrap\ruststrap.exe"));
        assert_eq!(cmd, "\"C:\\Program Files\\ruststrap\\ruststrap.exe\" --ui --minimized");
    }

    #[test]
    fn startup_command_uses_minimized_ui_flag() {
        let cmd = command_for(Path::new(r"C:\tools\ruststrap.exe"));
        assert!(cmd.contains("--ui --minimized"));
    }
}
