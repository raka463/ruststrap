use crate::config::{Config, Language, WatcherConfig};
use crate::i18n::{self, Key};
use crate::optimizer;
use crate::roblox;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime};

pub const RUSTSTRAP_AUM_ID: &str = "ruststrap";

/// Parsed server connection event from a Roblox `*_Player_*.log`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerJoinEvent {
    pub job_id: String,
    pub place_id: Option<u64>,
    pub datacenter_id: Option<u64>,
    pub ip: String,
}

/// Parsed opt-in BloxstrapRPC presence update from a Roblox log line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RpcUpdate {
    pub details: Option<String>,
    pub state: Option<String>,
    pub start_unix: Option<u64>,
    pub end_unix: Option<u64>,
}

/// Parses `[BloxstrapRPC] {"command":"SetRichPresence","data":{...}}`; ignores images/unknown data.
pub fn parse_bloxstrap_rpc(line: &str) -> Option<RpcUpdate> {
    if line.len() > 4096 {
        return None;
    }
    let idx = line.find("[BloxstrapRPC]")?;
    let json = line[idx + "[BloxstrapRPC]".len()..].trim();
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    if value.get("command").and_then(|v| v.as_str()) != Some("SetRichPresence") {
        return None;
    }
    let data = value.get("data")?;
    let text = |key: &str| {
        data.get(key)
            .and_then(|v| v.as_str())
            .filter(|s| s.chars().count() <= 128)
            .map(str::to_string)
    };
    let timestamp = |a: &str, b: &str| {
        data.get(a)
            .or_else(|| data.get(b))
            .and_then(|v| v.as_u64())
    };
    let update = RpcUpdate {
        details: text("details"),
        state: text("state"),
        start_unix: timestamp("timeStart", "timestampStart"),
        end_unix: timestamp("timeEnd", "timestampEnd"),
    };
    if update.details.is_none() && update.state.is_none() && update.start_unix.is_none() && update.end_unix.is_none() {
        None
    } else {
        Some(update)
    }
}

/// Stateful log tailer and join-event correlator for `*_Player_*.log`.
#[derive(Debug)]
pub struct WatcherState {
    pub watch_start: SystemTime,
    pub active_log: Option<PathBuf>,
    pub offset: u64,
    /// Incomplete trailing line carried between polls so a line split across two reads
    /// is still matched intact.
    pub line_buf: String,
    pub pending_job_id: Option<String>,
    pub pending_place_id: Option<u64>,
    pub pending_dc_id: Option<u64>,
    pub pending_ip: Option<String>,
    pub last_notified_job_id: Option<String>,
    pub rpc_updates: Vec<RpcUpdate>,
}

impl WatcherState {
    pub fn new(watch_start: SystemTime) -> Self {
        Self {
            watch_start,
            active_log: None,
            offset: 0,
            line_buf: String::new(),
            pending_job_id: None,
            pending_place_id: None,
            pending_dc_id: None,
            pending_ip: None,
            last_notified_job_id: None,
            rpc_updates: Vec::new(),
        }
    }

    fn reset_pending(&mut self) {
        self.pending_job_id = None;
        self.pending_place_id = None;
        self.pending_dc_id = None;
        self.pending_ip = None;
    }

    /// Scans `logs_dir` for the newest `*_Player_*.log`, handles initial EOF seek vs rotation,
    /// and returns any newly completed server join events.
    pub fn poll_dir(&mut self, logs_dir: &Path) -> Vec<ServerJoinEvent> {
        let mut events = Vec::new();
        let Some((newest_time, newest_path)) = find_newest_player_log_with_time(logs_dir) else {
            return events;
        };

        if self.active_log.as_ref() != Some(&newest_path) {
            let is_initial_pick = self.active_log.is_none();
            self.active_log = Some(newest_path.clone());
            self.reset_pending();
            self.line_buf.clear();

            if is_initial_pick {
                let threshold = self
                    .watch_start
                    .checked_sub(Duration::from_secs(2))
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                if newest_time < threshold {
                    self.offset = fs::metadata(&newest_path).map(|m| m.len()).unwrap_or(0);
                } else {
                    self.offset = 0;
                }
            } else {
                // Log rotated to a newer file while watching: read from byte 0.
                self.offset = 0;
            }
        }

        if let Some(path) = self.active_log.as_deref()
            && let Ok(chunk) = read_new_log_bytes(path, &mut self.offset)
        {
            // Reassemble complete lines only; keep any trailing partial line for the next poll.
            self.line_buf.push_str(&chunk);
            if self.line_buf.len() > 512 * 1024 {
                // Never let a pathological single line grow unbounded.
                self.line_buf.clear();
            }
            while let Some(pos) = self.line_buf.find('\n') {
                let line: String = self.line_buf[..pos].trim_end_matches('\r').to_string();
                self.line_buf.drain(..=pos);
                if let Some(ev) = self.feed_line(&line) {
                    events.push(ev);
                }
            }
        }

        events
    }

    /// Feeds a single log line, returning a [`ServerJoinEvent`] only when both a live `JobId`
    /// and a server IP have been correlated (tolerating minor line-order swaps).
    pub fn feed_line(&mut self, line: &str) -> Option<ServerJoinEvent> {
        if let Some(update) = parse_bloxstrap_rpc(line) {
            self.rpc_updates.push(update);
        }
        if is_disconnect_line(line) {
            self.reset_pending();
            self.last_notified_job_id = None;
            return None;
        }

        if let Some(rest) = line.split("Joining game '").nth(1) {
            if let Some(job) = rest.split('\'').next() {
                let job = job.trim().to_string();
                if !job.is_empty() {
                    if self.pending_job_id.as_deref() != Some(job.as_str()) {
                        // New JobId resets pending fields for a fresh join.
                        self.pending_place_id = None;
                        self.pending_dc_id = None;
                        self.pending_ip = None;
                    }
                    self.pending_job_id = Some(job);
                }
            }
            if let Some(place_str) = rest.split("place ").nth(1) {
                let digits: String = place_str
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                self.pending_place_id = digits.parse().ok();
            }
        } else if let Some(rest) = line.split("DatacenterId=").nth(1) {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(dc) = digits.parse::<u64>() {
                self.pending_dc_id = Some(dc);
            }
        } else if let Some(ip) = extract_server_ip_from_line(line) {
            self.pending_ip = Some(ip);
        }

        if let (Some(job_id), Some(ip)) = (&self.pending_job_id, &self.pending_ip)
            && self.last_notified_job_id.as_deref() != Some(job_id.as_str())
        {
            let ev = ServerJoinEvent {
                job_id: job_id.clone(),
                place_id: self.pending_place_id,
                datacenter_id: self.pending_dc_id,
                ip: ip.clone(),
            };
            self.last_notified_job_id = Some(job_id.clone());
            self.pending_ip = None;
            return Some(ev);
        }

        None
    }
}

