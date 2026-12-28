#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cleaner;
mod config;
mod flags;
mod hardware;
mod history;
mod i18n;
mod mods;
mod network;
mod optimizer;
mod roblox;
mod ui;
mod watcher;

use config::{Config, CpuProfile};
use flags::Allowlist;
use std::process::ExitCode;

pub(crate) fn run_headless(launch_args: &[String], dry_run: bool) -> Result<(), String> {
    let config_path = Config::default_path();
    let (cfg, loaded) = Config::load(&config_path)?;
    if loaded {
        println!("[ruststrap] loaded config: {}", config_path.display());
    } else {
        println!(
            "[ruststrap] config '{}' not found, using defaults",
            config_path.display()
        );
    }

    let allowlist = Allowlist::load(config_path.parent().filter(|p| !p.as_os_str().is_empty()));
    let install = roblox::find_latest()?;
    println!("[ruststrap] found Roblox: {}", install.exe_path.display());

    let flag_report = flags::apply_flags(&install.version_dir, &cfg.flags, &allowlist, dry_run)?;
    if !flag_report.rejected.is_empty() {
        eprintln!(
            "[ruststrap] skipped non-allowlisted flags: {}",
            flag_report.rejected.join(", ")
        );
    }
    if let Some(path) = flag_report.path {
        let prefix = if dry_run { "[dry-run] would write" } else { "wrote" };
        println!(
            "[ruststrap] {prefix} {} allowlisted flag(s) to {}",
            flag_report.written,
            path.display()
        );
    }

    if cfg.mods.enabled {
        let mods_dir = cfg.resolve_mods_dir(&config_path);
        let mod_report = mods::mirror_mods(&mods_dir, &install.version_dir, dry_run)?;
        if mod_report.copied > 0 || mod_report.skipped > 0 {
            let tag = if dry_run { "mods (dry-run)" } else { "mods mirrored" };
            println!(
                "[ruststrap] {tag}: {} copy, {} up-to-date",
                mod_report.copied, mod_report.skipped
            );
        }
    }

    let pre = optimizer::apply_prelaunch_optimizations(
        &install.exe_path,
        &cfg.optimizer,
        cfg.watcher.server_region_toast,
        dry_run,
    );
    for action in pre.actions {
        println!("[ruststrap] {action}");
    }
    for warning in pre.warnings {
        eprintln!("[ruststrap] warning: {warning}");
    }

    let hw = hardware::HardwareInfo::detect();
    let eff_cpu = hw.effective_cpu(cfg.optimizer.cpu_profile);
    let (prev_power_guid, power_note) =
        optimizer::maybe_switch_power_plan(eff_cpu, cfg.optimizer.power_plan, dry_run);
    if let Some(note) = power_note {
        println!("[ruststrap] {note}");
    }

    if roblox::has_protocol_uri(launch_args) {
        println!("[ruststrap] forwarding roblox-player: protocol args");
    }

    if dry_run {
        println!(
            "[ruststrap] [dry-run] would launch {} (priority: {})",
            install.exe_path.display(),
            cfg.optimizer.process_priority.as_label()
        );
        return Ok(());
    }

    let child = install.launch(launch_args)?;
    let pid = child.id();
    println!("[ruststrap] launched RobloxPlayerBeta.exe (pid {pid})");

    if let Err(e) = optimizer::set_process_priority(pid, cfg.optimizer.process_priority) {
        eprintln!("[ruststrap] warning: could not set process priority: {e}");
    } else {
        println!(
            "[ruststrap] set process priority to {}",
            cfg.optimizer.process_priority.as_label()
        );
    }

    if eff_cpu == CpuProfile::IntelHybrid
        && cfg.optimizer.intel_pcore_affinity
        && let Some(mask) = hw.pcore_affinity_mask
    {
        if let Err(e) = optimizer::set_process_affinity_mask(pid, mask) {
            eprintln!("[ruststrap] warning: could not set P-core affinity: {e}");
        } else {
            println!("[ruststrap] set Intel P-core affinity mask (0x{mask:x})");
        }
    }

    cleaner::StateLedger::record(
        &config_path,
        "launch",
        format!("pid={pid}, cpu={}", eff_cpu.as_label()),
    );

    if cfg.needs_watcher(prev_power_guid.is_some())
        && let Err(e) = watcher::spawn_watcher_subprocess(pid, prev_power_guid.as_deref())
    {
        eprintln!("[ruststrap] warning: could not spawn watcher: {e}");
    }

    Ok(())
}

fn run_verify_flags() -> Result<(), String> {
    let config_path = Config::default_path();
    let (cfg, _) = Config::load(&config_path)?;
    let allowlist = Allowlist::load(config_path.parent().filter(|p| !p.as_os_str().is_empty()));
    let report = flags::verify_flags_from_latest_log(&cfg.flags, &allowlist)?;

    println!("[ruststrap] log: {}", report.log_path.display());
    println!("[ruststrap] accepted ({}):", report.accepted.len());
    for k in &report.accepted {
        println!("  OK  {k}");
    }
    println!("[ruststrap] rejected ({}):", report.rejected.len());
    for (k, reason) in &report.rejected {
        println!("  ERR {k}: {reason}");
    }
    if !report.other_warnings.is_empty() {
        println!("[ruststrap] other flag log warnings:");
        for w in &report.other_warnings {
            println!("  WARN {w}");
        }
    }
    Ok(())
}

