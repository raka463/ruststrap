use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub html_url: String,
    pub published_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseCheck {
    pub current: String,
    pub latest: Option<ReleaseInfo>,
    pub is_newer: bool,
}

/// Parses `v1.2.3`, `1.2.3`, and prerelease suffixes into comparable numeric triples.
pub fn parse_version(raw: &str) -> Option<(u64, u64, u64, bool)> {
    let s = raw.trim().trim_start_matches(['v', 'V']);
    let (core, suffix) = s.split_once('-').map(|(a, b)| (a, Some(b))).unwrap_or((s, None));
    let core = core.split('+').next().unwrap_or(core);
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, suffix.is_some()))
}

pub fn is_newer(current: &str, latest: &str) -> Result<bool, String> {
    let cur = parse_version(current).ok_or_else(|| format!("invalid current version '{current}'"))?;
    let lat = parse_version(latest).ok_or_else(|| format!("invalid release version '{latest}'"))?;
    Ok((lat.0, lat.1, lat.2) > (cur.0, cur.1, cur.2) && !(lat.0 == cur.0 && lat.1 == cur.1 && lat.2 == cur.2))
}

pub fn validate_release_url(url: &str) -> Result<(), String> {
    if url.starts_with("https://github.com/raka463/ruststrap/releases/") {
        Ok(())
    } else {
        Err("release URL is not a ruststrap GitHub releases URL".into())
    }
}

pub fn parse_release_json(raw: &str, current_version: &str) -> Result<ReleaseCheck, String> {
    if raw.len() > 64 * 1024 {
        return Err("release response exceeded 64 KiB".into());
    }
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid release JSON: {e}"))?;
    let tag = value
        .get("tag_name")
        .and_then(|v| v.as_str())
        .or_else(|| value.get("name").and_then(|v| v.as_str()))
        .ok_or_else(|| "release response missing tag_name".to_string())?;
    let version = tag.trim().trim_start_matches(['v', 'V']).to_string();
    let html_url = value
        .get("html_url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "release response missing html_url".to_string())?
        .to_string();
    validate_release_url(&html_url)?;
    let published_at = value.get("published_at").and_then(|v| v.as_str()).map(str::to_string);
    let newer = is_newer(current_version, &version)?;
    Ok(ReleaseCheck {
        current: current_version.to_string(),
        latest: Some(ReleaseInfo {
            version: version.trim_start_matches(['v', 'V']).to_string(),
            html_url,
            published_at,
        }),
        is_newer: newer,
    })
}

/// Explicit-click GitHub release check; no startup or background polling.
pub fn check_latest(current_version: &str) -> Result<ReleaseCheck, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let script = "$ProgressPreference='SilentlyContinue'; try { Invoke-RestMethod -Uri 'https://api.github.com/repos/raka463/ruststrap/releases/latest' -TimeoutSec 5 -Headers @{ 'User-Agent'='ruststrap/' + $env:RS_VERSION; 'Accept'='application/vnd.github+json' } | ConvertTo-Json -Depth 4 -Compress } catch { Write-Error $_.Exception.Message; exit 1 }";
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("RS_VERSION", current_version)
            .creation_flags(CREATE_NO_WINDOW);
        let out = cmd.output().map_err(|e| format!("failed to run release check: {e}"))?;
        if !out.status.success() {
            return Err("release check failed (offline or GitHub rate limited)".into());
        }
        parse_release_json(&String::from_utf8_lossy(&out.stdout), current_version)
    }
    #[cfg(not(windows))]
    {
        let _ = current_version;
        Err("only supported on Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_compare_handles_v_prefix_and_prerelease() {
        assert_eq!(parse_version("v0.3.0"), Some((0, 3, 0, false)));
        assert_eq!(parse_version("0.10.1-beta.1"), Some((0, 10, 1, true)));
        assert!(is_newer("0.2.9", "v0.3.0").unwrap());
        assert!(!is_newer("0.3.0", "v0.3.0").unwrap());
        assert!(!is_newer("0.4.0", "0.3.9").unwrap());
        assert!(is_newer("bad", "0.3.0").is_err());
    }

    #[test]
    fn release_url_must_be_ruststrap_github_releases() {
        assert!(validate_release_url("https://github.com/raka463/ruststrap/releases/tag/v0.3.0").is_ok());
        assert!(validate_release_url("https://evil.example/ruststrap/releases").is_err());
        assert!(validate_release_url("file:///C:/x").is_err());
    }

    #[test]
    fn malformed_release_json_returns_error() {
        assert!(parse_release_json("{bad", "0.1.0").is_err());
        assert!(parse_release_json(r#"{"tag_name":"v0.3.0","html_url":"https://evil.example/x"}"#, "0.1.0").is_err());
    }
}
