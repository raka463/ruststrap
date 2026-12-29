use ruststrap::config::{Config, FlagValue};
use ruststrap::flags::Allowlist;
use ruststrap::hardware::HardwareInfo;
use ruststrap::launch::{PlayerLaunchRequest, run_player};
use ruststrap::roblox::RobloxInstallation;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ruststrap_launch_flow_{name}_{}_{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn fake_install(dir: &std::path::Path) -> RobloxInstallation {
    let version_dir = dir.join("version-test");
    fs::create_dir_all(&version_dir).unwrap();
    let exe_path = version_dir.join("RobloxPlayerBeta.exe");
    fs::write(&exe_path, b"not run in dry-run").unwrap();
    RobloxInstallation {
        version_dir,
        exe_path,
    }
}

#[test]
fn dry_run_reports_flags_mods_and_optimizer_without_spawning() {
    let dir = temp_dir("dry");
    let version_dir = dir.join("version-test");
    let _ = fake_install(&dir);
    let mods_dir = dir.join("mods");
    fs::create_dir_all(mods_dir.join("skin")).unwrap();
    fs::write(mods_dir.join("skin").join("asset.txt"), b"mod").unwrap();

    let mut cfg = Config::default();
    cfg.mods.dir = mods_dir;
    cfg.optimizer.high_performance_gpu = true;
    cfg.optimizer.disable_fullscreen_optimizations = true;
    cfg.optimizer.fps_cap = Some(120);
    cfg.watcher.server_region_toast = false;
    let allowlist = Allowlist::built_in();
    let install = fake_install(&dir);
    let cfg_path = dir.join("config.toml");
    let hw = HardwareInfo::default();

    let report = run_player(PlayerLaunchRequest {
        cfg: &cfg,
        config_path: &cfg_path,
        allowlist: &allowlist,
        install: &install,
        hardware: &hw,
        args: &[],
        dry_run: true,
    })
    .expect("dry run should succeed");

    let text = report.lines.join("\n");
    assert!(report.pid.is_none());
    assert!(text.contains("[dry-run] target:"));
    assert!(text.contains("flags:"));
    assert!(text.contains("mods:"));
    assert!(text.contains("GPU preference") || text.contains("GpuPreference"));
    assert!(text.contains("FramerateCap=120"));
    assert!(!version_dir.join("ClientSettings/ClientAppSettings.json").exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn blocked_flags_are_reported_not_written() {
    let dir = temp_dir("blocked");
    let install = fake_install(&dir);
    let mut cfg = Config::default();
    cfg.mods.enabled = false;
    cfg.watcher.server_region_toast = false;
    let mut flags = BTreeMap::new();
    flags.insert(
        "DFIntCSGLevelOfDetailSwitchingDistance".to_string(),
        FlagValue::Int(250),
    );
    flags.insert("NotAllowedFlag".to_string(), FlagValue::Bool(true));
    cfg.flags = flags;
    let allowlist = Allowlist::built_in();
    let hw = HardwareInfo::default();

    let report = run_player(PlayerLaunchRequest {
        cfg: &cfg,
        config_path: &dir.join("config.toml"),
        allowlist: &allowlist,
        install: &install,
        hardware: &hw,
        args: &[],
        dry_run: true,
    })
    .expect("dry run should succeed");

    let text = report.lines.join("\n");
    assert!(text.contains("flags: 1 written"), "{text}");
    assert!(text.contains("[blocked] NotAllowedFlag"), "{text}");
    assert!(!install
        .version_dir
        .join("ClientSettings/ClientAppSettings.json")
        .exists());
    let _ = fs::remove_dir_all(dir);
}
