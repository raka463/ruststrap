use crate::cleaner::StateLedger;
use crate::config::{Config, CpuProfile};
use crate::flags::{self, Allowlist};
use crate::hardware::HardwareInfo;
use crate::mods;
use crate::optimizer;
use crate::roblox::RobloxInstallation;
use crate::watcher;
use std::path::Path;

/// Inputs needed to prepare and launch Roblox Player.
pub struct PlayerLaunchRequest<'a> {
    pub cfg: &'a Config,
    pub config_path: &'a Path,
    pub allowlist: &'a Allowlist,
    pub install: &'a RobloxInstallation,
    pub hardware: &'a HardwareInfo,
    pub args: &'a [String],
    pub dry_run: bool,
}

/// Shared result used by the GUI log and the headless CLI.
#[derive(Debug, Default, Clone)]
pub struct LaunchReport {
    pub lines: Vec<String>,
    pub warnings: Vec<String>,
    pub pid: Option<u32>,
}

/// Applies allowlisted flags, mods, and optimizer settings, then launches Player when not dry-run.
pub fn run_player(req: PlayerLaunchRequest<'_>) -> Result<LaunchReport, String> {
    let mut report = LaunchReport::default();
    let prefix = if req.dry_run { "[dry-run]" } else { "[launch]" };
    report.lines.push(format!(
        "{prefix} target: {}",
        req.install.exe_path.display()
    ));
    if !req.args.is_empty() {
        report.lines.push(format!("[args] {}", req.args.join(" ")));
    }

    let flag_report = flags::apply_flags(
        &req.install.version_dir,
        &req.cfg.flags,
        req.allowlist,
        req.dry_run,
    )
    .map_err(|e| {
        report.lines.push(format!("[err] flags: {e}"));
        e
    })?;
    if let Some(path) = flag_report.path {
        report.lines.push(format!(
            "{} flags: {} written -> {}",
            if req.dry_run { "[dry-run]" } else { "[ok]" },
            flag_report.written,
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
    } else {
        report.lines.push("[skip] flags: none active".into());
    }
    for blocked in flag_report.rejected {
        report.lines.push(format!("[blocked] {blocked}"));
    }

    if req.cfg.mods.enabled {
        let mods_dir = req.cfg.resolve_mods_dir(req.config_path);
        match mods::mirror_mods(&mods_dir, &req.install.version_dir, req.dry_run) {
            Ok(rep) => report.lines.push(format!(
                "{} mods: {} copy, {} current",
                if req.dry_run { "[dry-run]" } else { "[ok]" },
                rep.copied,
                rep.skipped
            )),
            Err(e) => {
                report.lines.push(format!("[warn] mods: {e}"));
                report.warnings.push(format!("mods: {e}"));
            }
        }
    }

    let borderless_required = req.cfg.watcher.server_region_toast;
    let pre = optimizer::apply_prelaunch_optimizations(
        &req.install.exe_path,
        &req.cfg.optimizer,
        borderless_required,
        req.dry_run,
    );
    report.lines.extend(pre.actions);
    for warning in pre.warnings {
        report.lines.push(format!("[warn] {warning}"));
        report.warnings.push(warning);
    }

    let eff_cpu = req.hardware.effective_cpu(req.cfg.optimizer.cpu_profile);
    let (prev_power_guid, power_note) = optimizer::maybe_switch_power_plan(
        eff_cpu,
        req.cfg.optimizer.power_plan,
        req.dry_run,
    );
    if let Some(note) = power_note {
        report.lines.push(format!("[ok] {note}"));
    }

    if req.dry_run {
        report.lines.push(format!(
            "[dry-run] spawn RobloxPlayerBeta.exe (priority: {})",
            req.cfg.optimizer.process_priority.as_label()
        ));
        return Ok(report);
    }

    let child = req.install.launch(req.args).map_err(|e| {
        report.lines.push(format!("[err] {e}"));
        e
    })?;
    let pid = child.id();
    report.pid = Some(pid);
    report.lines.push(format!("[ok] launched pid {pid}"));

    match optimizer::set_process_priority(pid, req.cfg.optimizer.process_priority) {
        Ok(()) => report.lines.push(format!(
            "[ok] priority: {}",
            req.cfg.optimizer.process_priority.as_label()
        )),
        Err(e) => {
            report.lines.push(format!("[warn] priority: {e}"));
            report.warnings.push(format!("priority: {e}"));
        }
    }

    if eff_cpu == CpuProfile::IntelHybrid
        && req.cfg.optimizer.intel_pcore_affinity
        && let Some(mask) = req.hardware.pcore_affinity_mask
    {
        match optimizer::set_process_affinity_mask(pid, mask) {
            Ok(()) => report
                .lines
                .push(format!("[ok] Intel P-core affinity: 0x{mask:x}")),
            Err(e) => {
                report.lines.push(format!("[warn] affinity: {e}"));
                report.warnings.push(format!("affinity: {e}"));
            }
        }
    }

    StateLedger::record(
        req.config_path,
        "launch",
        format!("pid={pid}, cpu={}", eff_cpu.as_label()),
    );
    if req.cfg.needs_watcher(prev_power_guid.is_some())
        && let Err(e) = watcher::spawn_watcher_subprocess(pid, prev_power_guid.as_deref())
    {
        report.lines.push(format!("[warn] watcher: {e}"));
        report.warnings.push(format!("watcher: {e}"));
    }

    Ok(report)
}