/// Returns true only for real session teardown lines.
///
/// IMPORTANT: Roblox logs `[FLog::SessionTransitionFSM]` lines *during a normal join*
/// ("Sent app session success.", "Session history: IASP", "Entered play session.") between
/// the `Joining game '...'` line and the `UDMUX Address` line. Treating every
/// `SessionTransitionFSM` line (or a bare `leave` substring) as a disconnect wiped the
/// pending join and suppressed the server region popup. Only explicit teardown markers count.
pub fn is_disconnect_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("disconnected from")
        || lower.contains("disconnect from")
        || lower.contains("disconnection")
        || lower.contains("lost connection")
        || lower.contains("tearing down")
        || lower.contains("leaveugcgameinternal")
        || lower.contains("game ended")
        || lower.contains("session history: iaspt")
}

fn extract_server_ip_from_line(line: &str) -> Option<String> {
    let ip_candidate = line
        .split("UDMUX Address = ")
        .nth(1)
        .or_else(|| line.split("Connecting to UDMUX server ").nth(1))
        .or_else(|| line.split("Connection accepted from ").nth(1))
        .or_else(|| line.split("Connecting to ").nth(1));

    ip_candidate.and_then(extract_ipv4)
}

/// Registers the custom `ruststrap` AUM_ID for native Windows toasts.
#[cfg(windows)]
pub fn register_toast_aum_id() -> Result<(), String> {
    winrt_toast_reborn::register(RUSTSTRAP_AUM_ID, "ruststrap", None)
        .map_err(|e| format!("toast AUM_ID registration failed: {e}"))
}

#[cfg(not(windows))]
pub fn register_toast_aum_id() -> Result<(), String> {
    Ok(())
}

/// Unregisters the custom `ruststrap` AUM_ID. Missing keys are ignored gracefully.
#[cfg(windows)]
pub fn unregister_toast_aum_id() -> Result<(), String> {
    match winrt_toast_reborn::unregister(RUSTSTRAP_AUM_ID) {
        Ok(()) => Ok(()),
        Err(e) => {
            let msg = e.to_string().to_ascii_lowercase();
            if msg.contains("cannot find") || msg.contains("not found") {
                Ok(())
            } else {
                Err(format!("toast AUM_ID unregister failed: {e}"))
            }
        }
    }
}

#[cfg(not(windows))]
pub fn unregister_toast_aum_id() -> Result<(), String> {
    Ok(())
}

/// Spawns a detached headless `ruststrap.exe --watch --pid <pid> [--revert-power <guid>]`.
pub fn spawn_watcher_subprocess(pid: u32, revert_power_guid: Option<&str>) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("failed to locate ruststrap.exe for watcher: {e}"))?;
    let mut cmd = Command::new(exe);
    cmd.arg("--watch").arg("--pid").arg(pid.to_string());
    if let Some(guid) = revert_power_guid {
        cmd.arg("--revert-power").arg(guid);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }

    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to spawn watcher subprocess: {e}"))
}

/// Current Unix time in seconds (best-effort, zero if the clock predates 1970).
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Maximum size `watcher.log` may reach before the oldest lines are trimmed.
pub const WATCHER_LOG_MAX_BYTES: usize = 256 * 1024;

/// `watcher.log` beside `config.toml` (capped locally; no telemetry).
pub fn watcher_log_path(config_path: &Path) -> PathBuf {
    config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|d| d.join("watcher.log"))
        .unwrap_or_else(|| PathBuf::from("watcher.log"))
}

/// Local, atomically written watcher status for the GUI (Live Watcher Status pill).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WatcherStatus {
    /// `idle` | `watching` | `matched` | `error`
    pub state: String,
    pub detail: String,
    pub log_name: String,
    pub backend: String,
    pub updated_unix: u64,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub place_id: Option<u64>,
    #[serde(default)]
    pub job_id: String,
    #[serde(default)]
    pub joined_unix: u64,
}

/// `watcher_status.json` beside `config.toml`.
pub fn status_path(config_path: &Path) -> PathBuf {
    config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|d| d.join("watcher_status.json"))
        .unwrap_or_else(|| PathBuf::from("watcher_status.json"))
}

/// Atomically writes the current watcher status snapshot for the GUI to read.
pub fn write_status(
    config_path: &Path,
    state: &str,
    detail: &str,
    log_name: &str,
    backend: &str,
) {
    let status = WatcherStatus {
        state: state.to_string(),
        detail: detail.to_string(),
        log_name: log_name.to_string(),
        backend: backend.to_string(),
        updated_unix: unix_now(),
        region: String::new(),
        place_id: None,
        job_id: String::new(),
        joined_unix: 0,
    };
    let path = status_path(config_path);
    let _ = crate::persist::atomic_write_json(&path, &status);
}

/// Updates the current status snapshot with the newly joined server's region/job metadata.
pub fn write_region_status(config_path: &Path, region: &str, place_id: Option<u64>, job_id: &str) {
    let mut status = read_status(config_path).unwrap_or_default();
    status.region = region.to_string();
    status.place_id = place_id;
    status.job_id = job_id.to_string();
    status.joined_unix = unix_now();
    status.updated_unix = status.joined_unix;
    let _ = crate::persist::atomic_write_json(&status_path(config_path), &status);
}

