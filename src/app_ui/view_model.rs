use super::theme;
use super::{
    AppWindow, CleanRow, FlagRow, HistoryRow, InfoChip, ProbeRow, ServerRow, UiRow,
};
use ruststrap::cleaner::{self, CleanTarget, StateLedger, XmlVaultStatus};
use ruststrap::config::{Config, CpuProfile, FlagValue, GpuProfile, Language, PowerPlanMode, ThemeMode};
use ruststrap::flags::{self, Allowlist, LogVerifyReport};
use ruststrap::font_swap;
use ruststrap::hardware::HardwareInfo;
use ruststrap::history::{self, SessionEntry, SessionHistory};
use ruststrap::i18n::{self, Key};
use ruststrap::mods;
use ruststrap::network::NetworkDiagnostics;
use ruststrap::optimizer;
use ruststrap::profiles::{self, Profile, ProfileStore};
use ruststrap::roblox::{self, RobloxInstallation};
use ruststrap::settings_catalog::{setting_meta, Impact, SafetyBadge, SettingMeta};
use ruststrap::startup;
use ruststrap::watcher::{self, WatcherStatus};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Home,
    Performance,
    Network,
    Storage,
    Settings,
}

impl View {
    pub const fn index(self) -> i32 {
        match self {
            Self::Home => 0,
            Self::Performance => 1,
            Self::Network => 2,
            Self::Storage => 3,
            Self::Settings => 4,
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "home" => Some(Self::Home),
            "perf" | "performance" => Some(Self::Performance),
            "network" => Some(Self::Network),
            "storage" => Some(Self::Storage),
            "settings" => Some(Self::Settings),
            _ => None,
        }
    }

