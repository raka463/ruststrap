use crate::config::Config;
use crate::hardware::HardwareInfo;
use crate::watcher;
use std::net::IpAddr;
use std::path::Path;

pub const MAX_DIAGNOSTICS_BYTES: usize = 64 * 1024;

/// Redacts usernames in Windows paths and IP addresses; drops lines containing secret keywords.
pub fn redact_line(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    if ["password", "token", "secret", "authorization", "bearer"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return None;
    }
    let mut out = String::new();
    let mut rest = line;
    loop {
        let lower_rest = rest.to_ascii_lowercase();
        let Some(pos) = lower_rest.find("c:\\users\\") else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..pos]);
        out.push_str("C:\\Users\\<redacted>");
        let after = &rest[pos + "c:\\users\\".len()..];
        match after.find(['\\', '/']) {
            Some(slash) => rest = &after[slash..],
            None => {
                break;
            }
        }
    }
    let mut tokens = Vec::new();
    for token in out.split_whitespace() {
        let trimmed = token.trim_matches(|c: char| !c.is_ascii_hexdigit() && c != '.' && c != ':');
        if trimmed.parse::<IpAddr>().is_ok() {
            tokens.push(token.replace(trimmed, "<redacted-ip>"));
        } else {
            tokens.push(token.to_string());
        }
    }
    Some(tokens.join(" ").chars().take(400).collect())
}

/// Whitelisted, redacted report builder suitable for attaching to an issue.
pub fn build_redacted_diagnostics(cfg: &Config, config_path: &Path, hw: &HardwareInfo) -> String {
    let mut s = String::new();
    s.push_str(&format!("ruststrap v{}\n", env!("CARGO_PKG_VERSION")));
    s.push_str(&format!(
        "language={:?} theme={:?} preset={:?} scale={:.2} density={:?} reduce_animations={}\n",
        cfg.language, cfg.theme, cfg.active_preset, cfg.clamped_ui_scale(), cfg.ui_density, cfg.reduce_animations
    ));
    s.push_str(&format!("cpu={} cores={}/{} cpu_profile={:?}\n", hw.cpu_name, hw.physical_cores, hw.logical_cores, hw.detected_cpu));
    s.push_str(&format!("gpu={} gpu_profile={:?} hybrid={}\n", hw.gpu_name, hw.detected_gpu, hw.is_hybrid_gpu));
    s.push_str(&format!(
        "fps_cap={:?} priority={:?} power_plan={:?} high_perf_gpu={} fso_off={} pcore={}\n",
        cfg.optimizer.fps_cap, cfg.optimizer.process_priority, cfg.optimizer.power_plan,
        cfg.optimizer.high_performance_gpu, cfg.optimizer.disable_fullscreen_optimizations,
        cfg.optimizer.intel_pcore_affinity
    ));
    s.push_str(&format!(
        "mods_enabled={} font_swap={} region_toast={} ipinfo={} discord_rpc={} flags={}\n",
        cfg.mods.enabled, cfg.font_swap.enabled, cfg.watcher.server_region_toast,
        cfg.watcher.ipinfo_fallback, cfg.discord_rpc.enabled, cfg.flags.len()
    ));
    s.push_str("config_path=");
    s.push_str(&redact_line(&config_path.display().to_string()).unwrap_or_else(|| "<redacted>".into()));
    s.push('\n');
    if let Some(status) = watcher::read_status(config_path) {
        s.push_str(&format!("watcher_state={} backend={}\n", status.state, status.backend));
    }
    s.push_str("--- watcher log (redacted, last 50 lines) ---\n");
    let mut count = 0;
    for line in watcher::tail_watcher_log(config_path, 100) {
        if count >= 50 {
            break;
        }
        if let Some(clean) = redact_line(&line) {
            s.push_str(&clean);
            s.push('\n');
            count += 1;
        }
    }
    if s.len() > MAX_DIAGNOSTICS_BYTES {
        s.truncate(MAX_DIAGNOSTICS_BYTES);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_redacts_windows_usernames_ips_and_token_patterns() {
        let line = "path C:\\Users\\Alice\\AppData\\Local\\ruststrap server 128.116.155.10";
        let redacted = redact_line(line).unwrap();
        assert!(!redacted.contains("Alice"));
        assert!(!redacted.contains("128.116.155.10"));
        assert!(redacted.contains("<redacted-ip>"));
        assert!(redact_line("Authorization: Bearer abc").is_none());
        assert!(redact_line("password=hunter2").is_none());
    }

    #[test]
    fn diagnostics_omits_history_secrets_and_server_ids() {
        let dir = std::env::temp_dir().join(format!("ruststrap_diag_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.toml");
        let mut cfg = Config::default();
        cfg.watcher.preferred_region = "PrivateRegion".into();
        let hw = HardwareInfo::default();
        let report = build_redacted_diagnostics(&cfg, &cfg_path, &hw);
        assert!(report.contains("ruststrap v"));
        assert!(!report.contains("PrivateRegion"));
        assert!(!report.contains("session_history"));
        assert!(!report.contains(&dir.display().to_string().replace("C:\\Users\\", "C:\\Users\\")) || report.contains("<redacted>"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn diagnostics_caps_output_size() {
        let dir = std::env::temp_dir().join(format!("ruststrap_diag_cap_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.toml");
        let log_path = watcher::watcher_log_path(&cfg_path);
        let mut body = String::new();
        for i in 0..2000 {
            body.push_str(&format!("[2026-01-01] line {i} {}\n", "x".repeat(120)));
        }
        std::fs::write(&log_path, body).unwrap();
        let report = build_redacted_diagnostics(&Config::default(), &cfg_path, &HardwareInfo::default());
        assert!(report.len() <= MAX_DIAGNOSTICS_BYTES);
        let _ = std::fs::remove_dir_all(dir);
    }
}