/// Reads the last watcher status snapshot, if any.
pub fn read_status(config_path: &Path) -> Option<WatcherStatus> {
    fs::read_to_string(status_path(config_path))
        .ok()
        .and_then(|s| serde_json::from_str::<WatcherStatus>(&s).ok())
}

/// Index of the first byte to keep so the file stays within `max_bytes`, starting on a
/// clean line boundary. Returns 0 when nothing needs trimming.
pub(crate) fn keep_tail_start(bytes: &[u8], max_bytes: usize) -> usize {
    if bytes.len() <= max_bytes {
        return 0;
    }
    let mut start = bytes.len() - max_bytes;
    if let Some(rel) = bytes[start..].iter().position(|b| *b == b'\n') {
        start += rel + 1;
    }
    start
}

/// Trims `watcher.log` to at most [`WATCHER_LOG_MAX_BYTES`] on a line boundary.
/// Returns the number of bytes removed (0 when already within the cap).
pub fn trim_watcher_log(config_path: &Path) -> u64 {
    let path = watcher_log_path(config_path);
    let Ok(bytes) = fs::read(&path) else {
        return 0;
    };
    if bytes.len() <= WATCHER_LOG_MAX_BYTES {
        return 0;
    }
    let start = keep_tail_start(&bytes, WATCHER_LOG_MAX_BYTES);
    let removed = start as u64;
    let tmp = path.with_extension("log.tmp");
    if fs::write(&tmp, &bytes[start..]).is_ok() && fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
    removed
}

/// Appends a timestamped line to `watcher.log`, keeping only the newest 200 lines and
/// never letting the file exceed [`WATCHER_LOG_MAX_BYTES`].
pub fn append_watcher_log(config_path: &Path, line: &str) {
    const MAX_LINES: usize = 200;
    let path = watcher_log_path(config_path);
    let mut lines: Vec<String> = fs::read_to_string(&path)
        .map(|s| s.lines().map(str::to_string).collect())
        .unwrap_or_default();
    lines.push(format!("[{}] {line}", crate::history::format_utc(unix_now())));
    if lines.len() > MAX_LINES {
        let drain = lines.len() - MAX_LINES;
        lines.drain(..drain);
    }
    let mut body = format!("{}\n", lines.join("\n"));
    if body.len() > WATCHER_LOG_MAX_BYTES {
        let start = keep_tail_start(body.as_bytes(), WATCHER_LOG_MAX_BYTES);
        body = String::from_utf8_lossy(&body.as_bytes()[start..]).into_owned();
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("log.tmp");
    if fs::write(&tmp, body).is_ok() && fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

/// Returns the last `n` lines of `watcher.log` (used by Copy Diagnostics and the log view).
pub fn tail_watcher_log(config_path: &Path, n: usize) -> Vec<String> {
    let raw = fs::read_to_string(watcher_log_path(config_path)).unwrap_or_default();
    let lines: Vec<String> = raw.lines().map(str::to_string).collect();
    let start = lines.len().saturating_sub(n);
    lines[start..].to_vec()
}

/// Shows a sample server-region toast (Test Popup button), using the exact same toast
/// pipeline as real joins. Returns the backend that accepted it (`ruststrap` or `powershell`).
/// Callers persist result in [`WatcherStatus`] so GUI and CLI expose delivery state.
pub fn show_test_toast(lang: Language, cfg: &WatcherConfig) -> Result<&'static str, String> {
    let region = if cfg.preferred_region.trim().is_empty() {
        "Singapore, SG"
    } else {
        cfg.preferred_region.trim()
    };
    let title = format_toast_title(lang, region, &cfg.preferred_region);
    let body = format_toast_body(lang, Some(286090429), Some(412), "128.116.155.10");
    let backend = show_toast(&title, &body, cfg.silent_toast)?;
    Ok(backend)
}

/// Runs the headless watcher loop until `pid` exits, then reverts power plan if requested.
struct DiscordIpc {
    file: fs::File,
}

impl DiscordIpc {
    fn connect(client_id: &str) -> Option<Self> {
        for i in 0..10 {
            let path = format!(r"\\.\pipe\discord-ipc-{i}");
            if let Ok(file) = fs::OpenOptions::new().read(true).write(true).open(&path) {
                let mut ipc = Self { file };
                let hello = serde_json::json!({ "v": 1, "client_id": client_id }).to_string();
                if ipc.write_frame(0, &hello).is_ok() {
                    return Some(ipc);
                }
            }
        }
        None
    }

    fn write_frame(&mut self, opcode: u32, json: &str) -> std::io::Result<()> {
        use std::io::Write;
        let bytes = json.as_bytes();
        if bytes.len() > 4096 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "frame too large"));
        }
        self.file.write_all(&opcode.to_le_bytes())?;
        self.file.write_all(&(bytes.len() as u32).to_le_bytes())?;
        self.file.write_all(bytes)?;
        self.file.flush()
    }

    fn set_activity(
        &mut self,
        pid: u32,
        details: Option<&str>,
        state: Option<&str>,
        start_unix: Option<u64>,
        end_unix: Option<u64>,
    ) -> std::io::Result<()> {
        let mut activity = serde_json::Map::new();
        if let Some(d) = details.filter(|s| !s.is_empty()) {
            activity.insert("details".into(), serde_json::Value::String(d.chars().take(128).collect()));
        }
        if let Some(s) = state.filter(|s| !s.is_empty()) {
            activity.insert("state".into(), serde_json::Value::String(s.chars().take(128).collect()));
        }
        let mut timestamps = serde_json::Map::new();
        if let Some(s) = start_unix.filter(|v| *v > 0) {
            timestamps.insert("start".into(), serde_json::Value::from(s));
        }
        if let Some(e) = end_unix.filter(|v| *v > 0) {
            timestamps.insert("end".into(), serde_json::Value::from(e));
        }
        if !timestamps.is_empty() {
            activity.insert("timestamps".into(), serde_json::Value::Object(timestamps));
        }
        if activity.is_empty() {
            return Ok(());
        }
        let payload = serde_json::json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": pid, "activity": activity },
            "nonce": "ruststrap"
        })
        .to_string();
        self.write_frame(1, &payload)
    }
}