    pub fn title(self, lang: Language) -> String {
        match self {
            Self::Home => i18n::t(lang, Key::NavHome).to_string(),
            Self::Performance => i18n::t(lang, Key::NavPerformance).to_string(),
            Self::Network => i18n::t(lang, Key::NavNetwork).to_string(),
            Self::Storage => i18n::t(lang, Key::NavStorage).to_string(),
            Self::Settings => "Settings".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusLevel {
    Neutral,
    Ok,
    Warn,
    Err,
}

impl StatusLevel {
    pub const fn tone(self) -> i32 {
        match self {
            Self::Neutral => 0,
            Self::Ok => 1,
            Self::Warn => 2,
            Self::Err => 3,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StatusBanner {
    key: Option<Key>,
    text: String,
    level: StatusLevel,
}

impl StatusBanner {
    pub fn key(key: Key, level: StatusLevel) -> Self {
        Self { key: Some(key), text: String::new(), level }
    }

    pub fn text(text: impl Into<String>, level: StatusLevel) -> Self {
        Self { key: None, text: text.into(), level }
    }

    pub fn render(&self, lang: Language) -> String {
        match self.key {
            Some(key) => i18n::t(lang, key).to_string(),
            None => self.text.clone(),
        }
    }

    pub fn level(&self) -> StatusLevel {
        self.level
    }
}

pub struct AppState {
    pub config_path: PathBuf,
    pub backup_path: PathBuf,
    pub cfg: Config,
    pub allowlist: Allowlist,
    pub install: Option<RobloxInstallation>,
    pub install_err: Option<String>,
    pub studio_install: Option<RobloxInstallation>,
    pub studio_install_err: Option<String>,
    pub uri_registered: bool,
    pub fps_cap_enabled: bool,
    pub fps_cap_value: u32,
    pub mod_count: usize,
    pub server_place_id: String,
    pub servers: Vec<ruststrap::servers::PublicServer>,
    pub place_lookup_id: String,
    pub tuning_lines: Vec<String>,
    pub reset_wizard_confirm: bool,
    pub onboarding_step: usize,
    pub onboarding_register_uri: bool,
    pub test_flag_key: String,
    pub test_flag_val: String,
    pub import_buf: String,
    pub import_err: Option<String>,
    pub launch_log: Vec<String>,
    pub hw: HardwareInfo,
    pub xml_vault: Option<XmlVaultStatus>,
    pub xml_draft: cleaner::XmlSettings,
    pub master_volume: f32,
    pub clean_targets: Vec<CleanTarget>,
    pub clean_status: Option<String>,
    pub ledger_count: usize,
    pub net_diag: Option<NetworkDiagnostics>,
    pub net_busy: bool,
    pub action_busy: bool,
    pub roblox_running: bool,
    pub history: SessionHistory,
    pub history_filter: String,
    pub displayed_history: Vec<SessionEntry>,
    pub watcher_status: Option<WatcherStatus>,
    pub log_verify: Option<LogVerifyReport>,
    pub flag_drafts: std::collections::BTreeMap<String, String>,
    pub flag_history: flags::FlagHistory,
    pub reset_confirm: bool,
    pub startup_enabled: bool,
    pub profile_name: String,
    pub profile_import: String,
    pub profile_store: ProfileStore,
    pub profile_selected: String,
    pub shortcut_name: String,
    pub shortcut_place_id: String,
    pub shortcut_start_menu: bool,

    pub current_view: View,
    pub status: StatusBanner,
    pub visible: bool,
    pub quit_started: bool,
    pub last_running_check: Instant,
}

impl AppState {
    pub fn new(config_path: PathBuf) -> Self {
        let (cfg, loaded) = Config::load(&config_path).unwrap_or_else(|_| (Config::default(), false));
        let _ = watcher::trim_watcher_log(&config_path);
        let base_dir = config_path.parent().filter(|p| !p.as_os_str().is_empty());
        let allowlist = Allowlist::load(base_dir);
        let backup_path = base_dir
            .map(|d| d.join("network_backup.json"))
            .unwrap_or_else(|| PathBuf::from("network_backup.json"));
        let (install, install_err) = match roblox::find_latest() {
            Ok(inst) => (Some(inst), None),
            Err(err) => (None, Some(err)),
        };
        let (studio_install, studio_install_err) = match roblox::find_latest_for(roblox::RobloxKind::Studio) {
            Ok(inst) => (Some(inst), None),
            Err(err) => (None, Some(err)),
        };
        let mods_dir = cfg.resolve_mods_dir(&config_path);
        let mod_count = mods::count_mod_files(&mods_dir);
        let uri_registered = roblox::is_protocol_handler_registered();
        let fps_cap_enabled = cfg.optimizer.fps_cap.is_some();
        let fps_cap_value = cfg.optimizer.fps_cap.unwrap_or(144);
        let hw = HardwareInfo::detect();
        let xml_vault = cleaner::inspect_xml_vault().ok();
        let xml_draft = cleaner::read_settings_xml().unwrap_or_default();
        let master_volume = xml_vault.as_ref().and_then(|v| v.master_volume).unwrap_or(0.5);
        let clean_targets = cleaner::scan_clean_targets(cfg.cleaner.min_age_days);
        let ledger_count = StateLedger::load_count(&config_path);
        let watcher_status = watcher::read_status(&config_path);
        let history = SessionHistory::load(&config_path);
        let displayed_history = history.recent(history::MAX_SESSION_ENTRIES).into_iter().cloned().collect();
        let profile_store = ProfileStore::load(&config_path);
        let flag_history = flags::load_history(&config_path);
        let status = if loaded {
            StatusBanner::key(Key::ConfigSaved, StatusLevel::Ok)
        } else {
            StatusBanner::key(Key::UsingDefaults, StatusLevel::Neutral)
        };
        Self {
            config_path,
            backup_path,
            cfg,
            allowlist,
            install,
            install_err,
            studio_install,
            studio_install_err,
            uri_registered,
            fps_cap_enabled,
            fps_cap_value,
            mod_count,
            server_place_id: String::new(),
            servers: Vec::new(),
            place_lookup_id: String::new(),
            tuning_lines: Vec::new(),
            reset_wizard_confirm: false,
            onboarding_step: 0,
            onboarding_register_uri: uri_registered,
            test_flag_key: "DFIntCSGLevelOfDetailSwitchingDistance".to_string(),
            test_flag_val: "250".to_string(),
            import_buf: String::new(),
            import_err: None,
            launch_log: Vec::new(),
            hw,
            xml_vault,
            xml_draft,
            master_volume,
            clean_targets,
            clean_status: None,
            ledger_count,
            net_diag: None,
            net_busy: false,
            action_busy: false,
            roblox_running: optimizer::is_roblox_running(),
            history,
            history_filter: String::new(),
            displayed_history,
            watcher_status,
            log_verify: None,
            flag_drafts: std::collections::BTreeMap::new(),
            flag_history,
            reset_confirm: false,
            startup_enabled: startup::is_enabled().unwrap_or(false),
            profile_name: String::new(),
            profile_import: String::new(),
            profile_store,
            profile_selected: String::new(),
            shortcut_name: "ruststrap".to_string(),
            shortcut_place_id: String::new(),
            shortcut_start_menu: false,
            current_view: View::Home,
            status,
            visible: false,
            quit_started: false,
            last_running_check: Instant::now(),
        }
    }

    pub fn set_status(&mut self, text: impl Into<String>, level: StatusLevel) {
        self.status = StatusBanner::text(text, level);
    }

    pub fn set_status_key(&mut self, key: Key, level: StatusLevel) {
        self.status = StatusBanner::key(key, level);
    }

    pub fn save_config(&mut self) {
        match self.cfg.save(&self.config_path) {
            Ok(()) => {
                self.set_status_key(Key::ConfigSaved, StatusLevel::Ok);
            }
            Err(e) => self.set_status(e, StatusLevel::Err),
        }
    }

    pub fn save_config_quiet(&mut self) {
        let _ = self.cfg.save(&self.config_path);
    }

    pub fn refresh_history_filter(&mut self) {
        let all: Vec<SessionEntry> = self
            .history
            .recent(history::MAX_SESSION_ENTRIES)
            .into_iter()
            .cloned()
            .collect();
        self.displayed_history = history::filter_sessions(&all, &self.history_filter);
    }
}

const CONTROL_TOGGLE: i32 = 0;
const CONTROL_CHOICE: i32 = 1;
const CONTROL_TEXT: i32 = 2;
const CONTROL_NUMBER: i32 = 3;
const CONTROL_ACTION: i32 = 4;
const CONTROL_INFO: i32 = 5;

const FALLBACK_META: SettingMeta = SettingMeta {
    id: "fallback",
    title: "Setting",
    description: "Local ruststrap setting.",
    impacts: &[Impact::Stability],
    safety: SafetyBadge::Revertible,
};

fn impact_text(meta: &SettingMeta) -> String {
    meta.impacts
        .iter()
        .map(|i| i.label())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn base_row(id: &str, title: impl Into<String>, control: i32) -> UiRow {
    let meta = setting_meta(id)
        .or_else(|| id.split_once(':').and_then(|(prefix, _)| setting_meta(prefix)))
        .unwrap_or(&FALLBACK_META);
    UiRow {
        id: id.into(),
        title: title.into().into(),
        description: meta.description.into(),
        impact: impact_text(meta).into(),
        badge: meta.safety.label().into(),
        control,
        value_bool: false,
        value_text: SharedString::new(),
        value_display: SharedString::new(),
        enabled: true,
        action_label: SharedString::new(),
        accent: false,
    }
}

fn toggle(id: &str, title: impl Into<String>, value: bool) -> UiRow {
    let mut r = base_row(id, title, CONTROL_TOGGLE);
    r.value_bool = value;
    r
}

fn choice(id: &str, title: impl Into<String>, display: impl Into<String>) -> UiRow {
    let mut r = base_row(id, title, CONTROL_CHOICE);
    r.value_display = display.into().into();
    r
}

fn text(id: &str, title: impl Into<String>, value: impl Into<String>, action: impl Into<String>) -> UiRow {
    let mut r = base_row(id, title, CONTROL_TEXT);
    r.value_text = value.into().into();
    r.action_label = action.into().into();
    r
}

fn number(id: &str, title: impl Into<String>, display: impl Into<String>) -> UiRow {
    let mut r = base_row(id, title, CONTROL_NUMBER);
    r.value_display = display.into().into();
    r
}

fn action(id: &str, title: impl Into<String>, label: impl Into<String>) -> UiRow {
    let mut r = base_row(id, title, CONTROL_ACTION);
    r.action_label = label.into().into();
    r
}

fn info(id: &str, title: impl Into<String>, value: impl Into<String>) -> UiRow {
    let mut r = base_row(id, title, CONTROL_INFO);
    r.value_display = value.into().into();
    r
}

fn theme_label(theme: ThemeMode) -> &'static str {
    match theme {
        ThemeMode::Dark => "Dark",
        ThemeMode::Light => "Light",
        ThemeMode::Amoled => "AMOLED",
    }
}

fn power_plan_label(mode: PowerPlanMode) -> &'static str {
    match mode {
        PowerPlanMode::Balanced => "Balanced",
        PowerPlanMode::HighPerformance => "High Performance",
        PowerPlanMode::UltimatePerformance => "Ultimate Performance",
    }
}

fn watcher_label(lang: Language, state: Option<&WatcherStatus>) -> String {
    let key = match state.map(|s| s.state.as_str()) {
        Some("watching") => Key::WatchWatching,
        Some("matched") => Key::WatchMatched,
        Some("error") => Key::WatchError,
        _ => Key::WatchIdle,
    };
    i18n::t(lang, key).to_string()
}

fn flag_description(key: &str) -> &'static str {
    match key {
        "DFIntCSGLevelOfDetailSwitchingDistance" => "Distance where Roblox simplifies distant CSG geometry.",
        "DFIntCSGLevelOfDetailSwitchingDistanceL12" => "LOD switching distance for lower-detail levels.",
        "DFIntCSGLevelOfDetailSwitchingDistanceL23" => "LOD switching distance for medium-detail levels.",
        "DFIntCSGLevelOfDetailSwitchingDistanceL34" => "LOD switching distance for high-detail levels.",
        "FIntGrassMovementReducedMotionFactor" => "Reduces grass animation; 0 disables grass movement.",
        "DFFlagDisableDPIScale" => "Disables Roblox DPI scaling; can sharpen or shrink UI.",
        _ => "Custom allowlisted engine flag.",
    }
}

fn build_chips(state: &AppState) -> Vec<InfoChip> {
    let lang = state.cfg.language;
    let borderless_on = state.cfg.watcher.server_region_toast;
    let popup_on = state.cfg.watcher.server_region_toast;
    let fps = state
        .xml_vault
        .as_ref()
        .and_then(|v| v.framerate_cap)
        .or(state.cfg.optimizer.fps_cap)
        .map(|v| if v >= optimizer::FPS_CAP_UNCAPPED { "999".to_string() } else { v.to_string() })
        .unwrap_or_else(|| "—".to_string());
    let mut chips = vec![
        InfoChip {
            label: i18n::t(lang, Key::HomeBorderlessPill).into(),
            value: if borderless_on {
                i18n::t(lang, Key::HomeBorderlessOn).into()
            } else {
                i18n::t(lang, Key::HomeBorderlessAuto).into()
            },
            tone: if borderless_on { 1 } else { 0 },
        },
        InfoChip {
            label: i18n::t(lang, Key::HomeServerPopup).into(),
            value: if popup_on { "ON" } else { "OFF" }.into(),
            tone: if popup_on { 1 } else { 0 },
        },
        InfoChip {
            label: i18n::t(lang, Key::HomeFpsCap).into(),
            value: fps.into(),
            tone: 2,
        },
        InfoChip {
            label: i18n::t(lang, Key::WatchStatusLabel).into(),
            value: watcher_label(lang, state.watcher_status.as_ref()).into(),
            tone: match state.watcher_status.as_ref().map(|s| s.state.as_str()) {
                Some("matched") => 2,
                Some("error") => 3,
                Some("watching") => 1,
                _ => 0,
            },
        },
    ];
    if state.hw.is_hybrid_gpu {
        chips.push(InfoChip {
            label: i18n::t(lang, Key::HomeHybridGpu).into(),
            value: state.hw.gpu_name.clone().into(),
            tone: 2,
        });
    }
    chips
}

fn server_rows(state: &AppState) -> Vec<ServerRow> {
    state
        .servers
        .iter()
        .map(|s| ServerRow {
            id: s.game_instance_id.clone().into(),
            players: format!("{}/{}", s.playing, s.max_players).into(),
            ping: s.ping.map(|v| format!("{v} ms")).unwrap_or_else(|| "—".into()).into(),
            fps: s.fps.map(|v| format!("{v:.0}")).unwrap_or_else(|| "—".into()).into(),
        })
        .collect()
}

fn recent_rows(state: &AppState) -> Vec<HistoryRow> {
    state
        .history
        .recent(3)
        .into_iter()
        .map(|entry| HistoryRow {
            id: entry
                .place_id
                .map(|p| format!("place:{p}"))
                .unwrap_or_else(|| "none".into())
                .into(),
            time: history::format_utc(entry.timestamp_unix).into(),
            place: entry
                .place_id
                .map(|p| p.to_string())
                .unwrap_or_else(|| "—".into())
                .into(),
            region: entry.region.clone().into(),
            server: entry.ip.clone().into(),
            duration: history::format_duration(entry.duration_secs).into(),
            can_rejoin: entry.place_id.is_some() && state.install.is_some(),
        })
        .collect()
}

fn history_rows(state: &AppState) -> Vec<HistoryRow> {
    state
        .displayed_history
        .iter()
        .enumerate()
        .map(|(i, entry)| HistoryRow {
            id: format!("idx:{i}").into(),
            time: history::format_utc(entry.timestamp_unix).into(),
            place: entry
                .place_id
                .map(|p| p.to_string())
                .unwrap_or_else(|| "—".into())
                .into(),
            region: entry.region.clone().into(),
            server: entry.ip.clone().into(),
            duration: history::format_duration(entry.duration_secs).into(),
            can_rejoin: entry.place_id.is_some() && state.install.is_some(),
        })
        .collect()
}

fn cleaner_rows(state: &AppState) -> (Vec<CleanRow>, f32) {
    let max = state.clean_targets.iter().map(|t| t.bytes).max().unwrap_or(0) as f32;
    let rows = state
        .clean_targets
        .iter()
        .map(|t| CleanRow {
            label: t.label.clone().into(),
            detail: format!("{} file(s)", t.files).into(),
            bytes: t.bytes as f32,
            bytes_text: cleaner::format_bytes(t.bytes).into(),
        })
        .collect();
    (rows, max.max(1.0))
}

fn probe_rows(state: &AppState) -> Vec<ProbeRow> {
    let Some(diag) = &state.net_diag else {
        return Vec::new();
    };
    [&diag.www_roblox, &diag.assetgame]
        .into_iter()
        .map(|p| {
            let progress = p
                .avg_ms
                .map(|v| (1.0 - (v / 250.0) as f32).clamp(0.05, 1.0))
                .unwrap_or(0.05);
            ProbeRow {
                target: p.target.clone().into(),
                average: p.avg_ms.map(|v| format!("{v:.1} ms")).unwrap_or_else(|| "—".into()).into(),
                jitter: p.jitter_ms.map(|v| format!("{v:.1} ms")).unwrap_or_else(|| "—".into()).into(),
                failures: format!("{}/{}", p.failures, p.total_samples).into(),
                progress,
            }
        })
        .collect()
}

fn diag_lines(state: &AppState) -> Vec<SharedString> {
    let Some(diag) = &state.net_diag else {
        return Vec::new();
    };
    let lang = state.cfg.language;
    let adapter = diag
        .adapter
        .as_ref()
        .map(|a| format!("{} ({})", a.name, a.link_speed))
        .unwrap_or_else(|| i18n::t(lang, Key::NotFound).to_string());
    let firewall = match diag.firewall_allowed {
        Some(true) => "ALLOW RULE",
        Some(false) => "NO RULE",
        None => "N/A",
    };
    let mut lines = vec![
        format!("{}: {adapter}", i18n::t(lang, Key::Adapter)),
        format!("{}: {}", i18n::t(lang, Key::NetworkSpeed), diag.tcp.autotuning_level),
        format!("RSS: {}", diag.tcp.rss_state),
        format!("Firewall Out: {firewall}"),
        format!("DNS backup: {}", if diag.has_dns_backup { "present" } else { "none" }),
    ];
    if diag.tcp.autotuning_disabled {
        lines.push("WARNING: TCP auto-tuning is disabled; restore normal is available.".into());
    }
    lines.into_iter().map(Into::into).collect()
}

fn flags_rows(state: &AppState) -> Vec<FlagRow> {
    let mut keys: Vec<&str> = state.allowlist.iter().collect();
    keys.sort_unstable();
    keys.into_iter()
        .map(|key| {
            let is_bool = key.starts_with("DFFlag") || key.starts_with("FFlag") || key.starts_with("SFFlag");
            let value = state.cfg.flags.get(key);
            let value_text = state
                .flag_drafts
                .get(key)
                .cloned()
                .unwrap_or_else(|| match value {
                    Some(FlagValue::Int(n)) => n.to_string(),
                    Some(FlagValue::Bool(b)) => b.to_string(),
                    Some(FlagValue::String(s)) => s.clone(),
                    None if is_bool => "true".into(),
                    None => "250".into(),
                });
            FlagRow {
                key: key.into(),
                description: flag_description(key).into(),
                badge: format!("{}{} · Revertible", state.allowlist.source.label(), if is_bool { " · bool" } else { " · int" }).into(),
                enabled: value.is_some(),
                is_int: !is_bool,
                value_text: value_text.into(),
            }
        })
        .collect()
}

fn verify_lines(state: &AppState) -> Vec<SharedString> {
    let Some(rep) = &state.log_verify else {
        return Vec::new();
    };
    let name = rep
        .log_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut lines = vec![
        format!("Log: {name}"),
        format!("ACCEPTED {}", rep.accepted.len()),
        format!("REJECTED {}", rep.rejected.len()),
    ];
    for (k, snippet) in &rep.rejected {
        lines.push(format!("✕ {k}: {snippet}"));
    }
    for w in &rep.other_warnings {
        lines.push(format!("⚠ {w}"));
    }
    lines.into_iter().map(Into::into).collect()
}

fn onboarding_rows(state: &AppState) -> Vec<UiRow> {
    let lang = state.cfg.language;
    let mut rows = Vec::new();
    match state.onboarding_step {
        0 => {
            rows.push(choice("language", i18n::t(lang, Key::SecLanguage), state.cfg.language.as_label()));
            rows.push(choice("theme", i18n::t(lang, Key::SecTheme), theme_label(state.cfg.theme)));
        }
        1 => {
            rows.push(toggle(
                "high_performance_gpu",
                i18n::t(lang, Key::UseDedicatedGpu),
                state.cfg.optimizer.high_performance_gpu,
            ));
            let mut lag = toggle(
                "disable_fso",
                i18n::t(lang, Key::ReduceDisplayLag),
                state.cfg.optimizer.disable_fullscreen_optimizations,
            );
            lag.enabled = !state.cfg.watcher.server_region_toast;
            rows.push(lag);
            rows.push(choice(
                "process_priority",
                i18n::t(lang, Key::GamePriority),
                state.cfg.optimizer.process_priority.as_label(),
            ));
            rows.push(toggle("fps_cap_enabled", i18n::t(lang, Key::FpsLimit), state.fps_cap_enabled));
            let mut fps = number(
                "fps_value",
                i18n::t(lang, Key::FpsLimit),
                state.fps_cap_value.to_string(),
            );
            fps.enabled = state.fps_cap_enabled;
            rows.push(fps);
            rows.push(choice("cpu_profile", i18n::t(lang, Key::CpuProfile), state.cfg.optimizer.cpu_profile.as_label()));
            rows.push(choice("gpu_profile", i18n::t(lang, Key::GpuProfile), state.cfg.optimizer.gpu_profile.as_label()));
            rows.push(toggle(
                "onboarding_register_uri",
                i18n::t(lang, Key::RegisterUri),
                state.onboarding_register_uri,
            ));
        }
        _ => {
            rows.push(info("theme", i18n::t(lang, Key::SecTheme), theme_label(state.cfg.theme)));
            rows.push(info(
                "high_performance_gpu",
                i18n::t(lang, Key::DetectedGpu),
                if state.cfg.optimizer.high_performance_gpu { "Dedicated" } else { "Auto" },
            ));
            rows.push(info(
                "process_priority",
                i18n::t(lang, Key::GamePriority),
                state.cfg.optimizer.process_priority.as_label(),
            ));
            let fps = state
                .cfg
                .optimizer
                .fps_cap
                .map(|n| n.to_string())
                .unwrap_or_else(|| "AUTO".into());
            rows.push(info("fps_value", i18n::t(lang, Key::FpsLimit), fps));
            rows.push(info(
                "onboarding_register_uri",
                "Web Launch",
                if state.onboarding_register_uri {
                    if state.uri_registered { "ACTIVE" } else { "READY" }
                } else {
                    "OFF"
                },
            ));
        }
    }
    rows
}

fn home_rows(state: &AppState) -> Vec<UiRow> {
    let lang = state.cfg.language;
    let mut rows = Vec::new();
    for (id, title_key, preset) in [
        ("preset_balanced", Key::PresetBalanced, Some(ruststrap::config::ConfigPreset::Balanced)),
        ("preset_competitive", Key::PresetCompetitive, Some(ruststrap::config::ConfigPreset::Competitive)),
        ("preset_laptop", Key::PresetLaptop, Some(ruststrap::config::ConfigPreset::LaptopBattery)),
        ("preset_default", Key::ResetToDefaultRoblox, None),
    ] {
        let title = if preset.is_some() {
            i18n::t(lang, title_key).to_string()
        } else {
            "Reset to Default".to_string()
        };
        let mut r = action(id, title, if preset.is_some() { "Apply preset" } else { "Reset tuning" });
        r.accent = preset.is_some_and(|p| state.cfg.active_preset == p);
        rows.push(r);
    }
    rows
}

/// Built-in + custom profiles with the currently selected one first.
pub(super) fn profile_choices(state: &AppState) -> Vec<Profile> {
    let mut all = profiles::builtin_profiles();
    all.extend(state.profile_store.custom.iter().cloned());
    all
}

pub(super) fn selected_profile<'a>(state: &'a AppState, choices: &'a [Profile]) -> Option<&'a Profile> {
    let current = state
        .cfg
        .active_profile
        .as_deref()
        .or(Some(state.profile_selected.as_str()))?;
    choices
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(current) || p.name.eq_ignore_ascii_case(state.profile_selected.trim()))
        .or_else(|| choices.first())
}

fn is_custom_profile(state: &AppState, name: &str) -> bool {
    state.profile_store.find(name).is_some()
}

fn profile_rows(state: &AppState) -> Vec<UiRow> {
    let choices = profile_choices(state);
    let selected = selected_profile(state, &choices).cloned().unwrap_or_else(|| profiles::builtin_profiles()[0].clone());
    let custom = is_custom_profile(state, &selected.name);
    let mut rows = vec![
        choice("profile_select", "Selected profile", selected.name.clone()),
        action("profile_apply", "Apply selected profile", "Apply"),
        action("profile_clone", "Clone selected profile", "Clone"),
        action("profile_export", "Export selected profile", "Copy JSON"),
        action("profile_save", "Save current as profile", "Save"),
        text("profile_name", "Profile name", state.profile_name.clone(), ""),
    ];
    let mut delete = action("profile_delete", "Delete custom profile", "Delete");
    delete.enabled = custom;
    rows.push(delete);
    rows.push(text("profile_import", "Import profile JSON", state.profile_import.clone(), ""));
    rows.push(action("profile_import_apply", "Import profile", "Import"));
    rows
}

fn perf_rows(state: &AppState) -> Vec<UiRow> {
    let lang = state.cfg.language;
    let eff_cpu = state.hw.effective_cpu(state.cfg.optimizer.cpu_profile);
    let eff_gpu = state.hw.effective_gpu(state.cfg.optimizer.gpu_profile);
    let mut rows = Vec::new();
    rows.extend(profile_rows(state));
    rows.push(info(
        "detected_cpu",
        i18n::t(lang, Key::DetectedCpu),
        format!("{} ({}C/{}T)", state.hw.cpu_name, state.hw.physical_cores, state.hw.logical_cores),
    ));
    rows.push(info("detected_gpu", i18n::t(lang, Key::DetectedGpu), state.hw.gpu_name.clone()));
    rows.push(choice("cpu_profile", i18n::t(lang, Key::CpuProfile), state.cfg.optimizer.cpu_profile.as_label()));
    rows.push(choice("gpu_profile", i18n::t(lang, Key::GpuProfile), state.cfg.optimizer.gpu_profile.as_label()));
    if eff_cpu == CpuProfile::AmdDualCcdX3d {
        rows.push(info("x3d_safe_mode", i18n::t(lang, Key::PowerPlan), i18n::t(lang, Key::X3dSafeModeBadge)));
    } else {
        rows.push(choice(
            "power_plan",
            i18n::t(lang, Key::PowerPlan),
            power_plan_label(state.cfg.optimizer.power_plan),
        ));
    }
    rows.push(choice(
        "process_priority",
        i18n::t(lang, Key::GamePriority),
        state.cfg.optimizer.process_priority.as_label(),
    ));
    rows.push(toggle(
        "high_performance_gpu",
        i18n::t(lang, Key::UseDedicatedGpu),
        state.cfg.optimizer.high_performance_gpu,
    ));
    if eff_cpu == CpuProfile::IntelHybrid {
        rows.push(toggle(
            "intel_pcore_affinity",
            i18n::t(lang, Key::PreferFastCores),
            state.cfg.optimizer.intel_pcore_affinity,
        ));
    }
    if eff_gpu == GpuProfile::IntelDiscreteOrIgpu || state.hw.has_intel_igpu_only {
        rows.push(action("apply_intel_preset", i18n::t(lang, Key::ApplyIntelPreset), "Apply"));
    }
    rows.push(action("open_driver_app", i18n::t(lang, Key::OpenDriverApp), "Open driver app"));

    let live_cap = state
        .xml_vault
        .as_ref()
        .and_then(|v| v.framerate_cap)
        .map(|v| v.to_string())
        .unwrap_or_else(|| "—".into());
    rows.push(info("fps_cap_live", i18n::t(lang, Key::PerfFpsInGame), live_cap));
    rows.push(number("fps_value", i18n::t(lang, Key::FpsLimit), state.fps_cap_value.to_string()));
    let mut apply_fps = action("apply_fps", i18n::t(lang, Key::PerfApplyFps), i18n::t(lang, Key::PerfApplyFps));
    apply_fps.enabled = !state.roblox_running && state.xml_vault.as_ref().is_some_and(|v| v.exists);
    rows.push(apply_fps);

    let borderless_locked = state.cfg.watcher.server_region_toast;
    let mut fso = toggle(
        "disable_fso",
        i18n::t(lang, Key::ReduceDisplayLag),
        state.cfg.optimizer.disable_fullscreen_optimizations,
    );
    fso.enabled = !borderless_locked;
    if borderless_locked {
        fso.badge = "Locked off by borderless popup mode".into();
    }
    rows.push(fso);
    rows.push(toggle(
        "dpi_override",
        i18n::t(lang, Key::PerfDpiOverride),
        matches!(state.cfg.flags.get("DFFlagDisableDPIScale"), Some(FlagValue::Bool(true))),
    ));

    rows.push(text("flag_import", i18n::t(lang, Key::SecImportTweaks), state.import_buf.clone(), ""));
    rows.push(text("flag_check_key", i18n::t(lang, Key::SecTweaksChecker), state.test_flag_key.clone(), ""));
    rows.push(text("flag_check_value", "Flag value", state.test_flag_val.clone(), ""));
    let check = flags::check_flag_raw(&state.test_flag_key, &state.test_flag_val, &state.allowlist);
    rows.push(info("flag_check", "Result", format!("{} · {}", check.badge(), check.reason())));
    rows.push(action("flag_verify", i18n::t(lang, Key::VerifyLastLog), i18n::t(lang, Key::VerifyLastLog)));
    let history_len = state.flag_history.snapshots.len();
    let last_note = state
        .flag_history
        .snapshots
        .last()
        .map(|s| s.note.clone())
        .unwrap_or_else(|| "none".into());
    rows.push(info(
        "flags_history",
        "Flag history",
        format!("{history_len} snapshot(s) · last: {last_note}"),
    ));
    let diff = state
        .flag_history
        .snapshots
        .last()
        .map(|s| flags::preview_diff(&s.flags, &state.cfg.flags))
        .unwrap_or_default();
    let added = diff.iter().filter(|d| d.before.is_none()).count();
    let removed = diff.iter().filter(|d| d.after.is_none()).count();
    let changed_flags = diff.iter().filter(|d| d.before.is_some() && d.after.is_some()).count();
    rows.push(info(
        "flags_diff",
        "Flag diff vs latest snapshot",
        if history_len == 0 {
            "no snapshots yet".to_string()
        } else {
            format!("+{added} ~{changed_flags} -{removed}")
        },
    ));
    let mut rollback = action("flags_rollback", "Undo last flag change", "Rollback");
    rollback.enabled = history_len > 0;
    rows.push(rollback);
    rows.push(action("flags_export", "Export flags JSON", "Copy JSON"));
    let mut apply_priority = action(
        "tuning_priority_apply",
        "Apply priority to running Roblox",
        "Apply again",
    );
    apply_priority.enabled = state.roblox_running;
    rows.push(apply_priority);
    rows.push(action(
        "tuning_game_mode",
        format!("Game Mode status: {}", match optimizer::game_mode_status() {
            optimizer::GameModeStatus::Enabled => "Enabled",
            optimizer::GameModeStatus::Disabled => "Disabled",
            optimizer::GameModeStatus::Unknown => "Unknown",
        }),
        "Open Settings",
    ));
    rows.push(action("tuning_dns_benchmark", "Run DNS benchmark", "Benchmark"));
    rows.push(action("tuning_background", "Read-only background impact", "Scan read-only"));
    rows
}

fn network_rows(state: &AppState) -> Vec<UiRow> {
    let lang = state.cfg.language;
    let mut rows = Vec::new();
    rows.push(toggle(
        "server_region_toast",
        i18n::t(lang, Key::ShowServerPopup),
        state.cfg.watcher.server_region_toast,
    ));
    rows.push(toggle(
        "silent_toast",
        i18n::t(lang, Key::MutePopupSound),
        state.cfg.watcher.silent_toast,
    ));
    rows.push(text(
        "preferred_region",
        i18n::t(lang, Key::HomeRegion),
        state.cfg.watcher.preferred_region.clone(),
        "",
    ));
    rows.push(toggle(
        "ipinfo_fallback",
        i18n::t(lang, Key::OnlineRegionLookup),
        state.cfg.watcher.ipinfo_fallback,
    ));
    // Server monitor, public picker, and honest hop.
    let ws = state.watcher_status.as_ref();
    let current_region = ws.map(|s| s.region.trim().to_string()).unwrap_or_default();
    let preferred = state.cfg.watcher.preferred_region.clone();
    let region_info = if current_region.is_empty() {
        "waiting for next join through ruststrap".to_string()
    } else if ruststrap::servers::region_matches_preferred(&current_region, &preferred) {
        format!("{current_region} · matches preferred region")
    } else {
        format!("{current_region} · not preferred ({preferred}) — hop available")
    };
    rows.push(info("server_monitor", "Server region monitor", region_info));
    rows.push(text("server_place_id", "Server picker Place ID", state.server_place_id.clone(), ""));
    let mut refresh_servers = action("server_refresh", "Refresh public servers", "Refresh servers");
    refresh_servers.enabled = state
        .server_place_id
        .trim()
        .parse::<u64>()
        .map(|v| v > 0)
        .unwrap_or(false)
        && !state.action_busy;
    rows.push(refresh_servers);
    let mismatch = !current_region.is_empty()
        && !ruststrap::servers::region_matches_preferred(&current_region, &preferred);
    let mut hop = action("server_hop", "Hop if wrong region", "Hop if wrong region");
    hop.enabled = mismatch && !state.servers.is_empty();
    rows.push(hop);

    rows.push(action("test_toast", i18n::t(lang, Key::NetTestPopup), i18n::t(lang, Key::NetTestPopup)));
    let watcher_text = match state.watcher_status.as_ref() {
        Some(s) => format!("{} · {}", watcher_label(lang, Some(s)), s.detail),
        None => watcher_label(lang, None),
    };
    rows.push(info("watcher_readiness", i18n::t(lang, Key::WatchStatusLabel), watcher_text));
    let borderless_ok = state.cfg.watcher.server_region_toast
        && !state.cfg.optimizer.disable_fullscreen_optimizations;
    rows.push(info(
        "watcher_readiness",
        i18n::t(lang, Key::NetReadiness),
        format!(
            "{} {} · {} {} · {} {}",
            if borderless_ok { "✓" } else { "!" },
            i18n::t(lang, Key::NetCheckBorderless),
            "✓",
            i18n::t(lang, Key::NetCheckToasts),
            "✓",
            i18n::t(lang, Key::NetCheckLocal)
        ),
    ));
    let stats = history::summarize_sessions(&state.displayed_history);
    let regions = stats
        .by_region
        .iter()
        .map(|(r, s)| format!("{r} {}s", s))
        .collect::<Vec<_>>()
        .join(", ");
    rows.push(info(
        "history_stats",
        "History totals",
        format!(
            "{} session(s) · {}s played{}",
            stats.total_sessions,
            stats.total_play_secs,
            if regions.is_empty() { String::new() } else { format!(" · {regions}") }
        ),
    ));
    rows.push(action("history_export_csv", "Export sessions CSV", "Export CSV"));
    rows.push(action("history_export_json", "Export sessions JSON", "Export JSON"));
    rows.push(action("history_import_logs", "Import local player logs", "Import logs"));
    rows.push(text("place_lookup_id", "Place ID for lookup", state.place_lookup_id.clone(), ""));
    let mut lookup = action("place_lookup", "Look up place info", "Lookup");
    lookup.enabled = state
        .place_lookup_id
        .trim()
        .parse::<u64>()
        .map(|v| v > 0)
        .unwrap_or(false)
        && !state.action_busy;
    rows.push(lookup);
    rows
}

fn storage_rows(state: &AppState) -> Vec<UiRow> {
    let lang = state.cfg.language;
    let mut rows = Vec::new();
    rows.push(number(
        "min_age_days",
        i18n::t(lang, Key::OlderThanDays),
        format!("{} d", state.cfg.cleaner.min_age_days),
    ));
    rows.push(action("rescan_clean", i18n::t(lang, Key::Rescan), i18n::t(lang, Key::Rescan)));
    rows.push(action("clean_dry_run", "Preview cleanup (dry run)", "Dry run"));
    let mut clean = action("clean_files", i18n::t(lang, Key::CleanFiles), i18n::t(lang, Key::CleanFiles));
    clean.enabled = !state.clean_targets.is_empty();
    rows.push(clean);
    let mut clean_caches = action(
        "clean_caches",
        i18n::t(lang, Key::StoreCleanCaches),
        i18n::t(lang, Key::StoreCleanCaches),
    );
    clean_caches.enabled = !state.clean_targets.is_empty()
        || cleaner::app_log_bytes(&state.config_path) > cleaner::APP_LOG_KEEP_BYTES as u64;
    rows.push(clean_caches);
    rows.push(action("open_logs", i18n::t(lang, Key::StoreOpenLogs), i18n::t(lang, Key::StoreOpenLogs)));
    rows.push(action("open_roblox", i18n::t(lang, Key::StoreOpenRoblox), i18n::t(lang, Key::StoreOpenRoblox)));

    let vault = state.xml_vault.as_ref();
    let exists = vault.is_some_and(|v| v.exists);
    let backup = vault.is_some_and(|v| v.backup_exists);
    rows.push(info(
        "vault_status",
        i18n::t(lang, Key::SettingsStatus),
        if exists { i18n::t(lang, Key::Present) } else { i18n::t(lang, Key::Missing) },
    ));
    rows.push(info(
        "vault_backup_status",
        i18n::t(lang, Key::BackupStatus),
        if backup { i18n::t(lang, Key::Saved) } else { i18n::t(lang, Key::None) },
    ));
    if vault.is_some_and(|v| v.reset_detected) {
        rows.push(info("vault_reset", "XML reset", i18n::t(lang, Key::ResetDetected)));
    }
    let mut volume = number(
        "vault_volume",
        i18n::t(lang, Key::GameVolume),
        format!("{:.2}", state.xml_draft.master_volume.unwrap_or(state.master_volume)),
    );
    volume.enabled = exists;
    rows.push(volume);
    let mut cap = number(
        "xml_framerate_cap",
        "XML framerate cap",
        state
            .xml_draft
            .framerate_cap
            .map(|v| v.to_string())
            .unwrap_or_else(|| "—".into()),
    );
    cap.enabled = exists;
    rows.push(cap);
    let mut quality = number(
        "xml_graphics_quality",
        "Graphics quality level",
        state
            .xml_draft
            .graphics_quality_level
            .map(|v| v.to_string())
            .unwrap_or_else(|| "—".into()),
    );
    quality.enabled = exists;
    rows.push(quality);
    let mut fullscreen = toggle(
        "xml_fullscreen",
        "Fullscreen",
        state.xml_draft.fullscreen.unwrap_or(true),
    );
    fullscreen.enabled = exists;
    rows.push(fullscreen);
    let diff_text = match cleaner::preview_live_settings_xml(&state.xml_draft) {
        Ok(changes) if changes.is_empty() => "no changes".to_string(),
        Ok(changes) => changes
            .iter()
            .map(|c| format!("{}: {} → {}", c.field.label(), c.before, c.after))
            .collect::<Vec<_>>()
            .join("; "),
        Err(e) => format!("preview: {e}"),
    };
    rows.push(info("xml_diff", "XML diff preview", diff_text));
    let mut apply_xml = action("xml_apply", "Apply XML changes", "Apply XML");
    apply_xml.enabled = exists && !state.roblox_running;
    rows.push(apply_xml);
    let mut backup_btn = action("vault_backup", i18n::t(lang, Key::BackupNow), i18n::t(lang, Key::BackupNow));
    backup_btn.enabled = exists;
    rows.push(backup_btn);
    let mut restore = action(
        "vault_restore",
        i18n::t(lang, Key::RestoreBackup),
        i18n::t(lang, Key::RestoreBackup),
    );
    restore.enabled = backup;
    rows.push(restore);

    rows.push(toggle(
        "mods_enabled",
        i18n::t(lang, Key::UseCustomAssets),
        state.cfg.mods.enabled,
    ));
    rows.push(info("mods_count", i18n::t(lang, Key::FilesCount), state.mod_count.to_string()));
    let mods_dir = state.cfg.resolve_mods_dir(&state.config_path);
    let mod_scan = mods::scan_mods(&mods_dir, &state.cfg.mods.disabled, &std::collections::BTreeSet::new()).ok();
    if let Some(scan) = &mod_scan {
        rows.push(info(
            "mods_conflicts",
            "Mod conflicts",
            if scan.conflicts.is_empty() {
                "none".to_string()
            } else {
                format!("{} conflicted target(s) block sync", scan.conflicts.len())
            },
        ));
        for entry in &scan.mods {
            let mut r = toggle(
                &format!("mod_toggle:{}", entry.id),
                entry.id.clone(),
                entry.enabled,
            );
            r.description = format!("{} file(s), {} · enable or disable this mod.", entry.files, cleaner::format_bytes(entry.bytes)).into();
            rows.push(r);
        }
    }
    let font_packs_dir = state
        .config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|d| d.join("fonts"))
        .unwrap_or_else(|| std::path::PathBuf::from("fonts"));
    let font_packs = font_swap::list_font_packs(&font_packs_dir).unwrap_or_default();
    let current_pack = state
        .cfg
        .font_swap
        .pack
        .clone()
        .filter(|p| font_packs.iter().any(|x| x.id == *p))
        .or_else(|| font_packs.first().map(|p| p.id.clone()));
    rows.push(toggle(
        "font_swap",
        "Font pack swap",
        state.cfg.font_swap.enabled,
    ));
    let mut pack_row = choice(
        "font_pack",
        "Selected font pack",
        current_pack.clone().unwrap_or_else(|| "none".into()),
    );
    pack_row.enabled = !font_packs.is_empty();
    rows.push(pack_row);
    rows.push(action("font_revert", "Revert font pack", "Revert"));

    rows.push(action("open_mods_folder", i18n::t(lang, Key::OpenModsFolder), i18n::t(lang, Key::OpenModsFolder)));
    let mut sync_mods = action("sync_mods", i18n::t(lang, Key::SyncNow), i18n::t(lang, Key::SyncNow));
    sync_mods.enabled = state.install.is_some();
    rows.push(sync_mods);
    rows.push(action("refresh_mods", i18n::t(lang, Key::Refresh), i18n::t(lang, Key::Refresh)));

    let reset_label = if state.reset_confirm {
        i18n::t(lang, Key::StoreResetSafeConfirm)
    } else {
        i18n::t(lang, Key::StoreResetSafe)
    };
    rows.push(action("reset_safe", reset_label, reset_label));
    rows.push(action("copy_diag", i18n::t(lang, Key::StoreCopyDiag), i18n::t(lang, Key::StoreCopyDiag)));

    rows.push(info(
        "activity_log",
        i18n::t(lang, Key::ActivityLog),
        format!("{} ({} entries)", StateLedger::path_for(&state.config_path).display(), state.ledger_count),
    ));
    rows.push(action(
        "tos_safe_mode",
        i18n::t(lang, Key::ResetToDefaultRoblox),
        i18n::t(lang, Key::ResetToDefaultRoblox),
    ));
    let wizard_label = if state.reset_wizard_confirm {
        "Confirm full reset (click again)"
    } else {
        "Reset wizard (revert integrations)"
    };
    rows.push(action("reset_wizard", wizard_label, wizard_label));
    rows.push(action("kill_roblox", i18n::t(lang, Key::KillRoblox), i18n::t(lang, Key::KillRoblox)));
    rows.push(action("reset_onboarding", i18n::t(lang, Key::ResetIntro), i18n::t(lang, Key::ResetIntro)));

    rows.push(action(
        "run_ping",
        i18n::t(lang, Key::RunPingTest),
        if state.net_busy { i18n::t(lang, Key::Testing) } else { i18n::t(lang, Key::RunPingTest) },
    ));
    let mut ping = rows.pop().unwrap();
    ping.enabled = !state.net_busy;
    rows.push(ping);
    let mut flush = action("flush_dns", i18n::t(lang, Key::FlushDns), i18n::t(lang, Key::FlushDns));
    flush.enabled = !state.action_busy;
    rows.push(flush);
    let adapter = state.net_diag.as_ref().and_then(|d| d.adapter.as_ref()).map(|a| a.name.clone());
    if state.net_diag.as_ref().is_some_and(|d| d.tcp.autotuning_disabled) {
        let mut restore = action(
            "restore_tcp_autotuning",
            "Restore TCP auto-tuning",
            "Restore Normal",
        );
        restore.enabled = !state.action_busy;
        rows.push(restore);
    }
    if let Some(name) = adapter {
        let mut cf = action(
            "dns_cloudflare",
            format!("{} · {name}", i18n::t(lang, Key::CloudflareDns)),
            i18n::t(lang, Key::CloudflareDns),
        );
        cf.enabled = !state.action_busy;
        rows.push(cf);
        let mut google = action(
            "dns_google",
            format!("{} · {name}", i18n::t(lang, Key::GoogleDns)),
            i18n::t(lang, Key::GoogleDns),
        );
        google.enabled = !state.action_busy;
        rows.push(google);
    }
    let mut revert = action("dns_revert", i18n::t(lang, Key::ResetDns), i18n::t(lang, Key::ResetDns));
    revert.enabled = !state.action_busy
        && state.net_diag.as_ref().is_some_and(|d| d.has_dns_backup);
    rows.push(revert);
    let mut allow = action(
        "firewall_allow",
        i18n::t(lang, Key::AllowInFirewall),
        i18n::t(lang, Key::AllowInFirewall),
    );
    allow.enabled = !state.action_busy && state.install.is_some();
    rows.push(allow);
    let mut remove = action(
        "firewall_remove",
        i18n::t(lang, Key::RemoveFirewallRule),
        i18n::t(lang, Key::RemoveFirewallRule),
    );
    remove.enabled = !state.action_busy;
    rows.push(remove);
    rows
}

fn settings_rows(state: &AppState) -> Vec<UiRow> {
    let lang = state.cfg.language;
    let mut rows = Vec::new();
    rows.push(choice("language", i18n::t(lang, Key::SecLanguage), state.cfg.language.as_label()));
    rows.push(choice("theme", i18n::t(lang, Key::SecTheme), theme_label(state.cfg.theme)));
    rows.push(choice("accent", i18n::t(lang, Key::UiAccent), state.cfg.accent.as_label()));
    rows.push(choice(
        "ui_density",
        i18n::t(lang, Key::UiDensity),
        state.cfg.ui_density.as_label(),
    ));
    rows.push(number(
        "ui_scale",
        i18n::t(lang, Key::UiScale),
        format!("{:.2}x", state.cfg.clamped_ui_scale()),
    ));
    rows.push(toggle("crisp_borders", i18n::t(lang, Key::UiCrispBorders), state.cfg.crisp_borders));
    rows.push(toggle("reduce_animations", "Reduce animations", state.cfg.reduce_animations));
    rows.push(toggle(
        "studio_target",
        "Launch Roblox Studio",
        state.cfg.prefer_studio,
    ));
    rows.push(toggle("close_to_tray", i18n::t(lang, Key::CloseToTray), state.cfg.close_to_tray));
    rows.push(toggle(
        "launch_minimized",
        i18n::t(lang, Key::StoreStartMinimized),
        state.cfg.launch_minimized_to_tray,
    ));
    rows.push(toggle("start_with_windows", "Start with Windows", state.startup_enabled));
    rows.push(text("shortcut_name", "Shortcut name", state.shortcut_name.clone(), ""));
    rows.push(text(
        "shortcut_place_id",
        "Shortcut place ID (optional)",
        state.shortcut_place_id.clone(),
        "",
    ));
    rows.push(toggle(
        "shortcut_start_menu",
        "Start Menu shortcut",
        state.shortcut_start_menu,
    ));
    rows.push(action("shortcuts", "Shortcuts", "Create shortcut"));
    rows.push(action("shortcuts_remove", "Remove generated shortcuts", "Remove generated"));
    let mut rpc = toggle("discord_rpc", "Discord Rich Presence (opt-in)", state.cfg.discord_rpc.enabled);
    rpc.enabled = option_env!("RUSTSTRAP_DISCORD_CLIENT_ID").is_some();
    if !rpc.enabled {
        rpc.badge = "Unavailable in this build (no Discord client ID)".into();
    }
    rows.push(rpc);
    rows.push(action("release_check", "Check for updates (manual)", "Check releases"));
    rows
}

fn watcher_log(state: &AppState) -> Vec<SharedString> {
    watcher::tail_watcher_log(&state.config_path, 30)
        .into_iter()
        .map(Into::into)
        .collect()
}

pub fn refresh_ui(ui: &AppWindow, state: &mut AppState) {
    let lang = state.cfg.language;
    theme::apply_theme(ui, &state.cfg, state.visible, state.roblox_running);

    ui.set_first_run_complete(state.cfg.first_run_complete);
    ui.set_current_view(state.current_view.index());
    ui.set_onboarding_step(state.onboarding_step as i32);
    ui.set_view_title(state.current_view.title(lang).into());
    ui.set_version_text(
        state
            .install
            .as_ref()
            .map(|i| i.version_name())
            .unwrap_or_else(|| i18n::t(lang, Key::RobloxMissing).to_string())
            .into(),
    );
    ui.set_app_version_text(env!("CARGO_PKG_VERSION").into());
    ui.set_uri_registered(state.uri_registered);
    ui.set_uri_text(
        if state.uri_registered {
            i18n::t(lang, Key::UriBound)
        } else {
            i18n::t(lang, Key::UriUnbound)
        }
        .into(),
    );
    ui.set_config_path_text(state.config_path.display().to_string().into());
    ui.set_status_tone(state.status.level().tone());
    ui.set_roblox_running(state.roblox_running);
    ui.set_install_found(state.install.is_some());
    ui.set_install_error(state.install_err.clone().unwrap_or_default().into());
    ui.set_net_busy(state.net_busy);
    ui.set_action_busy(state.action_busy);

    ui.set_hero_title("ruststrap".into());
    ui.set_hero_subtitle(i18n::t(lang, Key::HomeHeroSub).into());
    ui.set_recent_title(i18n::t(lang, Key::HomeRecentGames).into());
    ui.set_recent_empty(i18n::t(lang, Key::HomeNoRecent).into());
    ui.set_output_title(i18n::t(lang, Key::SecOutput).into());
    ui.set_flags_title(format!("{} ({})", i18n::t(lang, Key::SecSafeTweaks), state.allowlist.source.label()).into());
    ui.set_verify_title(i18n::t(lang, Key::SecTweaksChecker).into());
    ui.set_history_title(i18n::t(lang, Key::NetHistory).into());
    ui.set_history_empty(i18n::t(lang, Key::NetHistoryEmpty).into());
    ui.set_watcher_log_title(i18n::t(lang, Key::WatchLog).into());
    ui.set_cleaner_title(i18n::t(lang, Key::StoreCleaner).into());
    ui.set_connection_title(i18n::t(lang, Key::SecConnectionTest).into());
    ui.set_filter_text(state.history_filter.clone().into());
    ui.set_filter_hint(i18n::t(lang, Key::HistoryFilterHint).into());
    ui.set_nav_home(i18n::t(lang, Key::NavHome).into());
    ui.set_nav_perf(i18n::t(lang, Key::NavPerformance).into());
    ui.set_nav_network(i18n::t(lang, Key::NavNetwork).into());
    ui.set_nav_storage(i18n::t(lang, Key::NavStorage).into());
    ui.set_nav_settings("Settings".into());
    ui.set_onboarding_step_label(
        match state.onboarding_step {
            0 => i18n::t(lang, Key::StepWelcome),
            1 => i18n::t(lang, Key::StepSetup),
            _ => i18n::t(lang, Key::StepReady),
        }
        .into(),
    );
    ui.set_onboarding_heading(
        match state.onboarding_step {
            0 => i18n::t(lang, Key::SecWelcome),
            1 => i18n::t(lang, Key::SecQuickSetup),
            _ => i18n::t(lang, Key::SecReady),
        }
        .into(),
    );
    ui.set_back_label(i18n::t(lang, Key::Back).into());
    ui.set_next_label(i18n::t(lang, Key::Next).into());
    ui.set_finish_label(i18n::t(lang, Key::GetStarted).into());

    ui.set_chips(ModelRc::new(VecModel::from(build_chips(state))));
    ui.set_home_rows(ModelRc::new(VecModel::from(home_rows(state))));
    ui.set_perf_rows(ModelRc::new(VecModel::from(perf_rows(state))));
    ui.set_network_rows(ModelRc::new(VecModel::from(network_rows(state))));
    ui.set_storage_rows(ModelRc::new(VecModel::from(storage_rows(state))));
    ui.set_settings_rows(ModelRc::new(VecModel::from(settings_rows(state))));
    ui.set_onboarding_rows(ModelRc::new(VecModel::from(onboarding_rows(state))));
    ui.set_recent_games(ModelRc::new(VecModel::from(recent_rows(state))));
    ui.set_history_rows(ModelRc::new(VecModel::from(history_rows(state))));
    let (clean, max_bytes) = cleaner_rows(state);
    ui.set_cleaner_rows(ModelRc::new(VecModel::from(clean)));
    ui.set_cleaner_max_bytes(max_bytes);
    ui.set_probe_rows(ModelRc::new(VecModel::from(probe_rows(state))));
    ui.set_flag_rows(ModelRc::new(VecModel::from(flags_rows(state))));
    ui.set_server_rows(ModelRc::new(VecModel::from(server_rows(state))));
    ui.set_honesty_note(ruststrap::servers::HOP_HONESTY_NOTE.into());
    ui.set_tuning_lines(ModelRc::new(VecModel::from(
        state.tuning_lines.iter().cloned().map(Into::into).collect::<Vec<SharedString>>(),
    )));
    ui.set_launch_log(ModelRc::new(VecModel::from(
        state.launch_log.iter().cloned().map(Into::into).collect::<Vec<SharedString>>(),
    )));
    ui.set_watcher_log(ModelRc::new(VecModel::from(watcher_log(state))));
    ui.set_diag_lines(ModelRc::new(VecModel::from(diag_lines(state))));
    ui.set_verify_lines(ModelRc::new(VecModel::from(verify_lines(state))));
    ui.set_footer_status(state.status.render(lang).into());
    ui.set_status_tone(state.status.level().tone());
    ui.window().request_redraw();
}

/// Filters history and updates only the table model so the filter input keeps focus.
pub fn refresh_history_rows_only(ui: &AppWindow, state: &mut AppState) {
    state.refresh_history_filter();
    ui.set_history_rows(ModelRc::new(VecModel::from(history_rows(state))));
}

pub fn clipboard_text(text: &str) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", "clip"]);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    if let Ok(mut child) = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

#[allow(dead_code)]
pub fn diagnostics_text(state: &AppState) -> String {
    let cfg = &state.cfg;
    let mut s = String::new();
    s.push_str(&format!("ruststrap v{}\n", env!("CARGO_PKG_VERSION")));
    s.push_str(&format!(
        "language={:?} theme={:?} preset={:?} close_to_tray={} reduce_animations={}\n",
        cfg.language, cfg.theme, cfg.active_preset, cfg.close_to_tray, cfg.reduce_animations
    ));
    s.push_str(&format!(
        "cpu={} ({}C/{}T, core_classes={}, detected={})\n",
        state.hw.cpu_name,
        state.hw.physical_cores,
        state.hw.logical_cores,
        state.hw.efficiency_classes,
        state.hw.detected_cpu.as_label()
    ));
    s.push_str(&format!(
        "gpu={} (detected={}, hybrid={})\n",
        state.hw.gpu_name,
        state.hw.detected_gpu.as_label(),
        state.hw.is_hybrid_gpu
    ));
    s.push_str(&format!(
        "roblox_found={} version={}\n",
        state.install.is_some(),
        state
            .install
            .as_ref()
            .map(|i| i.version_name())
            .unwrap_or_default()
    ));
    s.push_str(&format!(
        "fps_cap={:?} xml_framerate_cap={:?} roblox_running={}\n",
        cfg.optimizer.fps_cap,
        state.xml_vault.as_ref().and_then(|v| v.framerate_cap),
        state.roblox_running
    ));
    s.push_str(&format!(
        "flags={} uri_bound={} mods_enabled={} mod_files={}\n",
        cfg.flags.len(),
        state.uri_registered,
        cfg.mods.enabled,
        state.mod_count,
    ));
    s.push_str("--- watcher log (last 30 lines) ---\n");
    for line in watcher::tail_watcher_log(&state.config_path, 30) {
        s.push_str(&line);
        s.push('\n');
    }
    s
}

