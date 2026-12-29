use crate::cleaner::StateLedger;
use crate::config::{Config, CpuProfile};
use crate::flags::{self, Allowlist};
use crate::font_swap;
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

/// Launch flavor selected by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchTarget {
    Player,
    Studio,
}

/// Inputs needed to prepare and launch Roblox Player or Studio.
pub struct LaunchRequest<'a> {
    pub cfg: &'a Config,
    pub config_path: &'a Path,
    pub allowlist: &'a Allowlist,
    pub install: &'a RobloxInstallation,
    pub hardware: &'a HardwareInfo,
    pub args: &'a [String],
    pub dry_run: bool,
    pub target: LaunchTarget,
}

/// Shared result used by the GUI log and the headless CLI.
#[derive(Debug, Default, Clone)]
pub struct LaunchReport {
    pub lines: Vec<String>,
    pub warnings: Vec<String>,
    pub pid: Option<u32>,
}

/// Launches Player with optimizations or Studio with no Player modifications.
pub fn run_launch(req: LaunchRequest<'_>) -> Result<LaunchReport, String> {
    let mut report = LaunchReport::default();
    let prefix = if req.dry_run { "[dry-run]" } else { "[launch]" };
    let target_name = match req.target {
        LaunchTarget::Player => "RobloxPlayerBeta.exe",
        LaunchTarget::Studio => "RobloxStudioBeta.exe",
    };
    report.lines.push(format!("{prefix} target: {} ({target_name})", req.install.exe_path.display()));
    if !req.args.is_empty() {
        report.lines.push(format!("[args] {}", req.args.join(" ")));
    }
    if req.target == LaunchTarget::Studio {
        report.lines.push("[skip] Player FastFlags, mods, font swap, optimizer, power plan, watcher, and ledger skipped for Studio".into());
        if req.dry_run {
            report.lines.push("[dry-run] spawn RobloxStudioBeta.exe".into());
            return Ok(report);
        }
        let child = req.install.launch(req.args).map_err(|e| {
            report.lines.push(format!("[err] {e}"));
            e
        })?;
        let pid = child.id();
        report.pid = Some(pid);
        report.lines.push(format!("[ok] launched Studio pid {pid}"));
        return Ok(report);
    }
    run_player_inner(req, report)
}

/// Compatibility wrapper for Player callers.
pub fn run_player(req: PlayerLaunchRequest<'_>) -> Result<LaunchReport, String> {
    run_launch(LaunchRequest {
        cfg: req.cfg,
        config_path: req.config_path,
        allowlist: req.allowlist,
        install: req.install,
        hardware: req.hardware,
        args: req.args,
        dry_run: req.dry_run,
        target: LaunchTarget::Player,
    })
}

fn run_player_inner(req: LaunchRequest<'_>, mut report: LaunchReport) -> Result<LaunchReport, String> {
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

    let base_dir = req
        .config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let state_path = base_dir.join("mod_state.json");
    let backup_root = base_dir.join("mod_backups");
    let font_packs_dir = base_dir.join("fonts");
    let font_backup_root = base_dir.join("font_backup");
    let mut reserved = std::collections::BTreeSet::new();
    let mut planned_font_pack: Option<String> = None;
    if req.cfg.font_swap.enabled {
        match req.cfg.font_swap.pack.as_deref() {
            Some(pack) => match font_swap::planned_targets(&font_packs_dir, pack, &req.install.version_dir) {
                Ok(targets) => {
                    reserved = targets;
                    planned_font_pack = Some(pack.to_string());
                }
                Err(e) => {
                    let warning = format!("font pack: {e}");
                    report.lines.push(format!("[warn] {warning}"));
                    report.warnings.push(warning);
                }
            },
            None => {
                let warning = "font swap enabled but no pack selected".to_string();
                report.lines.push(format!("[warn] {warning}"));
                report.warnings.push(warning);
            }
        }
    }

    if req.cfg.mods.enabled {
        let mods_dir = req.cfg.resolve_mods_dir(req.config_path);
        match mods::sync_mods(
            &mods_dir,
            &req.cfg.mods.disabled,
            &reserved,
            &req.install.version_dir,
            &state_path,
            &backup_root,
            req.dry_run,
        ) {
            Ok(rep) if !rep.conflicts.is_empty() => {
                for c in &rep.conflicts {
                    let warning = format!(
                        "mod conflict on '{}': {}",
                        c.relative_path.display(),
                        c.mods.join(", ")
                    );
                    report.lines.push(format!("[warn] {warning}"));
                    report.warnings.push(warning);
                }
                planned_font_pack = None;
            }
            Ok(rep) => {
                report.lines.push(format!(
                    "{} mods: {} copy, {} current, {} restored, {} removed",
                    if req.dry_run { "[dry-run]" } else { "[ok]" },
                    rep.copied,
                    rep.unchanged,
                    rep.restored,
                    rep.removed
                ));
                for w in rep.warnings {
                    report.lines.push(format!("[warn] mods: {w}"));
                    report.warnings.push(format!("mods: {w}"));
                }
            }
            Err(e) => {
                report.lines.push(format!("[warn] mods: {e}"));
                report.warnings.push(format!("mods: {e}"));
                planned_font_pack = None;
            }
        }
    }

    if req.cfg.font_swap.enabled {
        if let Some(pack) = planned_font_pack {
            if req.dry_run {
                report.lines.push(format!("[dry-run] font pack: would apply '{pack}'"));
            } else {
                match font_swap::apply_font_pack(
                    &font_packs_dir,
                    &pack,
                    &req.install.version_dir,
                    &font_backup_root,
                    false,
                ) {
                    Ok(rep) => report.lines.push(format!(
                        "[ok] font pack '{pack}': {} file(s) applied",
                        rep.applied
                    )),
                    Err(e) => {
                        report.lines.push(format!("[warn] font pack: {e}"));
                        report.warnings.push(format!("font pack: {e}"));
                    }
                }
            }
        }
    } else {
        match font_swap::revert_font_pack(&req.install.version_dir, &font_backup_root, req.dry_run) {
            Ok(rep) if rep.reverted > 0 => report.lines.push(format!(
                "{} font pack: {} file(s) reverted",
                if req.dry_run { "[dry-run]" } else { "[ok]" },
                rep.reverted
            )),
            Ok(_) => {}
            Err(e) => {
                report.lines.push(format!("[warn] font revert: {e}"));
                report.warnings.push(format!("font revert: {e}"));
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
