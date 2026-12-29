use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackgroundSource {
    Startup,
    RunningProcess,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundApp {
    pub name: String,
    pub source: BackgroundSource,
    pub memory_bytes: Option<u64>,
}

/// Pure parser for the read-only PowerShell snapshot; sorted by memory descending, max 25 rows.
pub fn parse_background_snapshot(raw: &str) -> Vec<BackgroundApp> {
    let mut out = Vec::new();
    for line in raw.lines().take(100) {
        let mut parts = line.split('|');
        let Some(kind) = parts.next() else { continue };
        let Some(name) = parts.next() else { continue };
        if name.trim().is_empty() {
            continue;
        }
        let memory_bytes = parts.next().and_then(|v| v.trim().parse::<u64>().ok());
        let source = if kind == "startup" {
            BackgroundSource::Startup
        } else {
            BackgroundSource::RunningProcess
        };
        out.push(BackgroundApp {
            name: name.trim().chars().take(120).collect(),
            source,
            memory_bytes,
        });
    }
    out.sort_by(|a, b| b.memory_bytes.unwrap_or(0).cmp(&a.memory_bytes.unwrap_or(0)));
    out.truncate(25);
    out
}

/// Read-only snapshot of startup entries and running processes. This module has no kill/disable API.
pub fn scan_background_apps() -> Result<Vec<BackgroundApp>, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let script = r#"$ErrorActionPreference='SilentlyContinue'; $run='HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'; if(Test-Path $run){ $p=Get-ItemProperty $run; $p.PSObject.Properties | Where-Object { $_.Name -notlike 'PS*' } | ForEach-Object { 'startup|' + $_.Name + '|' } }; Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 25 | ForEach-Object { 'process|' + $_.ProcessName + '|' + $_.WorkingSet64 }"#;
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]).creation_flags(CREATE_NO_WINDOW);
        let out = cmd.output().map_err(|e| format!("failed to scan background apps: {e}"))?;
        if !out.status.success() {
            return Err("background app scan failed".into());
        }
        Ok(parse_background_snapshot(&String::from_utf8_lossy(&out.stdout)))
    }
    #[cfg(not(windows))]
    {
        Err("only supported on Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_scan_is_read_only_and_sorted() {
        let rows = parse_background_snapshot("startup|OneDrive|\nprocess|small|1000\nprocess|big|9000\n");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].name, "big");
        assert_eq!(rows[0].memory_bytes, Some(9000));
        assert_eq!(rows[1].name, "small");
        assert!(rows.iter().any(|r| r.source == BackgroundSource::Startup));
    }
}
