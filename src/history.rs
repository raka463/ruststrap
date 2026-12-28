use crate::watcher::ServerJoinEvent;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Maximum number of locally stored session entries (oldest are dropped first).
pub const MAX_SESSION_ENTRIES: usize = 20;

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

    /// Loads the history file, tolerating a missing or corrupted file.
    pub fn load(config_path: &Path) -> Self {
        let mut history = fs::read_to_string(Self::path_for(config_path))
            .ok()
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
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
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, format!("{body}\n"))
            .map_err(|e| format!("failed to write history '{}': {e}", tmp.display()))?;
        if let Err(e) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("failed to replace '{}': {e}", path.display()));
        }
        Ok(())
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
                || e.place_id.is_some_and(|p| p.to_string().contains(&q))
        })
        .cloned()
        .collect()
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
        for i in 0..25 {
            SessionHistory::record_event(&cfg, &sample(i), "Singapore, SG", 1_700_000_000 + i);
        }

        let loaded = SessionHistory::load(&cfg);
        assert_eq!(loaded.entries.len(), MAX_SESSION_ENTRIES);
        // Oldest 5 were dropped; newest is job-24.
        assert_eq!(loaded.entries.first().unwrap().job_id, "job-5");
        assert_eq!(loaded.entries.last().unwrap().job_id, "job-24");
        assert_eq!(loaded.entries.last().unwrap().place_id, Some(1024));

        let recent = loaded.recent(3);
        assert_eq!(recent.len(), 3);
        assert_eq!(recent[0].job_id, "job-24");
        assert_eq!(recent[2].job_id, "job-22");

        // Duration finalization only touches the newest entry once.
        SessionHistory::finalize_last_duration(&cfg, 1_700_000_000 + 24 + 900);
        let after = SessionHistory::load(&cfg);
        assert_eq!(after.entries.last().unwrap().duration_secs, Some(900));
        SessionHistory::finalize_last_duration(&cfg, 1_700_000_000 + 24 + 5000);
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
            },
            SessionEntry {
                timestamp_unix: 2,
                place_id: Some(10449761463),
                region: "Dallas, US".into(),
                ip: "128.116.46.33".into(),
                job_id: "j2".into(),
                datacenter_id: None,
                duration_secs: None,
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
    }
}