#[cfg(all(windows, not(debug_assertions)))]
fn attach_parent_console() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(all(windows, not(debug_assertions))))]
fn attach_parent_console() {}

fn main() -> ExitCode {
    let raw_args: Vec<String> = std::env::args().skip(1).filter(|a| !a.is_empty()).collect();

    if raw_args.iter().any(|a| a == "--register") {
        attach_parent_console();
        return match roblox::register_protocol_handler() {
            Ok(cmd) => {
                println!("[ruststrap] registered roblox-player: -> {cmd}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("[ruststrap] error: {e}");
                ExitCode::FAILURE
            }
        };
    }

    if raw_args.iter().any(|a| a == "--unregister") {
        attach_parent_console();
        return match roblox::unregister_protocol_handler() {
            Ok(()) => {
                println!("[ruststrap] unregistered roblox-player:");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("[ruststrap] error: {e}");
                ExitCode::FAILURE
            }
        };
    }

    if raw_args.iter().any(|a| a == "--verify-flags") {
        attach_parent_console();
        return match run_verify_flags() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("[ruststrap] error: {e}");
                ExitCode::FAILURE
            }
        };
    }

    if raw_args.iter().any(|a| a == "--clean") {
        attach_parent_console();
        let config_path = Config::default_path();
        let (cfg, _) = Config::load(&config_path).unwrap_or_else(|_| (Config::default(), false));
        let dry_run = raw_args.iter().any(|a| a == "--dry-run");
        let rep = cleaner::run_cleanup(cfg.cleaner.min_age_days, dry_run);
        println!(
            "[ruststrap] clean{}: {} file(s), {} dir(s), {} freed",
            if dry_run { " (dry-run)" } else { "" },
            rep.removed_files,
            rep.removed_dirs,
            cleaner::format_bytes(rep.freed_bytes)
        );
        for err in rep.errors {
            eprintln!("[ruststrap] clean error: {err}");
        }
        return ExitCode::SUCCESS;
    }

    if raw_args.iter().any(|a| a == "--test-toast") {
        attach_parent_console();
        let config_path = Config::default_path();
        let (cfg, _) = Config::load(&config_path).unwrap_or_else(|_| (Config::default(), false));
        let _ = watcher::trim_watcher_log(&config_path);
        return match watcher::show_test_toast(cfg.language, &cfg.watcher) {
            Ok(backend) => {
                println!("[ruststrap] test toast dispatched via {backend}");
                watcher::append_watcher_log(
                    &config_path,
                    &format!("test toast dispatched via {backend}"),
                );
                watcher::write_status(
                    &config_path,
                    "matched",
                    "test server popup dispatched",
                    "",
                    backend,
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("[ruststrap] test toast failed: {e}");
                watcher::append_watcher_log(&config_path, &format!("test toast FAILED: {e}"));
                watcher::write_status(&config_path, "error", &e, "", "");
                ExitCode::FAILURE
            }
        };
    }

    if raw_args.iter().any(|a| a == "--watch") {
        let pid = arg_value(&raw_args, "--pid")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        if pid == 0 {
            return ExitCode::FAILURE;
        }
        let revert_guid = arg_value(&raw_args, "--revert-power");
        return match watcher::run_watcher(pid, revert_guid.as_deref()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("[ruststrap] watcher error: {e}");
                ExitCode::FAILURE
            }
        };
    }

    if raw_args.is_empty() || (raw_args.len() == 1 && raw_args[0] == "--ui") {
        let Some(_gui_guard) = acquire_gui_instance_guard() else {
            return ExitCode::SUCCESS;
        };
        let config_path = Config::default_path();
        let open_minimized = raw_args.len() == 1 && raw_args[0] == "--ui";
        return match ui::run_gui(config_path, open_minimized) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                attach_parent_console();
                eprintln!("[ruststrap] gui error: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let dry_run = raw_args.iter().any(|a| a == "--dry-run");
    if dry_run {
        attach_parent_console();
    }
    let launch_args: Vec<String> = raw_args
        .into_iter()
        .filter(|a| a != "--dry-run" && a != "--ui")
        .collect();

    match run_headless(&launch_args, dry_run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("[ruststrap] error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
}

#[cfg(windows)]
struct GuiInstanceGuard(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for GuiInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

/// Prevents duplicate GUI tray icons by acquiring `Local\ruststrap_gui_instance`.
#[cfg(windows)]
fn acquire_gui_instance_guard() -> Option<GuiInstanceGuard> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::core::PCWSTR;

    let name: Vec<u16> = "Local\\ruststrap_gui_instance"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let Ok(handle) = CreateMutexW(None, false, PCWSTR::from_raw(name.as_ptr())) else {
            return Some(GuiInstanceGuard(windows::Win32::Foundation::HANDLE::default()));
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return None;
        }
        Some(GuiInstanceGuard(handle))
    }
}

#[cfg(not(windows))]
fn acquire_gui_instance_guard() -> Option<()> {
    Some(())
}
