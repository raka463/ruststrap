use crate::cleaner;
use crate::config::{Config, PowerPlanMode};
use crate::font_swap;
use crate::mods;
use crate::network;
use crate::optimizer;
use crate::roblox;
use crate::shortcuts;
use crate::startup;
use crate::watcher;
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetStatus {
    Done,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetStep {
    pub name: &'static str,
    pub status: ResetStatus,
    pub detail: String,
}

fn step(name: &'static str, result: Result<String, String>, skipped_if: Option<bool>) -> ResetStep {
    if skipped_if == Some(true) {
        return ResetStep { name, status: ResetStatus::Skipped, detail: "nothing to revert".into() };
    }
    match result {
        Ok(detail) => ResetStep { name, status: ResetStatus::Done, detail },
        Err(detail) => ResetStep { name, status: ResetStatus::Failed, detail },
    }
}

pub fn reset_precondition(roblox_running: bool) -> Result<(), String> {
    if roblox_running {
        Err("Roblox is running — close it before running the reset wizard".into())
    } else {
        Ok(())
    }
}

/// One-click ownership-checked revert of ruststrap integrations, keeping profiles/UI preferences.
pub fn run_full_reset(cfg: &mut Config, config_path: &Path, backup_path: &Path) -> Vec<ResetStep> {
    let mut steps = Vec::new();
    if let Err(e) = reset_precondition(optimizer::is_roblox_running()) {
        return vec![ResetStep { name: "precondition", status: ResetStatus::Failed, detail: e }];
    }
    let base_dir = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let player = roblox::find_latest().ok();

    // Font pack restore.
    steps.push(if let Some(inst) = &player {
        step(
            "font pack",
            font_swap::revert_font_pack(&inst.version_dir, &base_dir.join("font_backup"), false)
                .map(|r| format!("{} file(s) reverted", r.reverted)),
            None,
        )
    } else {
        ResetStep { name: "font pack", status: ResetStatus::Skipped, detail: "Roblox Player not found".into() }
    });

    // Managed mods restore.
    let mods_dir = cfg.resolve_mods_dir(config_path);
    if let Some(inst) = &player {
        let scan = mods::scan_mods(&mods_dir, &BTreeSet::new(), &BTreeSet::new()).ok();
        if let Some(scan) = scan {
            if scan.mods.is_empty() {
                steps.push(ResetStep { name: "mods", status: ResetStatus::Skipped, detail: "no mods found".into() });
            } else {
                let disabled: BTreeSet<String> = scan.mods.iter().map(|m| m.id.clone()).collect();
                steps.push(step(
                    "mods",
                    mods::sync_mods(
                        &mods_dir,
                        &disabled,
                        &BTreeSet::new(),
                        &inst.version_dir,
                        &base_dir.join("mod_state.json"),
                        &base_dir.join("mod_backups"),
                        false,
                    )
                    .map(|r| format!("{} restored, {} removed", r.restored, r.removed)),
                    None,
                ));
            }
        }
    } else {
        steps.push(ResetStep { name: "mods", status: ResetStatus::Skipped, detail: "Roblox Player not found".into() });
    }

    // Roblox XML backup.
    let xml_bak_exists = roblox::roblox_root_dir()
        .map(|root| root.join("GlobalBasicSettings_13.xml.bak").is_file())
        .unwrap_or(false);
    steps.push(step(
        "XML backup",
        cleaner::restore_xml_vault().map(|_| "restored GlobalBasicSettings_13.xml from .bak".to_string()),
        Some(!xml_bak_exists),
    ));

    // Protocol handler.
    steps.push(step("protocol handler", roblox::restore_protocol_handler(&base_dir), None));

    // DNS adapters.
    let adapters = network::backup_adapters(backup_path);
    if adapters.is_empty() {
        steps.push(ResetStep { name: "DNS", status: ResetStatus::Skipped, detail: "no DNS backups".into() });
    } else {
        for adapter in adapters {
            steps.push(step(
                "DNS",
                network::revert_dns_strict(&adapter, backup_path).map(|m| format!("{adapter}: {m}")),
                None,
            ));
        }
    }

    // Power plan.
    let power_backup = base_dir.join("power_backup.json");
    steps.push(if power_backup.is_file() {
        step(
            "power plan",
            optimizer::restore_power_plan_backup(&power_backup).map(|r| match r {
                Some(prev) => format!("restored previous power plan {prev}"),
                None => "power plan changed externally — skipped and backup kept".into(),
            }),
            None,
        )
    } else {
        ResetStep { name: "power plan", status: ResetStatus::Skipped, detail: "no stored power-plan backup".into() }
    });

    // Startup, shortcuts, AUMID.
    steps.push(if startup::is_enabled().unwrap_or(false) {
        step("start with Windows", startup::set_enabled(false).map(|_| "removed Run value".to_string()), None)
    } else {
        ResetStep { name: "start with Windows", status: ResetStatus::Skipped, detail: "not enabled".into() }
    });
    steps.push(step(
        "shortcuts",
        shortcuts::remove_generated(&base_dir.join("shortcuts.json")).map(|n| format!("{n} shortcut(s) removed")),
        Some(!base_dir.join("shortcuts.json").is_file()),
    ));
    steps.push(step(
        "toast AUMID",
        watcher::unregister_toast_aum_id().map(|_| "unregistered ruststrap AUMID".to_string()),
        None,
    ));

    // Persist integration toggles off while preserving profiles/UI/first-run state.
    cfg.mods.enabled = false;
    cfg.font_swap.enabled = false;
    cfg.watcher.server_region_toast = false;
    cfg.watcher.ipinfo_fallback = false;
    cfg.discord_rpc.enabled = false;
    cfg.optimizer.intel_pcore_affinity = false;
    cfg.optimizer.power_plan = PowerPlanMode::Balanced;
    cfg.enforce_borderless_guard();
    steps.push(step(
        "save config",
        cfg.save(config_path).map(|_| "integration toggles saved off; profiles and UI prefs preserved".to_string()),
        None,
    ));
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_refuses_while_roblox_running() {
        assert!(reset_precondition(true).is_err());
        assert!(reset_precondition(false).is_ok());
    }
}