#[allow(clippy::too_many_arguments)]
fn update_discord(
    discord: &mut Option<DiscordIpc>,
    pid: u32,
    client_id: Option<&str>,
    details: Option<&str>,
    state: Option<&str>,
    start_unix: Option<u64>,
    end_unix: Option<u64>,
) {
    let Some(client_id) = client_id else { return };
    if discord.is_none() {
        *discord = DiscordIpc::connect(client_id);
    }
    if let Some(client) = discord.as_mut()
        && client.set_activity(pid, details, state, start_unix, end_unix).is_err()
    {
        *discord = None;
    }
}

pub fn run_watcher(pid: u32, revert_power_guid: Option<&str>) -> Result<(), String> {
    let config_path = Config::default_path();
    let (cfg, _) = Config::load(&config_path).unwrap_or_else(|_| (Config::default(), false));

    let _ = trim_watcher_log(&config_path);
    let logs_dir = roblox::logs_dir().ok();
    let mut ip_cache: BTreeMap<String, String> = BTreeMap::new();
    let mut state = WatcherState::new(SystemTime::now());
    let logs_label = logs_dir
        .as_ref()
        .map(|d| d.display().to_string())
        .unwrap_or_else(|| "NOT FOUND".to_string());
    append_watcher_log(
        &config_path,
        &format!(
            "watcher started (pid {pid}, popup={}, silent={}, logs={logs_label})",
            cfg.watcher.server_region_toast, cfg.watcher.silent_toast
        ),
    );

    let rpc_client_id = option_env!("RUSTSTRAP_DISCORD_CLIENT_ID");
    let mut discord: Option<DiscordIpc> = None;

    if !cfg.watcher.server_region_toast && !cfg.discord_rpc.enabled {
        write_status(&config_path, "idle", "server popup is off", "", "");
    } else if logs_dir.is_none() {
        append_watcher_log(&config_path, "ERROR Roblox logs folder not found");
        write_status(&config_path, "error", "Roblox logs folder not found", "", "");
    } else {
        write_status(&config_path, "watching", "waiting for Roblox player log", "", "");
    }

    let mut last_attached: Option<PathBuf> = None;
    let mut current_log_name = String::new();

    while is_process_running(pid) {
        if (cfg.watcher.server_region_toast || cfg.discord_rpc.enabled)
            && let Some(dir) = logs_dir.as_deref()
        {
            let events = state.poll_dir(dir);
            if state.active_log != last_attached {
                if let Some(p) = state.active_log.clone() {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    append_watcher_log(
                        &config_path,
                        &format!("attached log {name} (offset={})", state.offset),
                    );
                    write_status(
                        &config_path,
                        "watching",
                        &format!("attached {name}"),
                        &name,
                        "",
                    );
                    current_log_name = name;
                    last_attached = Some(p);
                }
            }
            for ev in events {
                let region = resolve_ip_region(&ev.ip, &cfg.watcher, &mut ip_cache);
                let joined_unix = unix_now();
                crate::history::SessionHistory::record_event(
                    &config_path,
                    &ev,
                    &region,
                    joined_unix,
                );
                append_watcher_log(
                    &config_path,
                    &format!(
                        "join region={region} ip={} place={} job={}",
                        ev.ip,
                        ev.place_id.map(|p| p.to_string()).unwrap_or_else(|| "?".into()),
                        ev.job_id
                    ),
                );
                let title = format_toast_title(cfg.language, &region, &cfg.watcher.preferred_region);
                let body = format_toast_body(cfg.language, ev.place_id, ev.datacenter_id, &ev.ip);
                if cfg.watcher.server_region_toast {
                    match show_toast(&title, &body, cfg.watcher.silent_toast) {
                        Ok(backend) => {
                            append_watcher_log(
                                &config_path,
                                &format!("toast dispatched via {backend}: {title} | {body}"),
                            );
                            write_status(
                                &config_path,
                                "matched",
                                &format!("{region} · {}", ev.ip),
                                &current_log_name,
                                backend,
                            );
                        }
                        Err(e) => {
                            append_watcher_log(&config_path, &format!("toast dispatch FAILED: {e}"));
                            write_status(
                                &config_path,
                                "error",
                                &e,
                                &current_log_name,
                                "",
                            );
                        }
                    }
                } else {
                    write_status(
                        &config_path,
                        "matched",
                        &format!("{region} · {}", ev.ip),
                        &current_log_name,
                        "discord",
                    );
                }
                write_region_status(&config_path, &region, ev.place_id, &ev.job_id);
                if cfg.discord_rpc.enabled {
                    update_discord(
                        &mut discord,
                        pid,
                        rpc_client_id,
                        Some("Playing Roblox"),
                        Some(&region),
                        Some(joined_unix),
                        None,
                    );
                }
            }
            if cfg.discord_rpc.enabled {
                let updates: Vec<RpcUpdate> = state.rpc_updates.drain(..).collect();
                for upd in updates {
                    update_discord(
                        &mut discord,
                        pid,
                        rpc_client_id,
                        upd.details.as_deref(),
                        upd.state.as_deref(),
                        upd.start_unix,
                        upd.end_unix,
                    );
                }
            }
        }

        thread::sleep(Duration::from_millis(450));
    }

    discord.take();
    crate::history::SessionHistory::finalize_last_duration(&config_path, unix_now());
    append_watcher_log(&config_path, &format!("game process {pid} exited; watcher stopping"));
    write_status(&config_path, "idle", "game exited", "", "");

    if let Some(guid) = revert_power_guid {
        let _ = optimizer::set_active_power_plan(guid);
    }

    Ok(())
}

