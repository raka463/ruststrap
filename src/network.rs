use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const PROBE_SAMPLES: usize = 5;
pub const FIREWALL_RULE_NAME: &str = "ruststrap RobloxPlayerBeta";

/// DNS preset options for opt-in switching.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DnsPreset {
    Cloudflare,
    Google,
}

impl DnsPreset {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cloudflare => "Cloudflare (1.1.1.1)",
            Self::Google => "Google (8.8.8.8)",
        }
    }

    pub const fn servers(self) -> (&'static str, &'static str) {
        match self {
            Self::Cloudflare => ("1.1.1.1", "1.0.0.1"),
            Self::Google => ("8.8.8.8", "8.8.4.4"),
        }
    }
}

/// TCP connect probe metrics for a single Roblox endpoint.
#[derive(Debug, Clone)]
pub struct HostProbeResult {
    pub target: String,
    pub dns_ms: Option<f64>,
    pub min_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
    pub failures: usize,
    pub total_samples: usize,
}

/// Active network adapter info.
#[derive(Debug, Clone, Default)]
pub struct AdapterInfo {
    pub name: String,
    pub link_speed: String,
}

/// Parsed subset of `netsh int tcp show global`.
#[derive(Debug, Clone, Default)]
pub struct TcpGlobalState {
    pub autotuning_level: String,
    pub rss_state: String,
    pub autotuning_disabled: bool,
}

/// Complete read-only network diagnostics snapshot.
#[derive(Debug, Clone)]
pub struct NetworkDiagnostics {
    pub www_roblox: HostProbeResult,
    pub assetgame: HostProbeResult,
    pub adapter: Option<AdapterInfo>,
    pub tcp: TcpGlobalState,
    pub firewall_allowed: Option<bool>,
    pub has_dns_backup: bool,
}

/// Stored DNS state for one-click revert.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct AdapterDnsBackup {
    was_dhcp: bool,
    servers: Vec<String>,
}

/// Runs read-only diagnostics (safe to execute on a background thread).
pub fn run_diagnostics(exe_path: Option<&Path>, backup_path: &Path) -> NetworkDiagnostics {
    let www_roblox = probe_host("www.roblox.com", 443, PROBE_SAMPLES);
    let assetgame = probe_host("assetgame.roblox.com", 443, PROBE_SAMPLES);
    let adapter = query_active_adapter();
    let tcp = query_tcp_global();
    let firewall_allowed = exe_path.map(check_firewall_outbound_allowed);
    let has_dns_backup = adapter
        .as_ref()
        .is_some_and(|a| has_backup_for(backup_path, &a.name));

    NetworkDiagnostics {
        www_roblox,
        assetgame,
        adapter,
        tcp,
        firewall_allowed,
        has_dns_backup,
    }
}

fn probe_host(host: &str, port: u16, samples: usize) -> HostProbeResult {
    let target = format!("{host}:{port}");
    let dns_start = Instant::now();
    let resolved = target.to_socket_addrs().ok().and_then(|mut it| it.next());
    let dns_ms = resolved.map(|_| dns_start.elapsed().as_secs_f64() * 1000.0);

    let Some(addr) = resolved else {
        return HostProbeResult {
            target,
            dns_ms: None,
            min_ms: None,
            avg_ms: None,
            max_ms: None,
            jitter_ms: None,
            failures: samples,
            total_samples: samples,
        };
    };

    let mut timings = Vec::with_capacity(samples);
    let mut failures = 0;

    for _ in 0..samples {
        let start = Instant::now();
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(stream) => {
                timings.push(start.elapsed().as_secs_f64() * 1000.0);
                drop(stream);
            }
            Err(_) => failures += 1,
        }
    }

    let (min_ms, avg_ms, max_ms, jitter_ms) = compute_probe_stats(&timings);
    HostProbeResult {
        target,
        dns_ms,
        min_ms,
        avg_ms,
        max_ms,
        jitter_ms,
        failures,
        total_samples: samples,
    }
}

fn compute_probe_stats(timings: &[f64]) -> (Option<f64>, Option<f64>, Option<f64>, Option<f64>) {
    if timings.is_empty() {
        return (None, None, None, None);
    }
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut sum = 0.0;
    for &t in timings {
        if t < min {
            min = t;
        }
        if t > max {
            max = t;
        }
        sum += t;
    }
    let avg = sum / timings.len() as f64;
    let jitter = if timings.len() >= 2 {
        let diff_sum: f64 = timings.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
        Some(diff_sum / (timings.len() - 1) as f64)
    } else {
        Some(0.0)
    };
    (Some(min), Some(avg), Some(max), jitter)
}

fn run_hidden(program: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if stdout.trim().is_empty() {
        Some(stderr)
    } else {
        Some(stdout)
    }
}

