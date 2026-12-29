use crate::watcher::ServerJoinEvent;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Maximum number of locally stored session entries (oldest are dropped first).
pub const MAX_SESSION_ENTRIES: usize = 500;

/// One locally recorded Roblox server join derived from `watcher` log events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionEntry {
    pub timestamp_unix: u64,
    pub place_id: Option<u64>,
    pub region: String,
    pub ip: String,
    pub job_id: String,
    pub datacenter_id: Option<u64>,
    #[serde(default)]
    pub duration_secs: Option<u64>,
    #[serde(default)]
    pub left_unix: Option<u64>,
}

/// Local, offline-only session history (never leaves the machine).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionHistory {
    pub entries: Vec<SessionEntry>,
}

impl SessionHistory {
    /// `%LocalAppData%\ruststrap\session_history.json` (beside `config.toml`).
    pub fn path_for(config_path: &Path) -> PathBuf {
        config_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|d| d.join("session_history.json"))
            .unwrap_or_else(|| PathBuf::from("session_history.json"))
    }

    /// Loads the history file, tolerating a missing, oversized, or corrupted file.
    pub fn load(config_path: &Path) -> Self {
        let path = Self::path_for(config_path);
        if fs::metadata(&path).map(|m| m.len() > 512 * 1024).unwrap_or(true) && !path.exists() {
            return Self::default();
        }
        let mut history = fs::read_to_string(path)
            .ok()
            .and_then(|s| if s.len() <= 512 * 1024 { serde_json::from_str::<Self>(&s).ok() } else { None })
            .unwrap_or_default();
        history.truncate();
        history
    }

    /// Persists the history atomically (temp file + rename).
    pub fn save(&self, config_path: &Path) -> Result<(), String> {
        let path = Self::path_for(config_path);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create history dir '{}': {e}", parent.display()))?;
        }
        let mut capped = self.clone();
        capped.truncate();
        let body = serde_json::to_string_pretty(&capped)
            .map_err(|e| format!("failed to serialize session history: {e}"))?;
        crate::persist::atomic_write(&path, format!("{body}\n").as_bytes())
    }

    /// Appends one entry and keeps only the newest [`MAX_SESSION_ENTRIES`].
    pub fn push(&mut self, entry: SessionEntry) {
        self.entries.push(entry);
        self.truncate();
    }

    fn truncate(&mut self) {
        if self.entries.len() > MAX_SESSION_ENTRIES {
            let drain = self.entries.len() - MAX_SESSION_ENTRIES;
            self.entries.drain(..drain);
        }
    }

    /// Loads the history, records `ev`, saves it back and returns the updated history.
    pub fn record_event(
        config_path: &Path,
        ev: &ServerJoinEvent,
        region: &str,
        now_unix: u64,
    ) -> Self {
        let mut history = Self::load(config_path);
        history.push(SessionEntry {
            timestamp_unix: now_unix,
            place_id: ev.place_id,
            region: region.to_string(),
            ip: ev.ip.clone(),
            job_id: ev.job_id.clone(),
            datacenter_id: ev.datacenter_id,
            duration_secs: None,
            left_unix: None,
        });
        let _ = history.save(config_path);
        history
    }

    /// Fills in `duration_secs` on the newest entry when the watched game exits.
    pub fn finalize_last_duration(config_path: &Path, now_unix: u64) {
        let mut history = Self::load(config_path);
        let Some(last) = history.entries.last_mut() else {
            return;
        };
        if last.duration_secs.is_none() {
            last.duration_secs = Some(now_unix.saturating_sub(last.timestamp_unix));
            last.left_unix = Some(now_unix);
            let _ = history.save(config_path);
        }
    }

    /// Writes an empty history file (Clear History button).
    pub fn clear(config_path: &Path) -> Result<(), String> {
        Self::default().save(config_path)
    }

    /// Newest-first slice of up to `n` entries.
    pub fn recent(&self, n: usize) -> Vec<&SessionEntry> {
        self.entries.iter().rev().take(n).collect()
    }

    /// Canonical Roblox share link for a place.
    pub fn rejoin_url(place_id: u64) -> String {
        format!("roblox://experiences/start?placeId={place_id}")
    }
}