/// Finds the newest `*_Player_*.log` inside `logs_dir`, skipping `CrashHandler`.
fn find_newest_player_log_with_time(logs_dir: &Path) -> Option<(SystemTime, PathBuf)> {
    let entries = fs::read_dir(logs_dir).ok()?;
    let mut best: Option<(SystemTime, PathBuf)> = None;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".log") || !lower.contains("_player_") || lower.contains("crashhandler")
        {
            continue;
        }
        let meta = fs::metadata(&path).ok();
        let stamp = meta
            .and_then(|m| m.modified().ok().or_else(|| m.created().ok()))
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if best.as_ref().is_none_or(|(t, _)| stamp > *t) {
            best = Some((stamp, path));
        }
    }

    best
}

fn read_new_log_bytes(path: &Path, offset: &mut u64) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if len < *offset {
        *offset = 0;
    }
    if len == *offset {
        return Ok(String::new());
    }
    file.seek(SeekFrom::Start(*offset))?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    *offset = len;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn extract_ipv4(s: &str) -> Option<String> {
    let token: String = s
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if token.parse::<Ipv4Addr>().is_ok() {
        Some(token)
    } else {
        None
    }
}

/// Offline-first static lookup table for Roblox `128.116.x.0/24` and legacy/Brazil ranges.
pub fn lookup_static_ip_region(ip: &str) -> Option<&'static str> {
    let addr: Ipv4Addr = ip.parse().ok()?;
    let [a, b, c, _d] = addr.octets();

    // Primary Roblox Autonomous System (128.116.x.0/24)
    if a == 128 && b == 116 {
        return match c {
            // North America - West
            1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 44 => Some("Seattle, US"),
            13 | 14 | 15 | 16 | 17 | 18 | 19 | 20 | 21 | 22 | 63 | 99 | 116 | 117 | 120 => {
                Some("Los Angeles, US")
            }
            23 | 24 | 25 | 26 | 27 | 28 | 29 | 30 | 31 | 32 | 86 | 123 => Some("San Jose, US"),
            // North America - Central & South
            33 | 34 | 35 | 36 | 37 | 38 | 39 | 40 | 95 => Some("Dallas, US"),
            41 | 42 | 43 | 45 | 46 | 47 | 48 | 49 | 50 | 51 | 84 | 115 => Some("Chicago, US"),
            // North America - East
            52 | 53 | 54 | 55 | 56 | 57 | 58 | 59 | 60 | 102 | 124 => Some("Atlanta, US"),
            61 | 62 | 64 | 65 | 66 | 67 | 68 | 69 | 70 | 105 | 119 => Some("Miami, US"),
            71 | 72 | 73 | 74 | 75 | 76 | 77 | 78 | 79 | 80 | 81 | 82 | 83 | 104 => {
                Some("Ashburn, US")
            }
            85 | 87 | 88 | 89 | 90 | 91 | 92 | 93 | 94 | 96 | 97 | 98 | 100 | 101 | 103 => {
                Some("New York, US")
            }
            // Europe
            106 | 107 | 108 | 109 | 110 | 111 | 112 | 113 | 114 | 118 => Some("London, UK"),
            121 | 122 | 125 | 126 => Some("Amsterdam, NL"),
            127 | 128 | 129 | 130 => Some("Paris, FR"),
            131 | 132 | 133 | 134 | 135 | 136 => Some("Frankfurt, DE"),
            137 | 138 | 139 | 140 => Some("Warsaw, PL"),
            // Asia-Pacific & India
            141 | 142 | 143 | 144 => Some("Mumbai, IN"),
            145 | 146 | 147 | 148 | 149 | 150 | 151 | 152 => Some("Tokyo, JP"),
            153 | 154 | 155 | 156 | 157 | 158 | 159 | 160 => Some("Singapore, SG"),
            161 | 162 | 163 | 164 | 165 | 166 => Some("Sydney, AU"),
            167 | 168 | 169 | 170 | 171 | 172 => Some("Hong Kong, HK"),
            // South America
            173..=180 => Some("Sao Paulo, BR"),
            _ => None,
        };
    }

    // Legacy Roblox / Brazil ranges
    if a == 209 && b == 206 {
        return Some("Ashburn, US (legacy)");
    }
    if a == 199 && b == 232 {
        return Some("Chicago, US (legacy)");
    }
    if a == 23 && b == 20 {
        return Some("Ashburn, US (legacy)");
    }
    if a == 177 && b == 54 {
        return Some("Sao Paulo, BR (legacy)");
    }
    if a == 187 && b == 60 {
        return Some("Sao Paulo, BR (legacy)");
    }

    None
}

fn resolve_ip_region(ip: &str, cfg: &WatcherConfig, cache: &mut BTreeMap<String, String>) -> String {
    if let Some(hit) = cache.get(ip) {
        return hit.clone();
    }

    if let Some(static_region) = lookup_static_ip_region(ip) {
        let region = static_region.to_string();
        cache.insert(ip.to_string(), region.clone());
        return region;
    }

    if cfg.ipinfo_fallback
        && let Some(fetched) = fetch_ipinfo_region(ip)
    {
        cache.insert(ip.to_string(), fetched.clone());
        return fetched;
    }

    "Unknown Region".to_string()
}

fn fetch_ipinfo_region(ip: &str) -> Option<String> {
    let addr: Ipv4Addr = ip.parse().ok()?;
    let url = format!("https://ipinfo.io/{addr}/json");
    let script = format!(
        "try {{ (Invoke-RestMethod -Uri '{url}' -TimeoutSec 3) | ConvertTo-Json -Compress }} catch {{ '' }}"
    );

    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let body = String::from_utf8_lossy(&out.stdout);
    let val: serde_json::Value = serde_json::from_str(body.trim()).ok()?;
    let city = val.get("city").and_then(|v| v.as_str()).unwrap_or("").trim();
    let country = val
        .get("country")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    match (city.is_empty(), country.is_empty()) {
        (false, false) => Some(format!("{city}, {country}")),
        (false, true) => Some(city.to_string()),
        (true, false) => Some(country.to_string()),
        (true, true) => None,
    }
}

