/// User-facing explanation category shown on every setting row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Impact {
    Fps,
    Latency,
    Stability,
    Visual,
}

impl Impact {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Fps => "FPS",
            Self::Latency => "Latency",
            Self::Stability => "Stability",
            Self::Visual => "Visual",
        }
    }
}

/// Whether a setting can be reverted or is intentionally read-only/safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafetyBadge {
    Revertible,
    SafeReadOnly,
    Caution,
}

impl SafetyBadge {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Revertible => "Revertible",
            Self::SafeReadOnly => "Safe read-only",
            Self::Caution => "Review before use",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SettingMeta {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub impacts: &'static [Impact],
    pub safety: SafetyBadge,
}

const FPS: &[Impact] = &[Impact::Fps];
const LAT: &[Impact] = &[Impact::Latency];
const STAB: &[Impact] = &[Impact::Stability];
const VIS: &[Impact] = &[Impact::Visual];
const FPS_LAT: &[Impact] = &[Impact::Fps, Impact::Latency];
const ALL: &[Impact] = &[
    Impact::Fps,
    Impact::Latency,
    Impact::Stability,
    Impact::Visual,
];

const fn revert(id: &'static str, title: &'static str, description: &'static str, impacts: &'static [Impact]) -> SettingMeta {
    SettingMeta { id, title, description, impacts, safety: SafetyBadge::Revertible }
}

const fn readonly(id: &'static str, title: &'static str, description: &'static str, impacts: &'static [Impact]) -> SettingMeta {
    SettingMeta { id, title, description, impacts, safety: SafetyBadge::SafeReadOnly }
}

static CATALOG: &[SettingMeta] = &[
    // Appearance, language, tray
    revert("theme", "Theme", "Choose Dark, Light, or true-black AMOLED colors for the interface.", VIS),
    revert("accent", "Accent", "Choose the highlight color used for buttons, gauges, and focus rings.", VIS),
    revert("ui_density", "Density", "Make rows and spacing compact, standard, or comfortable.", VIS),
    revert("ui_scale", "UI scale", "Scale text and spacing between 0.90x and 1.25x.", VIS),
    revert("crisp_borders", "Crisp borders", "Draw stronger card borders for higher contrast.", VIS),
    revert("reduce_animations", "Reduce animations", "Turn off reveals, transitions, and the live status pulse.", STAB),
    revert("language", "Language", "Change the display language; translations update immediately.", ALL),
    revert("close_to_tray", "Close to tray", "Closing the window hides ruststrap in the tray instead of quitting.", STAB),
    revert("launch_minimized", "Start minimized", "Start ruststrap hidden in the tray when launched with --ui.", STAB),
    // Onboarding
    revert("onboard_gpu", "Use dedicated GPU", "Ask Windows to run Roblox on the high-performance GPU.", FPS_LAT),
    revert("onboard_reduce_lag", "Reduce display lag", "Disable Windows fullscreen optimizations for Roblox when borderless mode is off.", LAT),
    revert("onboard_priority", "Game priority", "Set Roblox process priority to Normal, Above Normal, or High (never Realtime).", FPS_LAT),
    revert("onboard_fps", "FPS limit", "Write a safe framerate cap into Roblox's GlobalBasicSettings XML.", FPS),
    revert("onboard_cpu", "CPU profile", "Describe your CPU type so ruststrap can avoid unsafe power-plan tweaks.", STAB),
    revert("onboard_gpu_profile", "GPU profile", "Describe your GPU type for tailored driver and preset guidance.", STAB),
    revert("onboard_register_uri", "Register web launch handler", "Let roblox-player links launch Roblox through ruststrap.", STAB),
    // Launch / presets
    revert("preset_balanced", "Balanced preset", "Use sensible default tweaks aimed at smooth everyday play.", ALL),
    revert("preset_competitive", "Competitive preset", "Prioritize responsiveness with High priority and a 240 FPS cap.", FPS_LAT),
    revert("preset_laptop", "Battery Saver preset", "Use lower limits and Normal priority to reduce power use.", STAB),
    revert("preset_default", "Reset to Default", "Reset tuning settings to the default profile without touching UI preferences.", ALL),
    // Performance
    revert("cpu_profile", "CPU profile", "Select the CPU architecture profile; Auto uses the detected class.", STAB),
    revert("gpu_profile", "GPU profile", "Select the GPU profile; Auto uses the detected vendor.", STAB),
    revert("power_plan", "Power plan", "Temporarily switch Windows power plan while Roblox runs and revert on exit.", FPS_LAT),
    readonly("x3d_safe_mode", "X3D safe mode", "AMD dual-CCD X3D CPUs keep the Balanced plan so games do not land on the wrong CCD.", STAB),
    revert("process_priority", "Game priority", "Set Roblox priority to Normal, Above Normal, or High while it runs; Realtime is never offered.", FPS_LAT),
    revert("high_performance_gpu", "Use dedicated GPU", "Set Windows' per-app high-performance GPU preference for Roblox.", FPS),
    revert("intel_pcore_affinity", "Prefer P-cores", "Optionally keep Roblox on Intel performance cores; off by default.", FPS_LAT),
    revert("apply_intel_preset", "Apply Intel iGPU preset", "Load allowlisted low-overhead flags for Intel integrated graphics.", VIS),
    revert("open_driver_app", "Open driver app", "Open your GPU vendor's control panel for driver-level settings.", STAB),
    readonly("fps_cap_live", "In-game FPS cap", "Shows the FramerateCap value currently stored in Roblox's XML.", FPS),
    revert("fps_value", "FPS cap value", "Choose a framerate cap from 30 to 999; 999 means uncapped.", FPS),
    revert("apply_fps", "Apply FPS cap", "Write the chosen cap to GlobalBasicSettings_13.xml; refused while Roblox runs.", FPS),
    revert("disable_fso", "Reduce display lag", "Disable fullscreen optimizations for Roblox; locked off when borderless popup mode is on.", LAT),
    revert("dpi_override", "Disable DPI scaling", "Allowlist flag DFFlagDisableDPIScale; can improve sharpness on high-DPI screens.", VIS),
    revert("allowlist_flags", "Allowlisted engine flags", "Only vetted allowlisted FastFlags can be enabled or written.", ALL),
    readonly("detected_cpu", "Detected CPU", "Shows the detected CPU model and physical/logical core count.", STAB),
    readonly("detected_gpu", "Detected GPU", "Shows the detected primary GPU model.", STAB),
    revert("fps_cap_enabled", "FPS limit", "Enable or disable writing a framerate cap to Roblox.", FPS),
    revert("flag_import", "Import FastFlags JSON", "Paste JSON to preview accepted and rejected flags before applying.", ALL),
    revert("flag_check_key", "Flag name", "Type a FastFlag name to test against the allowlist.", STAB),
    revert("flag_check_value", "Flag value", "Type a proposed value to validate its type and allowlist status.", STAB),
    revert("flag_check", "Flag allowlist checker", "Test whether a flag name and value are allowed without changing anything.", STAB),
    readonly("flag_verify", "Verify flags in latest log", "Read the newest Roblox log and show accepted or rejected FastFlags.", STAB),
    readonly("flags_history", "Flag change history", "Shows how many local pre-change snapshots exist and the latest change note.", STAB),
    readonly("flags_diff", "Pending/last flag diff", "Shows added, changed, and removed flags relative to the latest saved snapshot.", STAB),
    revert("flags_rollback", "Undo last flag change", "Restore the newest saved flag snapshot after re-validating every flag against the allowlist.", STAB),
    revert("flags_export", "Export flags JSON", "Validate current flags and copy their JSON representation to the clipboard.", STAB),
    // Network
    revert("server_region_toast", "Server region popup", "Show an opt-in Windows toast with the server region after joining.", LAT),
    revert("silent_toast", "Mute popup sound", "Show server region popups silently.", STAB),
    revert("preferred_region", "Home region", "Used to label whether a join is close to or far from your preferred region.", LAT),
    revert("ipinfo_fallback", "Online region lookup", "Opt in to a public IP lookup only for unknown server IPs; off by default.", LAT),
    revert("test_toast", "Test popup", "Send a test notification and record whether the native backend worked.", STAB),
    readonly("watcher_readiness", "Watcher readiness", "Shows whether borderless mode, notifications, and local logs are ready.", STAB),
    revert("history_filter", "History search", "Filter saved sessions by region, place ID, or server IP.", STAB),
    revert("history_refresh", "Refresh history", "Reload locally stored session history from disk.", STAB),
    revert("history_clear", "Clear history", "Delete saved local session history; nothing is uploaded.", STAB),
    readonly("history_rejoin", "Rejoin session", "Open Roblox's roblox:// link for a saved place ID.", STAB),
    readonly("history_stats", "History totals", "Shows session count, total play time, and play time by region.", STAB),
    revert("history_export_csv", "Export sessions CSV", "Write local session history to session_history.csv beside config.toml.", STAB),
    revert("history_export_json", "Export sessions JSON", "Write local session history to session_history.json beside config.toml.", STAB),
    revert("history_import_logs", "Import local player logs", "Scan up to 20 local Player logs and merge detections; no chat payloads are kept.", STAB),
    revert("place_lookup_id", "Place ID for lookup", "Positive Place ID used for the optional public place-info lookup.", STAB),
    revert("place_lookup", "Look up place info", "Explicit-click public lookup of game name/creator; gracefully fails offline.", STAB),
    revert("server_place_id", "Server picker Place ID", "Positive Place ID used to fetch Roblox's public server list.", STAB),
    revert("server_refresh", "Refresh public servers", "Explicit-click fetch of public servers with players and ping/FPS when available.", STAB),
    revert("server_hop", "Hop if wrong region", "Open another public server when the detected region does not match your preferred region; never claims forced region.", LAT),
    revert("tuning_priority_apply", "Apply priority to running Roblox", "Apply the selected safe priority to already-running Roblox Player processes.", FPS_LAT),
    readonly("tuning_game_mode", "Game Mode status", "Read-only Windows Game Mode status with a Windows Settings link.", FPS_LAT),
    revert("tuning_dns_benchmark", "Run DNS benchmark", "Measure Current, Cloudflare, and Google DNS response times without changing settings.", LAT),
    readonly("tuning_background", "Read-only background impact", "List startup entries and top processes by memory; never closes apps or services.", STAB),
    // Storage / XML / mods / recovery
    revert("min_age_days", "Older than days", "Only include cache files older than this many days; 0 includes all.", STAB),
    revert("rescan_clean", "Rescan cache", "Recalculate safe cleanup targets and sizes.", STAB),
    revert("clean_files", "Clean cache files", "Delete eligible files only inside safe scan targets.", STAB),
    revert("clean_dry_run", "Preview cache cleanup", "Run cleanup in dry-run mode and report eligible files/bytes without deleting anything.", STAB),
    revert("clean_caches", "Clean caches and old logs", "Run the safe cache cleanup and trim ruststrap's own logs.", STAB),
    revert("open_logs", "Open ruststrap logs", "Open the local ruststrap data folder in Explorer.", STAB),
    revert("open_roblox", "Open Roblox folder", "Open %LocalAppData%/Roblox in Explorer.", STAB),
    readonly("vault_status", "XML settings status", "Shows whether GlobalBasicSettings_13.xml exists.", STAB),
    readonly("vault_backup_status", "XML backup status", "Shows whether a .bak vault exists beside Roblox's settings XML.", STAB),
    readonly("vault_reset", "XML reset detected", "Warns when Roblox appears to have reset its settings relative to the backup.", STAB),
    revert("vault_volume", "Game volume", "Set MasterVolume in GlobalBasicSettings_13.xml (0.00 to 1.00).", VIS),
    revert("xml_framerate_cap", "XML framerate cap", "Set FramerateCap in GlobalBasicSettings_13.xml (30 to 999) when applying XML changes.", FPS),
    revert("xml_graphics_quality", "Graphics quality level", "Set GraphicsQualityLevel in GlobalBasicSettings_13.xml (0 to 21).", VIS),
    revert("xml_fullscreen", "Fullscreen", "Set the Fullscreen boolean in GlobalBasicSettings_13.xml.", VIS),
    readonly("xml_diff", "XML diff preview", "Shows exact field changes that Apply XML changes will write.", STAB),
    revert("xml_apply", "Apply XML changes", "Write the edited fields atomically while Roblox is closed, creating .bak only if missing.", STAB),
    revert("vault_save_volume", "Save volume", "Write MasterVolume to Roblox's XML after creating a .bak if needed.", VIS),
    revert("vault_backup", "Backup XML vault", "Copy GlobalBasicSettings_13.xml to its .bak file.", STAB),
    revert("vault_restore", "Restore backup", "Restore GlobalBasicSettings_13.xml from .bak.", STAB),
    revert("mods_enabled", "Use custom assets", "Mirror files from the local mods folder into the active Roblox version.", VIS),
    readonly("mods_count", "Mod files", "Shows how many regular files are currently in the local mods folder.", STAB),
    readonly("mods_conflicts", "Mod conflicts", "Shows whether enabled mods write the same relative file path.", STAB),
    revert("mod_toggle", "Enable mod", "Enable or disable this top-level mod; disabling restores backed-up originals on next sync.", VIS),
    revert("open_mods_folder", "Open mods folder", "Open the local mods folder in Explorer.", STAB),
    revert("sync_mods", "Sync mods now", "Copy changed mod files into the active Roblox version.", VIS),
    revert("refresh_mods", "Refresh mod count", "Recount files in the local mods folder.", STAB),
    revert("reset_safe", "Reset sweep settings", "Reset ruststrap settings to safe defaults without deleting files.", STAB),
    revert("copy_diag", "Copy diagnostics", "Copy a local diagnostic summary to the clipboard.", STAB),
    revert("tos_safe_mode", "Reset to default Roblox", "Disable mods/popups, clear mods, and remove the custom protocol handler.", STAB),
    revert("kill_roblox", "Close lingering Roblox", "Ask Roblox Player processes to close when they are stuck.", STAB),
    revert("reset_onboarding", "Replay introduction", "Show the first-run setup wizard again.", STAB),
    readonly("activity_log", "Activity log", "Shows the local state ledger path and entry count.", STAB),
    // Network diagnostics
    revert("run_ping", "Run ping test", "Measure TCP connect time, DNS time, and jitter to Roblox endpoints.", LAT),
    revert("flush_dns", "Flush DNS", "Clear the Windows DNS resolver cache.", STAB),
    revert("restore_tcp_autotuning", "Restore TCP auto-tuning", "Turn TCP receive-window auto-tuning back to normal; ruststrap never disables it.", STAB),
    revert("dns_apply", "Apply DNS preset", "Change adapter DNS only after saving a readable rollback backup.", LAT),
    revert("dns_cloudflare", "Use Cloudflare DNS", "Set adapter DNS to Cloudflare after saving a safe rollback backup.", LAT),
    revert("dns_google", "Use Google DNS", "Set adapter DNS to Google after saving a safe rollback backup.", LAT),
    revert("dns_revert", "Reset DNS", "Restore adapter DNS from the saved backup; fails safely if unreadable.", STAB),
    revert("firewall_allow", "Allow in firewall", "Add an outbound allow rule for RobloxPlayerBeta.exe.", STAB),
    revert("firewall_remove", "Remove firewall rule", "Delete ruststrap's own Roblox outbound allow rule.", STAB),
    // Planned v0.3.0 IDs reserved in the catalog
    revert("start_with_windows", "Start with Windows", "Launch ruststrap hidden in the tray when you sign in.", STAB),
    revert("shortcuts", "Desktop and Start Menu shortcuts", "Create app or per-place shortcuts using the embedded Ruststrap icon.", STAB),
    revert("shortcut_name", "Shortcut name", "File name for the shortcut; separators and reserved device names are rejected.", STAB),
    revert("shortcut_place_id", "Shortcut place ID", "Optional positive Place ID; leave blank for an app shortcut, or set one for a one-click rejoin shortcut.", STAB),
    revert("shortcut_start_menu", "Start Menu shortcut", "When on, create shortcuts in Start Menu > Programs > ruststrap; otherwise create them on the Desktop.", STAB),
    revert("shortcuts_remove", "Remove generated shortcuts", "Delete only shortcuts listed in ruststrap's manifest that still target this executable.", STAB),
    revert("profiles", "Profiles and presets", "Save, switch, clone, import, and export complete tuning setups.", ALL),
    revert("profile_select", "Selected profile", "Cycle through built-in and custom profiles to apply, clone, export, or delete.", ALL),
    revert("profile_apply", "Apply selected profile", "Apply the selected profile's flags and optimizer settings; UI and privacy settings stay untouched.", ALL),
    revert("profile_clone", "Clone selected profile", "Save a copy of the selected profile under the name field.", ALL),
    revert("profile_delete", "Delete custom profile", "Delete the selected profile if it is a custom profile; built-ins are protected.", STAB),
    revert("profile_save", "Save current as profile", "Store the current flags and optimizer settings as a named custom profile.", ALL),
    revert("profile_name", "Profile name", "Name used when saving or cloning a custom profile (1–48 characters).", STAB),
    revert("profile_import", "Import profile JSON", "Paste a strict profile JSON document; every flag is allowlist-validated before import.", STAB),
    revert("profile_import_apply", "Import profile", "Validate and import the pasted profile JSON.", STAB),
    revert("profile_export", "Export selected profile", "Validate the selected profile and copy its JSON to the clipboard.", STAB),
    revert("studio_target", "Roblox Studio target", "Launch Studio without applying Player FastFlags, mods, or optimizations.", STAB),
    revert("font_swap", "Font pack swap", "Replace existing Roblox font files with a local pack and revert in one click.", VIS),
    revert("font_pack", "Selected font pack", "Cycle through font packs in the local fonts folder; only existing Roblox font files can be replaced.", VIS),
    revert("font_revert", "Revert font pack", "Restore the original Roblox font files from ruststrap's backup.", STAB),
    revert("server_monitor", "Server region monitor", "Detect the joined region from the local log and show an optional toast and badge.", LAT),
    revert("server_hopper", "Server picker and hop", "List public servers and hop to another after detecting a wrong region.", LAT),
    revert("discord_rpc", "Discord Rich Presence", "Opt in to BloxstrapRPC log parsing and Discord activity updates.", STAB),
    revert("dns_benchmark", "DNS benchmark", "Measure DNS response times without changing adapter settings.", LAT),
    revert("background_apps", "Background app impact", "Read-only list of startup and background memory use; never closes apps.", STAB),
    readonly("game_mode", "Game Mode status", "Read Windows Game Mode status without changing registry settings.", FPS_LAT),
    revert("reset_wizard", "Reset wizard", "Revert ruststrap integrations only when state is still owned by ruststrap.", STAB),
    revert("diagnostics_export", "Export redacted diagnostics", "Save a sanitized report with usernames, IPs, and secrets removed.", STAB),
    revert("release_check", "Check for updates", "Check GitHub Releases for a newer ruststrap when you click the button.", STAB),
];

pub fn setting_catalog() -> &'static [SettingMeta] {
    CATALOG
}