fn query_active_adapter() -> Option<AdapterInfo> {
    let script = "$c = Get-NetIPConfiguration | Where-Object { $_.IPv4DefaultGateway } | Select-Object -First 1; \
                  if ($c) { $a = Get-NetAdapter -InterfaceIndex $c.InterfaceIndex -ErrorAction SilentlyContinue; \
                  if ($a) { \"$($a.Name)|$($a.LinkSpeed)\" } }";
    let out = run_hidden("powershell", &["-NoProfile", "-Command", script])?;
    let line = out.lines().find(|l| l.contains('|'))?;
    let (name, speed) = line.split_once('|')?;
    Some(AdapterInfo {
        name: name.trim().to_string(),
        link_speed: speed.trim().to_string(),
    })
}

fn query_tcp_global() -> TcpGlobalState {
    let out = run_hidden("netsh", &["int", "tcp", "show", "global"]).unwrap_or_default();
    parse_netsh_tcp_global(&out)
}

fn parse_netsh_tcp_global(output: &str) -> TcpGlobalState {
    let mut state = TcpGlobalState {
        autotuning_level: "unknown".into(),
        rss_state: "unknown".into(),
        autotuning_disabled: false,
    };

    for line in output.lines() {
        let Some((key, val)) = line.split_once(':') else {
            continue;
        };
        let key_l = key.trim().to_ascii_lowercase();
        let val_t = val.trim().to_string();
        if key_l.contains("auto-tuning level") {
            state.autotuning_disabled = val_t.eq_ignore_ascii_case("disabled");
            state.autotuning_level = val_t;
        } else if key_l.contains("receive-side scaling") {
            state.rss_state = val_t;
        }
    }

    state
}

fn check_firewall_outbound_allowed(_exe_path: &Path) -> bool {
    let rule_arg = format!("name={FIREWALL_RULE_NAME}");
    let out = run_hidden(
        "netsh",
        &["advfirewall", "firewall", "show", "rule", &rule_arg, "dir=out"],
    )
    .unwrap_or_default();
    parse_firewall_rule_exists(&out)
}

fn parse_firewall_rule_exists(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    !lower.contains("no rules match")
        && lower.contains("action:")
        && lower.contains("allow")
}