pub fn format_toast_title(lang: Language, region: &str, preferred: &str) -> String {
    let pref = preferred.trim();
    if !pref.is_empty() && !region.to_ascii_lowercase().contains(&pref.to_ascii_lowercase()) {
        format!("{}: {region}", i18n::t(lang, Key::ToastFarServer))
    } else {
        format!("{}: {region}", i18n::t(lang, Key::ToastServer))
    }
}

pub fn format_toast_body(
    lang: Language,
    place_id: Option<u64>,
    datacenter_id: Option<u64>,
    ip: &str,
) -> String {
    let mut parts = vec![ip.to_string()];
    if let Some(pid) = place_id {
        parts.push(format!("{} {pid}", i18n::t(lang, Key::ToastPlace)));
    }
    if let Some(dc) = datacenter_id {
        parts.push(format!("DC {dc}"));
    }
    parts.join(" · ")
}

#[cfg(windows)]
fn aum_registered(aum_id: &str) -> bool {
    let subkey = format!("Software\\Classes\\AppUserModelId\\{aum_id}");
    crate::optimizer::reg_get_sz(&subkey, Some("DisplayName")).is_some()
}

/// Ordered toast delivery targets. `ruststrap` is preferred once its AUM_ID is registered;
/// Windows PowerShell remains a compatibility fallback for old registrations.
fn toast_target_names(aum_is_registered: bool) -> Vec<&'static str> {
    let mut targets = Vec::with_capacity(2);
    if aum_is_registered {
        targets.push(RUSTSTRAP_AUM_ID);
    }
    targets.push("powershell");
    targets
}

fn actionable_toast_error(detail: impl std::fmt::Display) -> String {
    format!(
        "Windows blocked notification delivery. Open Windows Settings > System > Notifications, enable notifications for ruststrap or Windows PowerShell, then disable Focus assist / Do not disturb. Detail: {detail}"
    )
}

/// Dispatches a native Windows toast. Registers the `ruststrap` AUM_ID on demand, so a
/// popup setting does not depend on protocol-handler registration or a Start-menu shortcut.
/// Falls back to Windows PowerShell only when custom AUM_ID dispatch fails.
#[cfg(windows)]
fn show_toast(title: &str, body: &str, silent: bool) -> Result<&'static str, String> {
    use winrt_toast_reborn::content::audio::{Audio, Sound};
    use winrt_toast_reborn::{Toast, ToastManager};

    let mut toast = Toast::new();
    toast.text1(title).text2(body);
    if silent {
        toast.audio(Audio::new(Sound::None));
    }

    let registered = aum_registered(RUSTSTRAP_AUM_ID) || register_toast_aum_id().is_ok();
    let mut errors = Vec::new();
    for name in toast_target_names(registered) {
        let aum_id = if name == RUSTSTRAP_AUM_ID {
            RUSTSTRAP_AUM_ID
        } else {
            ToastManager::POWERSHELL_AUM_ID
        };
        match ToastManager::new(aum_id).show(&toast) {
            Ok(()) => return Ok(name),
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    Err(actionable_toast_error(errors.join("; ")))
}

#[cfg(not(windows))]
fn show_toast(_title: &str, _body: &str, _silent: bool) -> Result<&'static str, String> {
    Ok("noop")
}

#[cfg(windows)]
fn is_process_running(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            return false;
        };
        let wait = WaitForSingleObject(handle, 0);
        let _ = CloseHandle(handle);
        wait == WAIT_TIMEOUT
    }
}