pub fn setting_meta(id: &str) -> Option<&'static SettingMeta> {
    CATALOG.iter().find(|m| m.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_catalog_entry_has_description_impacts_and_safety_badge() {
        for meta in setting_catalog() {
            assert!(!meta.id.trim().is_empty());
            assert!(!meta.title.trim().is_empty(), "{}", meta.id);
            assert!(!meta.description.trim().is_empty(), "{}", meta.id);
            assert!(!meta.impacts.is_empty(), "{}", meta.id);
            assert!(!meta.safety.label().trim().is_empty(), "{}", meta.id);
        }
    }

    #[test]
    fn settings_catalog_covers_all_configuration_controls() {
        for id in [
            "theme", "accent", "ui_density", "ui_scale", "crisp_borders", "reduce_animations",
            "language", "close_to_tray", "launch_minimized", "onboard_gpu", "onboard_reduce_lag",
            "onboard_priority", "onboard_fps", "onboard_cpu", "onboard_gpu_profile", "onboard_register_uri",
            "preset_balanced", "preset_competitive", "preset_laptop", "preset_default",
            "cpu_profile", "gpu_profile", "power_plan", "process_priority", "high_performance_gpu",
            "intel_pcore_affinity", "apply_intel_preset", "open_driver_app", "fps_value", "apply_fps",
            "disable_fso", "dpi_override", "allowlist_flags", "flag_import", "flag_check", "flag_verify",
            "server_region_toast", "silent_toast", "preferred_region", "ipinfo_fallback", "test_toast",
            "history_filter", "history_refresh", "history_clear", "min_age_days", "rescan_clean",
            "clean_files", "clean_caches", "open_logs", "open_roblox", "vault_volume", "vault_save_volume",
            "vault_backup", "vault_restore", "mods_enabled", "open_mods_folder", "sync_mods", "refresh_mods",
            "reset_safe", "copy_diag", "tos_safe_mode", "kill_roblox", "reset_onboarding", "run_ping",
            "flush_dns", "restore_tcp_autotuning", "dns_apply", "dns_revert", "firewall_allow",
            "firewall_remove", "start_with_windows", "shortcuts", "profiles", "studio_target", "font_swap",
            "server_monitor", "server_hopper", "discord_rpc", "dns_benchmark", "background_apps",
            "game_mode", "reset_wizard", "diagnostics_export", "release_check",
        ] {
            assert!(setting_meta(id).is_some(), "missing setting metadata for {id}");
        }
    }

    #[test]
    fn catalog_impact_tags_are_nonempty_and_known() {
        for meta in setting_catalog() {
            for impact in meta.impacts {
                assert!(matches!(impact, Impact::Fps | Impact::Latency | Impact::Stability | Impact::Visual));
                assert!(!impact.label().is_empty());
            }
        }
    }
}