/// Flushes the Windows DNS resolver cache (no elevation required).
pub fn flush_dns() -> Result<String, String> {
    let mut cmd = Command::new("ipconfig");
    cmd.arg("/flushdns");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd
        .output()
        .map_err(|e| format!("failed to run ipconfig /flushdns: {e}"))?;
    if out.status.success() {
        Ok("DNS cache flushed".into())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Restores TCP Receive Window Auto-Tuning to `normal` (requires UAC).
pub fn restore_tcp_autotuning() -> Result<String, String> {
    run_elevated_cmd("netsh int tcp set global autotuninglevel=normal")?;
    Ok("TCP auto-tuning restored to normal".into())
}

/// Adds an outbound Windows Firewall allow rule for `RobloxPlayerBeta.exe` (requires UAC).
pub fn add_firewall_allow_rule(exe_path: &Path) -> Result<String, String> {
    let cmd = format!(
        "netsh advfirewall firewall delete rule name=\"{FIREWALL_RULE_NAME}\" >nul 2>&1 & \
         netsh advfirewall firewall add rule name=\"{FIREWALL_RULE_NAME}\" dir=out action=allow program=\"{}\" enable=yes",
        exe_path.display()
    );
    run_elevated_cmd(&cmd)?;
    Ok("outbound firewall allow rule added".into())
}

/// Removes the managed outbound Windows Firewall allow rule (requires UAC).
pub fn remove_firewall_allow_rule() -> Result<String, String> {
    let cmd = format!("netsh advfirewall firewall delete rule name=\"{FIREWALL_RULE_NAME}\"");
    run_elevated_cmd(&cmd)?;
    Ok("outbound firewall allow rule removed".into())
}

/// Switches the active adapter's IPv4 DNS to `preset`, saving a backup first (requires UAC).
pub fn set_dns_preset(
    adapter: &str,
    preset: DnsPreset,
    backup_path: &Path,
) -> Result<String, String> {
    ensure_dns_backup(adapter, backup_path)?;
    let (primary, secondary) = preset.servers();
    let esc = adapter.replace('"', "");
    let cmd = format!(
        "netsh interface ipv4 set dnsservers name=\"{esc}\" static {primary} primary validate=no && \
         netsh interface ipv4 add dnsservers name=\"{esc}\" {secondary} index=2 validate=no"
    );
    run_elevated_cmd(&cmd)?;
    Ok(format!("DNS set to {} on {adapter}", preset.label()))
}

/// Reverts the adapter's DNS to the backed-up state (or DHCP if none) (requires UAC).
pub fn revert_dns(adapter: &str, backup_path: &Path) -> Result<String, String> {
    let mut map = load_backups(backup_path);
    let esc = adapter.replace('"', "");
    let backup = map.remove(adapter);

    let cmd = match backup {
        Some(b) if !b.was_dhcp && !b.servers.is_empty() => {
            let mut parts = vec![format!(
                "netsh interface ipv4 set dnsservers name=\"{esc}\" static {} primary validate=no",
                b.servers[0]
            )];
            for (idx, srv) in b.servers.iter().skip(1).enumerate() {
                parts.push(format!(
                    "netsh interface ipv4 add dnsservers name=\"{esc}\" {srv} index={} validate=no",
                    idx + 2
                ));
            }
            parts.join(" && ")
        }
        _ => format!("netsh interface ipv4 set dnsservers name=\"{esc}\" dhcp"),
    };

    run_elevated_cmd(&cmd)?;
    save_backups(backup_path, &map);
    Ok(format!("DNS reverted on {adapter}"))
}

fn has_backup_for(backup_path: &Path, adapter: &str) -> bool {
    load_backups(backup_path).contains_key(adapter)
}

fn ensure_dns_backup(adapter: &str, backup_path: &Path) -> Result<(), String> {
    let mut map = load_backups(backup_path);
    if map.contains_key(adapter) {
        return Ok(());
    }

    let esc_ps = adapter.replace('\'', "''");
    let script = format!(
        "$out = netsh interface ipv4 show dnsservers name='{esc_ps}'; \
         $dhcp = ($out -match 'DHCP').Count -gt 0; \
         $ips = [regex]::Matches(($out -join ' '), '\\b\\d{{1,3}}(\\.\\d{{1,3}}){{3}}\\b') | ForEach-Object {{ $_.Value }}; \
         @{{ was_dhcp = $dhcp; servers = @($ips) }} | ConvertTo-Json -Compress"
    );
    let raw = run_hidden("powershell", &["-NoProfile", "-Command", &script])
        .ok_or_else(|| "failed to read current DNS settings; no changes made".to_string())?;
    let backup = parse_dns_backup(&raw)?;
    map.insert(adapter.to_string(), backup);
    save_backups(backup_path, &map);
    Ok(())
}

fn parse_dns_backup(raw: &str) -> Result<AdapterDnsBackup, String> {
    serde_json::from_str(raw.trim())
        .map_err(|e| format!("failed to parse current DNS settings; no changes made: {e}"))
}

fn load_backups(path: &Path) -> BTreeMap<String, AdapterDnsBackup> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_backups(path: &Path, map: &BTreeMap<String, AdapterDnsBackup>) {
    if map.is_empty() {
        let _ = fs::remove_file(path);
        return;
    }
    if let Ok(json) = serde_json::to_string_pretty(map) {
        let _ = fs::write(path, json);
    }
}

/// Runs a `cmd.exe /c` command with UAC elevation. Only called from explicit button clicks.
#[cfg(windows)]
fn run_elevated_cmd(command_line: &str) -> Result<(), String> {
    let escaped = command_line.replace('\'', "''");
    let script = format!(
        "$p = Start-Process -FilePath 'cmd.exe' -ArgumentList '/c {escaped}' -Verb RunAs -WindowStyle Hidden -Wait -PassThru; \
         if ($null -eq $p) {{ exit 1 }}; exit $p.ExitCode"
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW);
    let status = cmd
        .status()
        .map_err(|e| format!("elevation prompt failed: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("elevated action canceled or failed".into())
    }
}

#[cfg(not(windows))]
fn run_elevated_cmd(_command_line: &str) -> Result<(), String> {
    Err("only supported on Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unreadable_dns_backup_instead_of_assuming_dhcp() {
        assert!(parse_dns_backup("").is_err());
        assert!(parse_dns_backup("not json").is_err());
        assert!(parse_dns_backup(r#"{"was_dhcp":true,"servers":[]}"#).is_ok());
    }

    #[test]
    fn parses_tcp_global_state() {
        let sample = "\
Receive-Side Scaling State          : enabled
Receive Window Auto-Tuning Level    : disabled
";
        let state = parse_netsh_tcp_global(sample);
        assert_eq!(state.rss_state, "enabled");
        assert_eq!(state.autotuning_level, "disabled");
        assert!(state.autotuning_disabled);
    }

    #[test]
    fn computes_probe_latency_and_jitter() {
        let (min, avg, max, jitter) = compute_probe_stats(&[10.0, 20.0, 15.0]);
        assert_eq!(min, Some(10.0));
        assert_eq!(max, Some(20.0));
        assert!((avg.unwrap() - 15.0).abs() < 1e-6);
        assert!((jitter.unwrap() - 7.5).abs() < 1e-6);
    }

    #[test]
    fn parses_firewall_output() {
        assert!(!parse_firewall_rule_exists(
            "No rules match the specified criteria."
        ));
        assert!(parse_firewall_rule_exists(
            "Rule Name: ruststrap\nAction: Allow\n"
        ));
    }
}