#[cfg(not(windows))]
fn is_process_running(_pid: u32) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::UNIX_EPOCH;

    fn temp_logs_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ruststrap_watch_test_{tag}_{nanos}"));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn preexisting_old_log_seeks_to_eof_with_zero_toasts() {
        let dir = temp_logs_dir("old_eof");
        let log_path = dir.join("0.600_2026-01-01T00_00_00Z_Player_12345_last.log");
        fs::write(
            &log_path,
            "Joining game 'old-job' place 111\nDatacenterId=10\nUDMUX Address = 128.116.4.3\n",
        )
        .unwrap();

        // Simulate watch_start 10 seconds in the future so the file is older than watch_start - 2s.
        let future_start = SystemTime::now() + Duration::from_secs(10);
        let mut state = WatcherState::new(future_start);
        let events = state.poll_dir(&dir);
        assert!(events.is_empty(), "pre-existing old log must emit 0 toasts");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_join_emits_immediately_and_hops_emit_second_toast() {
        // IP alone without Joining game must not fire.
        let mut isolated = WatcherState::new(SystemTime::now());
        assert!(isolated.feed_line("UDMUX Address = 128.116.4.3").is_none());

        let mut state = WatcherState::new(SystemTime::now());

        // Joining game + UDMUX fires immediately.
        assert!(
            state
                .feed_line("Joining game 'job-A' place 286090429")
                .is_none()
        );
        assert!(state.feed_line("DatacenterId=412").is_none());
        let ev1 = state
            .feed_line("UDMUX Address = 128.116.4.3, Port = 51234")
            .expect("live join should fire immediately");
        assert_eq!(ev1.job_id, "job-A");
        assert_eq!(ev1.place_id, Some(286090429));
        assert_eq!(ev1.datacenter_id, Some(412));
        assert_eq!(ev1.ip, "128.116.4.3");

        // Duplicate IP line for same job-A must not re-fire.
        assert!(
            state
                .feed_line("Connection accepted from 128.116.4.3|51234")
                .is_none()
        );

        // Server hop job-A -> job-B fires 2nd toast.
        assert!(
            state
                .feed_line("Joining game 'job-B' place 999")
                .is_none()
        );
        let ev2 = state
            .feed_line("Connecting to UDMUX server 128.116.153.20:54321")
            .expect("server hop should fire 2nd toast");
        assert_eq!(ev2.job_id, "job-B");
        assert_eq!(ev2.ip, "128.116.153.20");
        assert_eq!(ev2.datacenter_id, None);
    }

    #[test]
    fn disconnect_and_rejoin_same_job_fires_again() {
        let mut state = WatcherState::new(SystemTime::now());
        state.feed_line("Joining game 'job-A' place 123");
        let ev1 = state.feed_line("UDMUX Address = 128.116.4.3").unwrap();
        assert_eq!(ev1.job_id, "job-A");

        // Disconnect clears pending state & last_notified_job_id.
        assert!(state.feed_line("Disconnected from server").is_none());

        state.feed_line("Joining game 'job-A' place 123");
        let ev2 = state
            .feed_line("Connection accepted from 128.116.4.3|50000")
            .expect("rejoining same job after disconnect must notify again");
        assert_eq!(ev2.job_id, "job-A");
    }

    #[test]
    fn rotation_to_newer_player_log_switches_and_fires() {
        let dir = temp_logs_dir("rotate");
        let log1 = dir.join("0.600_Player_1_last.log");
        fs::write(&log1, "Initializing Roblox...\n").unwrap();

        let mut state = WatcherState::new(SystemTime::now());
        assert!(state.poll_dir(&dir).is_empty());

        // Sleep briefly so filesystem mtime is strictly newer on Windows.
        thread::sleep(Duration::from_millis(30));
        let log2 = dir.join("0.601_Player_2_last.log");
        let mut f = File::create(&log2).unwrap();
        writeln!(f, "Joining game 'job-rot' place 777").unwrap();
        writeln!(f, "Connecting to 128.116.132.8:54321").unwrap();
        drop(f);

        let events = state.poll_dir(&dir);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].job_id, "job-rot");
        assert_eq!(events[0].ip, "128.116.132.8");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn static_ip_table_resolves_regions_offline() {
        assert_eq!(lookup_static_ip_region("128.116.4.1"), Some("Seattle, US"));
        assert_eq!(lookup_static_ip_region("128.116.35.9"), Some("Dallas, US"));
        assert_eq!(lookup_static_ip_region("128.116.132.2"), Some("Frankfurt, DE"));
        assert_eq!(lookup_static_ip_region("128.116.155.10"), Some("Singapore, SG"));
        assert_eq!(lookup_static_ip_region("128.116.146.5"), Some("Tokyo, JP"));
        assert_eq!(lookup_static_ip_region("128.116.175.4"), Some("Sao Paulo, BR"));
        assert_eq!(lookup_static_ip_region("177.54.150.1"), Some("Sao Paulo, BR (legacy)"));
        assert_eq!(lookup_static_ip_region("8.8.8.8"), None);
    }

    #[test]
    fn real_roblox_join_sequence_with_session_transition_lines_fires() {
        // Exact line shapes observed in a live `*_Player_*_last.log` (2026-12-28):
        // normal joins log SessionTransitionFSM lines BETWEEN "Joining game" and UDMUX.
        let mut state = WatcherState::new(SystemTime::now());
        let lines = [
            "2026-12-28T04:28:35.889Z,25.889446,0b94,6 [FLog::Output] ! Joining game 'a74668be-4e1b-42a2-a800-712dff8b404f' place 10449761463 at 10.32.38.144",
            "2026-12-28T04:28:35.893Z,25.893435,3450,6 [FLog::SessionTransitionFSM] Sent app session success.",
            "2026-12-28T04:28:35.893Z,25.893435,3450,6 [FLog::SessionTransitionFSM] Session history: IASP",
            "2026-12-28T04:28:35.899Z,25.899416,4668,6 [FLog::SessionTransitionFSM] Entered play session.",
            "2026-12-28T04:28:35.913Z,25.913376,4668,6,Info [DFLog::NetworkClient] Transport selection: useRbxTransportEnabled=true, rccPort=62153, DatacenterId=25817",
            "2026-12-28T04:28:35.913Z,25.913376,4668,7 [FLog::Network] UDMUX Address = 128.116.46.33, Port = 62153 | RCC Server Address = 10.32.38.144, Port = 62153",
            "2026-12-28T04:28:35.974Z,25.974195,07c0,6,Info [DFLog::NetworkClient] Connection accepted from 128.116.46.33|62153",
        ];
        let mut events = Vec::new();
        for line in lines {
            if let Some(ev) = state.feed_line(line) {
                events.push(ev);
            }
        }
        assert_eq!(events.len(), 1, "normal join must fire despite SessionTransitionFSM lines");
        assert_eq!(events[0].job_id, "a74668be-4e1b-42a2-a800-712dff8b404f");
        assert_eq!(events[0].place_id, Some(10_449_761_463));
        assert_eq!(events[0].datacenter_id, Some(25817));
        assert_eq!(events[0].ip, "128.116.46.33");
        assert_eq!(lookup_static_ip_region(&events[0].ip), Some("Chicago, US"));
    }

    #[test]
    fn disconnect_markers_reset_pending_but_normal_logs_do_not() {
        assert!(!is_disconnect_line("[FLog::SessionTransitionFSM] Session history: IASP"));
        assert!(!is_disconnect_line("[FLog::SessionTransitionFSM] Entered play session."));
        assert!(!is_disconnect_line("[DFLog::SignalRCoreError] ID: 1 Disconnected - stop() called"));
        assert!(is_disconnect_line("[FLog::SingleSurfaceApp] leaveUGCGameInternal"));
        assert!(is_disconnect_line("2026-12-28 Disconnected from server"));
        assert!(is_disconnect_line("[FLog::SessionTransitionFSM] Session history: IASPT"));
        assert!(is_disconnect_line("[FLog::SessionTransitionFSM] Tearing down."));

        let mut state = WatcherState::new(SystemTime::now());
        state.feed_line("Joining game 'job-A' place 123");
        state.feed_line("[FLog::SessionTransitionFSM] Tearing down.");
        // Pending join was cleared by the real teardown marker.
        assert!(state.feed_line("UDMUX Address = 128.116.4.3").is_none());
        // Rejoin after teardown still fires.
        state.feed_line("Joining game 'job-A' place 123");
        let ev = state.feed_line("UDMUX Address = 128.116.4.3").expect("rejoin fires");
        assert_eq!(ev.job_id, "job-A");
    }

    #[test]
    fn partial_line_split_across_polls_is_reassembled() {
        let dir = temp_logs_dir("split");
        let log_path = dir.join("0.752_Player_7_last.log");
        fs::write(
            &log_path,
            "Preamble line\nJoining game 'job-split' place 55\nUDMUX Addr",
        )
        .unwrap();

        let mut state = WatcherState::new(SystemTime::now());
        assert!(state.poll_dir(&dir).is_empty(), "partial UDMUX line must not fire yet");

        // Complete the split line in a later write.
        let mut f = fs::OpenOptions::new().append(true).open(&log_path).unwrap();
        writeln!(f, "ess = 128.116.153.20, Port = 4242").unwrap();
        drop(f);

        let events = state.poll_dir(&dir);
        assert_eq!(events.len(), 1, "split line is reassembled on the next poll");
        assert_eq!(events[0].job_id, "job-split");
        assert_eq!(events[0].place_id, Some(55));
        assert_eq!(events[0].ip, "128.116.153.20");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn watcher_log_is_trimmed_to_256kb_on_line_boundary() {
        let dir = temp_logs_dir("logcap");
        let cfg_path = dir.join("config.toml");
        let log_path = watcher_log_path(&cfg_path);
        // Build ~300 KB of clean lines.
        let line = format!("[2026-01-01 00:00] {}\n", "x".repeat(1000));
        let mut big = String::new();
        while big.len() < 300 * 1024 {
            big.push_str(&line);
        }
        big.push_str("[2026-01-01 00:01] NEWEST SENTINEL\n");
        fs::write(&log_path, &big).unwrap();

        let removed = trim_watcher_log(&cfg_path);
        assert!(removed > 40_000, "should drop oldest bytes, removed={removed}");
        let after = fs::read_to_string(&log_path).unwrap();
        assert!(after.len() <= WATCHER_LOG_MAX_BYTES);
        assert!(after.starts_with('['), "must start on a clean line boundary");
        assert!(after.ends_with("NEWEST SENTINEL\n"));

        // Trimming an in-cap file is a no-op.
        assert_eq!(trim_watcher_log(&cfg_path), 0);

        // append_watcher_log also stays under the byte cap and keeps the new line.
        append_watcher_log(&cfg_path, "appended after trim");
        let after2 = fs::read_to_string(&log_path).unwrap();
        assert!(after2.len() <= WATCHER_LOG_MAX_BYTES);
        assert!(after2.contains("appended after trim"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn toast_error_tells_user_how_to_unblock_notifications() {
        let msg = actionable_toast_error("powershell: access denied");
        assert!(msg.contains("Windows Settings > System > Notifications"));
        assert!(msg.contains("Focus assist"));
        assert!(msg.contains("powershell: access denied"));
    }

    #[test]
    fn watcher_status_roundtrip() {
        let dir = temp_logs_dir("status");
        let cfg_path = dir.join("config.toml");
        assert!(read_status(&cfg_path).is_none());

        write_status(&cfg_path, "matched", "Singapore, SG · 128.116.155.10", "0.752_Player_1_last.log", "powershell");
        let st = read_status(&cfg_path).expect("status written");
        assert_eq!(st.state, "matched");
        assert_eq!(st.detail, "Singapore, SG · 128.116.155.10");
        assert_eq!(st.log_name, "0.752_Player_1_last.log");
        assert_eq!(st.backend, "powershell");
        assert!(st.updated_unix > 0);

        write_status(&cfg_path, "idle", "game exited", "", "");
        assert_eq!(read_status(&cfg_path).unwrap().state, "idle");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn toast_targets_use_ruststrap_when_aum_id_registration_succeeds() {
        assert_eq!(toast_target_names(true), vec![RUSTSTRAP_AUM_ID, "powershell"]);
        assert_eq!(toast_target_names(false), vec!["powershell"]);
    }

    #[test]
    fn rpc_parser_accepts_documented_set_rich_presence_fixture() {
        let line = r#"[FLog::Output] [BloxstrapRPC] {"command":"SetRichPresence","data":{"details":"Playing","state":"Lobby","timeStart":1700000000}}"#;
        let upd = parse_bloxstrap_rpc(line).unwrap();
        assert_eq!(upd.details.as_deref(), Some("Playing"));
        assert_eq!(upd.state.as_deref(), Some("Lobby"));
        assert_eq!(upd.start_unix, Some(1_700_000_000));
    }

    #[test]
    fn rpc_parser_ignores_bad_json_unknown_command_oversize_and_long_strings() {
        assert!(parse_bloxstrap_rpc("[BloxstrapRPC] {bad").is_none());
        assert!(parse_bloxstrap_rpc(r#"[BloxstrapRPC] {"command":"SetLaunchData","data":{}}"#).is_none());
        let long = format!("[BloxstrapRPC] {{\"command\":\"SetRichPresence\",\"data\":{{\"details\":\"{}\"}}}}", "x".repeat(129));
        assert!(parse_bloxstrap_rpc(&long).is_none());
        let big = format!("[BloxstrapRPC] {}", "x".repeat(5000));
        assert!(parse_bloxstrap_rpc(&big).is_none());
    }

    #[test]
    fn needs_watcher_ignores_disabled_rpc_and_respects_enabled() {
        let mut cfg = crate::config::Config::default();
        assert!(!cfg.needs_watcher(false));
        cfg.discord_rpc.enabled = true;
        assert!(cfg.needs_watcher(false));
        cfg.discord_rpc.enabled = false;
        cfg.watcher.server_region_toast = true;
        assert!(cfg.needs_watcher(false));
    }
}