/// Case-insensitive filter across region, place ID and server IP.
/// An empty/whitespace query returns every entry unchanged.
pub fn filter_sessions(entries: &[SessionEntry], query: &str) -> Vec<SessionEntry> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return entries.to_vec();
    }
    entries
        .iter()
        .filter(|e| {
            e.region.to_ascii_lowercase().contains(&q)
                || e.ip.to_ascii_lowercase().contains(&q)
                || e.job_id.to_ascii_lowercase().contains(&q)
                || e.place_id.is_some_and(|p| p.to_string().contains(&q))
        })
        .cloned()
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionStats {
    pub total_sessions: usize,
    pub total_play_secs: u64,
    pub by_region: std::collections::BTreeMap<String, u64>,
}

pub fn summarize_sessions(entries: &[SessionEntry]) -> SessionStats {
    let mut stats = SessionStats { total_sessions: entries.len(), ..Default::default() };
    for entry in entries {
        let secs = entry.duration_secs.unwrap_or(0);
        stats.total_play_secs += secs;
        let key = if entry.region.trim().is_empty() { "Unknown".to_string() } else { entry.region.clone() };
        *stats.by_region.entry(key).or_default() += secs;
    }
    stats
}

fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

pub fn export_sessions_csv(entries: &[SessionEntry]) -> String {
    let mut out = String::from("timestamp_unix,place_id,region,ip,job_id,datacenter_id,duration_secs,left_unix\n");
    for e in entries {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{}\n",
            e.timestamp_unix,
            e.place_id.map(|v| v.to_string()).unwrap_or_default(),
            csv_field(&e.region),
            csv_field(&e.ip),
            csv_field(&e.job_id),
            e.datacenter_id.map(|v| v.to_string()).unwrap_or_default(),
            e.duration_secs.map(|v| v.to_string()).unwrap_or_default(),
            e.left_unix.map(|v| v.to_string()).unwrap_or_default(),
        ));
    }
    out
}

pub fn export_sessions_json(entries: &[SessionEntry]) -> Result<String, String> {
    let mut body = serde_json::to_string_pretty(entries)
        .map_err(|e| format!("failed to serialize session history: {e}"))?;
    body.push('\n');
    Ok(body)
}

/// Bounded offline scan of local `*_Player_*.log` files for join/leave history (no chat payloads).
pub fn import_player_logs(logs_dir: &Path, max_files: usize, max_bytes_per_file: u64) -> Vec<SessionEntry> {
    let Ok(read_dir) = fs::read_dir(logs_dir) else {
        return Vec::new();
    };
    let mut files: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_ascii_lowercase();
        if !path.is_file() || !name.contains("player") || !name.ends_with(".log") || name.contains("crashhandler") {
            continue;
        }
        let modified = entry.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        files.push((modified, path));
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.truncate(max_files);

    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (modified, path) in files.into_iter().rev() {
        let Ok(bytes) = fs::read(&path) else { continue };
        let slice = if bytes.len() as u64 > max_bytes_per_file {
            &bytes[bytes.len() - max_bytes_per_file as usize..]
        } else {
            &bytes[..]
        };
        let content = String::from_utf8_lossy(slice);
        let join_unix = modified
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut watcher = crate::watcher::WatcherState::new(SystemTime::UNIX_EPOCH);
        let mut last_index: Option<usize> = None;
        for line in content.lines() {
            if let Some(ev) = watcher.feed_line(line) {
                let region = crate::watcher::lookup_static_ip_region(&ev.ip).unwrap_or("Unknown").to_string();
                let key = (ev.job_id.clone(), ev.ip.clone());
                if seen.insert(key) {
                    out.push(SessionEntry {
                        timestamp_unix: join_unix,
                        place_id: ev.place_id,
                        region,
                        ip: ev.ip,
                        job_id: ev.job_id,
                        datacenter_id: ev.datacenter_id,
                        duration_secs: None,
                        left_unix: None,
                    });
                    last_index = Some(out.len() - 1);
                }
            } else if crate::watcher::is_disconnect_line(line)
                && let Some(idx) = last_index
                && out[idx].left_unix.is_none()
            {
                out[idx].left_unix = Some(join_unix);
                out[idx].duration_secs = Some(0);
            }
        }
    }
    out.sort_by_key(|e| e.timestamp_unix);
    out.truncate(MAX_SESSION_ENTRIES);
    out
}

