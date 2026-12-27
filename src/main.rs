mod config;
mod flags;
mod mods;
mod optimizer;
mod roblox;

use config::Config;
use std::process::ExitCode;

fn run() -> Result<(), String> {
    let config_path = Config::default_path();
    let (cfg, loaded_from_file) = Config::load(&config_path)?;
    if loaded_from_file {
        println!("[ruststrap] loaded config: {}", config_path.display());
    } else {
        println!(
            "[ruststrap] config '{}' not found, using defaults",
            config_path.display()
        );
    }

    let install = roblox::find_latest()?;
    println!("[ruststrap] found Roblox: {}", install.exe_path.display());

    let flag_report = flags::apply_flags(&install.version_dir, &cfg.flags)?;
    if !flag_report.rejected.is_empty() {
        eprintln!(
            "[ruststrap] skipped non-allowlisted flags: {}",
            flag_report.rejected.join(", ")
        );
    }
    if let Some(path) = flag_report.path {
        println!(
            "[ruststrap] wrote {} allowlisted flag(s) to {}",
            flag_report.written,
            path.display()
        );
    }

    if cfg.mods.enabled {
        let mod_report = mods::mirror_mods(&cfg.mods.dir, &install.version_dir)?;
        if mod_report.copied > 0 || mod_report.skipped > 0 {
            println!(
                "[ruststrap] mods mirrored: {} copied, {} up-to-date",
                mod_report.copied, mod_report.skipped
            );
        }
    }

    for warning in optimizer::apply_prelaunch_optimizations(&install.exe_path, &cfg.optimizer) {
        eprintln!("[ruststrap] warning: {warning}");
    }

    let args = roblox::collect_launch_args(std::env::args().skip(1));
    if roblox::has_protocol_uri(&args) {
        println!("[ruststrap] forwarding roblox-player: protocol args");
    }

    let child = install.launch(&args)?;
    let pid = child.id();
    println!("[ruststrap] launched RobloxPlayerBeta.exe (pid {pid})");

    if let Err(e) = optimizer::set_process_priority(pid, cfg.optimizer.process_priority) {
        eprintln!("[ruststrap] warning: could not set process priority: {e}");
    } else {
        println!(
            "[ruststrap] set process priority to {:?}",
            cfg.optimizer.process_priority
        );
    }

    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("[ruststrap] error: {err}");
            ExitCode::FAILURE
        }
    }
}
