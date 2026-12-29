use std::process::Command;

pub const HOP_HONESTY_NOTE: &str = "Roblox hides server IPs before joining, so ruststrap cannot force an initial region. It can detect the region after joining and let you quickly hop to another server.";

#[derive(Debug, Clone, PartialEq)]
pub struct PublicServer {
    pub game_instance_id: String,
    pub playing: u32,
    pub max_players: u32,
    pub fps: Option<f32>,
    pub ping: Option<u32>,
}

fn valid_instance_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Parses the Roblox public servers API response, tolerating extra fields and skipping bad entries.
pub fn parse_public_servers_json(raw: &str) -> Result<Vec<PublicServer>, String> {
    let root: serde_json::Value = serde_json::from_str(raw)
        .map_err(|e| format!("invalid public servers JSON: {e}"))?;
    let data = root
        .get("data")
        .and_then(|d| d.as_array())
        .ok_or_else(|| "public servers response missing data array".to_string())?;
    let mut out = Vec::new();
    for item in data {
        if out.len() >= 100 {
            break;
        }
        let Some(id) = item.get("id").and_then(|v| v.as_str()) else { continue };
        if !valid_instance_id(id) {
            continue;
        }
        let playing = item.get("playing").and_then(|v| v.as_u64()).unwrap_or(0).min(u64::from(u32::MAX)) as u32;
        let max_players = item.get("maxPlayers").and_then(|v| v.as_u64()).unwrap_or(0).min(u64::from(u32::MAX)) as u32;
        let fps = item
            .get("fps")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v as f32);
        let ping = item
            .get("ping")
            .and_then(|v| v.as_u64())
            .filter(|v| *v <= u64::from(u32::MAX))
            .map(|v| v as u32);
        out.push(PublicServer {
            game_instance_id: id.to_string(),
            playing,
            max_players,
            fps,
            ping,
        });
    }
    Ok(out)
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
    let out = cmd.output().map_err(|e| format!("failed to run public servers query: {e}"))?;
    if !out.status.success() {
        return Err("public servers query failed (offline or rate limited)".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Explicit-click fetch of one public servers page; numeric place ID only, 10 s timeout, 512 KiB cap.
pub fn fetch_public_servers(place_id: u64) -> Result<Vec<PublicServer>, String> {
    if place_id == 0 {
        return Err("place ID must be greater than zero".into());
    }
    #[cfg(windows)]
    {
        let script = "$ProgressPreference='SilentlyContinue'; $u='https://games.roblox.com/v1/games/' + $env:RS_PLACE + '/servers/Public?sortOrder=Asc&limit=100'; try { Invoke-RestMethod -Uri $u -TimeoutSec 10 -Headers @{ 'User-Agent'='ruststrap/0.3' } | ConvertTo-Json -Depth 8 -Compress } catch { Write-Error $_.Exception.Message; exit 1 }";
        let raw = hidden_command(script, &[("RS_PLACE", place_id.to_string())])?;
        if raw.len() > 512 * 1024 {
            return Err("public servers response exceeded 512 KiB".into());
        }
        parse_public_servers_json(&raw)
    }
    #[cfg(not(windows))]
    {
        let _ = place_id;
        Err("only supported on Windows".to_string())
    }
}

/// Builds a validated deep link that joins a specific public game instance.
pub fn join_instance_url(place_id: u64, game_instance_id: &str) -> Result<String, String> {
    if place_id == 0 {
        return Err("place ID must be greater than zero".into());
    }
    if !valid_instance_id(game_instance_id) {
        return Err("game instance id contains invalid characters".into());
    }
    Ok(format!(
        "roblox://experiences/start?placeId={place_id}&gameInstanceId={game_instance_id}"
    ))
}

/// Deterministically picks another non-full server; never claims a region for API entries.
pub fn pick_hop_candidate<'a>(
    servers: &'a [PublicServer],
    current_job: Option<&str>,
) -> Option<&'a PublicServer> {
    let mut candidates: Vec<&PublicServer> = servers
        .iter()
        .filter(|s| {
            if Some(s.game_instance_id.as_str()) == current_job {
                return false;
            }
            !(s.max_players > 0 && s.playing >= s.max_players)
        })
        .collect();
    candidates.sort_by(|a, b| {
        b.playing
            .cmp(&a.playing)
            .then_with(|| a.game_instance_id.cmp(&b.game_instance_id))
    });
    candidates.into_iter().next()
}

/// Case-insensitive city/region match; an empty preferred region never matches.
pub fn region_matches_preferred(detected: &str, preferred: &str) -> bool {
    let preferred = preferred.trim().to_ascii_lowercase();
    let detected = detected.trim().to_ascii_lowercase();
    if preferred.is_empty() || detected.is_empty() {
        return false;
    }
    let city = detected.split(',').next().unwrap_or(&detected).trim();
    city == preferred || detected == preferred || detected.contains(&preferred)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_server_parser_handles_missing_fps_ping_and_extra_fields() {
        let raw = r#"{"data":[{"id":"abc-123","playing":5,"maxPlayers":10,"extra":true},{"id":"no-metrics","playing":2,"maxPlayers":8}],"nextPageCursor":null}"#;
        let servers = parse_public_servers_json(raw).unwrap();
        assert_eq!(servers.len(), 2);
        assert_eq!(servers[0].playing, 5);
        assert_eq!(servers[0].fps, None);
        assert_eq!(servers[1].game_instance_id, "no-metrics");
    }

    #[test]
    fn public_server_parser_skips_malformed_entries_and_caps_count() {
        let mut items = vec!["{\"id\":\"bad id!\",\"playing\":1}".to_string()];
        for i in 0..120 {
            items.push(format!("{{\"id\":\"id-{i}\",\"playing\":{i},\"maxPlayers\":10,\"fps\":60.0,\"ping\":30}}"));
        }
        let raw = format!("{{\"data\":[{}]}}", items.join(","));
        let servers = parse_public_servers_json(&raw).unwrap();
        assert_eq!(servers.len(), 100);
        assert!(servers.iter().all(|s| s.game_instance_id != "bad id!"));
    }

    #[test]
    fn join_instance_url_validates_and_encodes_instance_id() {
        assert_eq!(
            join_instance_url(42, "abc-123").unwrap(),
            "roblox://experiences/start?placeId=42&gameInstanceId=abc-123"
        );
        assert!(join_instance_url(0, "abc").is_err());
        assert!(join_instance_url(42, "../bad").is_err());
    }

    #[test]
    fn hop_candidate_skips_current_and_full_servers() {
        let servers = vec![
            PublicServer { game_instance_id: "cur".into(), playing: 9, max_players: 10, fps: None, ping: None },
            PublicServer { game_instance_id: "full".into(), playing: 10, max_players: 10, fps: None, ping: None },
            PublicServer { game_instance_id: "alt".into(), playing: 3, max_players: 10, fps: Some(60.0), ping: None },
        ];
        assert_eq!(pick_hop_candidate(&servers, Some("cur")).unwrap().game_instance_id, "alt");
        assert!(pick_hop_candidate(&servers[..2], Some("cur")).is_none());
    }

    #[test]
    fn region_match_is_case_insensitive_and_empty_preferred_is_false() {
        assert!(region_matches_preferred("Singapore, SG", "singapore"));
        assert!(region_matches_preferred("Dallas, US", "Dallas"));
        assert!(!region_matches_preferred("Dallas, US", ""));
        assert!(!region_matches_preferred("", "Dallas"));
        assert!(!region_matches_preferred("Frankfurt, DE", "Singapore"));
    }
}