/// Formats a Unix timestamp as `YYYY-MM-DD HH:MM` (UTC) without extra dependencies.
pub fn format_utc(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        secs / 3600,
        (secs % 3600) / 60
    )
}

/// Howard Hinnant's civil-from-days algorithm (`days` since 1970-01-01).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Formats a session duration for the history table.
pub fn format_duration(secs: Option<u64>) -> String {
    let Some(secs) = secs else {
        return "—".to_string();
    };
    if secs >= 3_600 {
        format!("{}h {:02}m", secs / 3_600, (secs % 3_600) / 60)
    } else if secs >= 60 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ruststrap_history_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample(i: u64) -> ServerJoinEvent {
        ServerJoinEvent {
            job_id: format!("job-{i}"),
            place_id: Some(1000 + i),
            datacenter_id: Some(i),
            ip: format!("128.116.155.{}", (i % 250) + 1),
        }
    }

    #[test]
    fn ring_buffer_caps_at_twenty_and_persists() {
        let dir = temp_dir("ring");
        let cfg = dir.join("config.toml");
        let total = MAX_SESSION_ENTRIES as u64 + 5;
        for i in 0..total {
            SessionHistory::record_event(&cfg, &sample(i), "Singapore, SG", 1_700_000_000 + i);
        }

        let loaded = SessionHistory::load(&cfg);
        assert_eq!(loaded.entries.len(), MAX_SESSION_ENTRIES);
        // Oldest 5 were dropped; newest is the last written.
        assert_eq!(loaded.entries.first().unwrap().job_id, "job-5");
        assert_eq!(loaded.entries.last().unwrap().job_id, format!("job-{}", total - 1));
        assert_eq!(loaded.entries.last().unwrap().place_id, Some(1000 + total - 1));

        let recent = loaded.recent(3);
        assert_eq!(recent.len(), 3);
        assert_eq!(recent[0].job_id, format!("job-{}", total - 1));
        assert_eq!(recent[2].job_id, format!("job-{}", total - 3));

        // Duration finalization only touches the newest entry once.
        SessionHistory::finalize_last_duration(&cfg, 1_700_000_000 + total - 1 + 900);
        let after = SessionHistory::load(&cfg);
        assert_eq!(after.entries.last().unwrap().duration_secs, Some(900));
        SessionHistory::finalize_last_duration(&cfg, 1_700_000_000 + total - 1 + 5000);
        assert_eq!(
            SessionHistory::load(&cfg).entries.last().unwrap().duration_secs,
            Some(900)
        );

        // Persisted JSON is valid and re-parseable directly.
        let raw = fs::read_to_string(SessionHistory::path_for(&cfg)).unwrap();
        let parsed: SessionHistory = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed.entries.len(), MAX_SESSION_ENTRIES);

        // Clear empties it.
        SessionHistory::clear(&cfg).unwrap();
        assert!(SessionHistory::load(&cfg).entries.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupted_history_file_loads_as_empty() {
        let dir = temp_dir("corrupt");
        let cfg = dir.join("config.toml");
        fs::write(SessionHistory::path_for(&cfg), "{ not json").unwrap();
        assert!(SessionHistory::load(&cfg).entries.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejoin_url_and_formatters_are_valid() {
        assert_eq!(
            SessionHistory::rejoin_url(286090429),
            "roblox://experiences/start?placeId=286090429"
        );
        assert_eq!(format_utc(0), "1970-01-01 00:00");
        assert_eq!(format_utc(1_700_000_000), "2023-11-14 22:13");
        assert_eq!(format_duration(None), "—");
        assert_eq!(format_duration(Some(45)), "45s");
        assert_eq!(format_duration(Some(125)), "2m 05s");
        assert_eq!(format_duration(Some(3_725)), "1h 02m");
    }

    #[test]
    fn history_filter_matches_region_place_and_ip() {
        let entries = vec![
            SessionEntry {
                timestamp_unix: 1,
                place_id: Some(286090429),
                region: "Singapore, SG".into(),
                ip: "128.116.155.10".into(),
                job_id: "j1".into(),
                datacenter_id: None,
                duration_secs: None,
                left_unix: None,
            },
            SessionEntry {
                timestamp_unix: 2,
                place_id: Some(10449761463),
                region: "Dallas, US".into(),
                ip: "128.116.46.33".into(),
                job_id: "j2".into(),
                datacenter_id: None,
                duration_secs: None,
                left_unix: None,
            },
        ];

        // Empty / whitespace query returns everything.
        assert_eq!(filter_sessions(&entries, "").len(), 2);
        assert_eq!(filter_sessions(&entries, "   ").len(), 2);

        // Region, case-insensitive, partial.
        let by_region = filter_sessions(&entries, "dallas");
        assert_eq!(by_region.len(), 1);
        assert_eq!(by_region[0].job_id, "j2");

        // Place ID substring.
        let by_place = filter_sessions(&entries, "2860");
        assert_eq!(by_place.len(), 1);
        assert_eq!(by_place[0].job_id, "j1");

        // IP octet substring.
        let by_ip = filter_sessions(&entries, "155.10");
        assert_eq!(by_ip.len(), 1);
        assert_eq!(by_ip[0].ip, "128.116.155.10");

        // No match.
        assert!(filter_sessions(&entries, "tokyo").is_empty());
        // Job ID filter.
        assert_eq!(filter_sessions(&entries, "j2").len(), 1);
    }

    #[test]
    fn csv_export_escapes_quotes_commas_and_newlines() {
        let entries = vec![SessionEntry {
            timestamp_unix: 10,
            place_id: Some(42),
            region: "Dallas, \"North\"\nUS".into(),
            ip: "128.116.1.1".into(),
            job_id: "job,1".into(),
            datacenter_id: Some(7),
            duration_secs: Some(60),
            left_unix: Some(70),
        }];
        let csv = export_sessions_csv(&entries);
        assert!(csv.starts_with("timestamp_unix,"));
        assert!(csv.contains("\"Dallas, \"\"North\"\"\nUS\""));
        assert!(csv.contains("\"job,1\""));
        let json = export_sessions_json(&entries).unwrap();
        let parsed: Vec<SessionEntry> = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, entries);
    }

    #[test]
    fn stats_totals_and_region_breakdown_ignore_missing_durations() {
        let entries = vec![
            SessionEntry { timestamp_unix: 1, place_id: Some(1), region: "A".into(), ip: "1".into(), job_id: "j1".into(), datacenter_id: None, duration_secs: Some(60), left_unix: None },
            SessionEntry { timestamp_unix: 2, place_id: Some(2), region: "A".into(), ip: "2".into(), job_id: "j2".into(), datacenter_id: None, duration_secs: Some(30), left_unix: None },
            SessionEntry { timestamp_unix: 3, place_id: Some(3), region: "B".into(), ip: "3".into(), job_id: "j3".into(), datacenter_id: None, duration_secs: None, left_unix: None },
        ];
        let stats = summarize_sessions(&entries);
        assert_eq!(stats.total_sessions, 3);
        assert_eq!(stats.total_play_secs, 90);
        assert_eq!(stats.by_region.get("A"), Some(&90));
        assert_eq!(stats.by_region.get("B"), Some(&0));
    }

    #[test]
    fn log_import_is_bounded_and_skips_chat_payload() {
        let dir = temp_dir("import");
        let log = dir.join("0.752_20261228T000000Z_Player_1_last.log");
        let content = "chat: my secret message\n[FLog::Output] [BloxstrapRPC] {\"command\":\"SetRichPresence\"}\nJoining game 'job-1' place 42\nUDMUX Address = 128.116.155.10, Port = 1234\n[FLog::Network] Disconnected from server\n";
        fs::write(&log, content).unwrap();
        let crash = dir.join("0.752_CrashHandler_1_last.log");
        fs::write(&crash, content).unwrap();
        let entries = import_player_logs(&dir, 20, 512 * 1024);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].place_id, Some(42));
        assert!(entries[0].region.contains("Singapore"));
        assert!(!export_sessions_csv(&entries).contains("secret message"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_history_entries_load_with_defaults() {
        let dir = temp_dir("legacy");
        let cfg = dir.join("config.toml");
        let legacy = r#"{"entries":[{"timestamp_unix":1,"place_id":42,"region":"Dallas, US","ip":"128.116.1.1","job_id":"old","datacenter_id":3,"duration_secs":null}]}"#;
        fs::write(SessionHistory::path_for(&cfg), legacy).unwrap();
        let loaded = SessionHistory::load(&cfg);
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries[0].left_unix, None);
    }
}
