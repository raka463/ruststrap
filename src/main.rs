#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_ui;

use ruststrap::{cleaner, flags, hardware, history, launch, roblox, shell, watcher};

use ruststrap::config::Config;
use ruststrap::flags::Allowlist;
use std::process::ExitCode;

pub(crate) fn run_headless(launch_args: &[String], dry_run: bool, studio: bool) -> Result<(), String> {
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
    let kind = if studio || cfg.prefer_studio {
        roblox::RobloxKind::Studio
    } else {
        roblox::RobloxKind::Player
    };
    let install = roblox::find_latest_for(kind)?;
    println!("[ruststrap] found Roblox: {}", install.exe_path.display());
    if roblox::has_protocol_uri(launch_args) {
        println!("[ruststrap] forwarding roblox-player: protocol args");
    }

    let hw = hardware::HardwareInfo::detect();
    let report = launch::run_launch(launch::LaunchRequest {
        cfg: &cfg,
        config_path: &config_path,
        allowlist: &allowlist,
        install: &install,
        hardware: &hw,
        args: launch_args,
        dry_run,
        target: if kind == roblox::RobloxKind::Studio {
            launch::LaunchTarget::Studio
        } else {
            launch::LaunchTarget::Player
        },
    })?;
    for line in &report.lines {
        println!("[ruststrap] {line}");
    }
    for warning in &report.warnings {
        eprintln!("[ruststrap] warning: {warning}");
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

    if raw_args.iter().any(|a| a == "--rejoin") {
        attach_parent_console();
        let Some(raw) = arg_value(&raw_args, "--rejoin") else {
            eprintln!("[ruststrap] error: --rejoin requires a place ID");
            return ExitCode::FAILURE;
        };
        return match raw.parse::<u64>() {
            Ok(id) if id > 0 => match shell::open_url(&history::SessionHistory::rejoin_url(id)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("[ruststrap] error: {e}");
                    ExitCode::FAILURE
                }
            },
            _ => {
                eprintln!("[ruststrap] error: place ID must be a positive integer");
                ExitCode::FAILURE
            }
        };
    }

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

    let ui_mode = raw_args.is_empty()
        || (raw_args.iter().any(|a| a == "--ui")
            && raw_args.iter().all(|a| a == "--ui" || a == "--minimized"));
    if ui_mode {
        let Some(_gui_guard) = acquire_gui_instance_guard() else {
            return ExitCode::SUCCESS;
        };
        let config_path = Config::default_path();
        let open_minimized = raw_args.iter().any(|a| a == "--minimized")
            || (raw_args.len() == 1 && raw_args[0] == "--ui");
        return match app_ui::run_gui(config_path, open_minimized) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                attach_parent_console();
                eprintln!("[ruststrap] slint gui error: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let dry_run = raw_args.iter().any(|a| a == "--dry-run");
    let studio = raw_args.iter().any(|a| a == "--studio");
    if dry_run {
        attach_parent_console();
    }
    let launch_args: Vec<String> = raw_args
        .into_iter()
        .filter(|a| a != "--dry-run" && a != "--ui" && a != "--studio")
        .collect();

    match run_headless(&launch_args, dry_run, studio) {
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

