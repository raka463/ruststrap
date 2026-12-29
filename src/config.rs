use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// UI language persisted in `config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    En,
    Id,
    Zh,
    Tl,
    Es,
    Pt,
    Fr,
    De,
    Ru,
}

impl Language {
    pub const ALL: [Self; 9] = [
        Self::En,
        Self::Id,
        Self::Zh,
        Self::Tl,
        Self::Es,
        Self::Pt,
        Self::Fr,
        Self::De,
        Self::Ru,
    ];

    pub const fn as_label(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Id => "Bahasa Indonesia",
            Self::Zh => "中文",
            Self::Tl => "Filipino",
            Self::Es => "Español",
            Self::Pt => "Português",
            Self::Fr => "Français",
            Self::De => "Deutsch",
            Self::Ru => "Русский",
        }
    }
}

/// UI color theme persisted in `config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    Amoled,
}

/// Lightweight accent choice for the native egui palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AccentMode {
    Cyan,
    Blue,
    #[default]
    Amber,
    Emerald,
    Rose,
    Mono,
}

impl AccentMode {
    pub const ALL: [Self; 6] = [
        Self::Cyan,
        Self::Blue,
        Self::Amber,
        Self::Emerald,
        Self::Rose,
        Self::Mono,
    ];

    pub const fn as_label(self) -> &'static str {
        match self {
            Self::Cyan => "Cyan",
            Self::Blue => "Blue",
            Self::Amber => "Amber",
            Self::Emerald => "Emerald",
            Self::Rose => "Rose",
            Self::Mono => "Mono",
        }
    }
}

/// Existing-layout spacing density.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiDensity {
    Compact,
    #[default]
    Standard,
    Comfortable,
}

impl UiDensity {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Standard, Self::Comfortable];

    pub const fn as_label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Standard => "Standard",
            Self::Comfortable => "Comfortable",
        }
    }
}

/// CPU architecture profile (auto-detected or manually overridden).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CpuProfile {
    #[default]
    Auto,
    IntelHybrid,
    AmdDualCcdX3d,
    AmdSingleCcdOrStandard,
    LowEndLaptop,
}

impl CpuProfile {
    pub const ALL: [Self; 5] = [
        Self::Auto,
        Self::IntelHybrid,
        Self::AmdDualCcdX3d,
        Self::AmdSingleCcdOrStandard,
        Self::LowEndLaptop,
    ];

    pub const fn as_label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::IntelHybrid => "Intel Hybrid",
            Self::AmdDualCcdX3d => "AMD Dual-CCD X3D",
            Self::AmdSingleCcdOrStandard => "AMD Single-CCD / Standard",
            Self::LowEndLaptop => "Low-End Laptop",
        }
    }
}

/// GPU vendor profile (auto-detected or manually overridden).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GpuProfile {
    #[default]
    Auto,
    Nvidia,
    Amd,
    IntelDiscreteOrIgpu,
}

impl GpuProfile {
    pub const ALL: [Self; 4] = [
        Self::Auto,
        Self::Nvidia,
        Self::Amd,
        Self::IntelDiscreteOrIgpu,
    ];

    pub const fn as_label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Nvidia => "NVIDIA",
            Self::Amd => "AMD",
            Self::IntelDiscreteOrIgpu => "Intel (Discrete / iGPU)",
        }
    }
}

/// Optional temporary Windows power plan switch while Roblox runs.
/// Blocked automatically for `AmdDualCcdX3d` to preserve CCD1 core parking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PowerPlanMode {
    #[default]
    Balanced,
    HighPerformance,
    UltimatePerformance,
}

impl PowerPlanMode {
    pub const ALL: [Self; 3] = [
        Self::Balanced,
        Self::HighPerformance,
        Self::UltimatePerformance,
    ];

    pub const fn as_label(self) -> &'static str {
        match self {
            Self::Balanced => "Balanced (Stock)",
            Self::HighPerformance => "High Performance (Temp)",
            Self::UltimatePerformance => "Ultimate Performance (Temp)",
        }
    }

    pub const fn guid(self) -> Option<&'static str> {
        match self {
            Self::Balanced => None,
            Self::HighPerformance => Some("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"),
            Self::UltimatePerformance => Some("e9a42b02-d5df-448d-aa00-03f14749eb61"),
        }
    }
}

/// Named configuration presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ConfigPreset {
    #[default]
    Default,
    Balanced,
    Competitive,
    LaptopBattery,
}

impl ConfigPreset {
    /// Cycle order for the Home quick-preset chips.
    #[allow(dead_code)] // ponytail: kept as the canonical ordering; add when a preset carousel ships
    pub const ALL: [Self; 4] = [
        Self::Default,
        Self::Balanced,
        Self::Competitive,
        Self::LaptopBattery,
    ];
}

/// Saved window rectangle in logical points (restored and clamped on startup).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize, Default)]
pub struct WindowBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Smallest sensible window size (clamped further if a monitor is smaller).
pub const MIN_WINDOW_WIDTH: f32 = 860.0;
pub const MIN_WINDOW_HEIGHT: f32 = 560.0;

/// Monitor rectangle as `(x, y, width, height)` in logical points.
pub type MonitorRect = (f32, f32, f32, f32);

/// Clamps saved window bounds to the available monitors so an off-screen window
/// can never be restored. Falls back to a sensible primary-screen placement.
pub fn clamp_window_bounds(bounds: WindowBounds, monitors: &[MonitorRect]) -> WindowBounds {
    let Some(&(mx, my, mw, mh)) = monitors.first() else {
        return WindowBounds {
            x: 40.0,
            y: 40.0,
            width: bounds.width.max(MIN_WINDOW_WIDTH),
            height: bounds.height.max(MIN_WINDOW_HEIGHT),
        };
    };

    let mut width = bounds.width.max(MIN_WINDOW_WIDTH);
    let mut height = bounds.height.max(MIN_WINDOW_HEIGHT);

    // Pick the monitor with the largest overlap with the saved window, else the first one.
    let saved = (bounds.x, bounds.y, width.max(1.0), height.max(1.0));
    let mut best = (mx, my, mw, mh);
    let mut best_area = overlap_area(saved, best);
    for &m in &monitors[1..] {
        let area = overlap_area(saved, m);
        if area > best_area {
            best_area = area;
            best = m;
        }
    }
    let (mx, my, mw, mh) = best;
    let mw = mw.max(1.0);
    let mh = mh.max(1.0);

    width = width.min(mw);
    height = height.min(mh);

    let max_x = mx + (mw - width).max(0.0);
    let max_y = my + (mh - height).max(0.0);
    let x = if bounds.x.is_finite() {
        bounds.x.clamp(mx, max_x)
    } else {
        mx
    };
    let y = if bounds.y.is_finite() {
        bounds.y.clamp(my, max_y)
    } else {
        my
    };

    WindowBounds {
        x,
        y,
        width,
        height,
    }
}

fn overlap_area(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> f32 {
    let x0 = a.0.max(b.0);
    let y0 = a.1.max(b.1);
    let x1 = (a.0 + a.2).min(b.0 + b.2);
    let y1 = (a.1 + a.3).min(b.1 + b.3);
    (x1 - x0).max(0.0) * (y1 - y0).max(0.0)
}

fn default_true() -> bool {
    true
}

/// Top-level configuration loaded from `config.toml`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    pub theme: ThemeMode,
    pub language: Language,
    /// Accent preset; rendered with existing palette tokens, no retained UI assets.
    pub accent: AccentMode,
    /// UI point scale, clamped when applied to protect usable layouts.
    pub ui_scale: f32,
    /// Tightens or loosens existing card spacing without extra rendering work.
    pub ui_density: UiDensity,
    /// Uses stronger card borders for high-contrast layouts.
    pub crisp_borders: bool,
    /// Disables Slint transitions, reveals, and the live status pulse.
    #[serde(default)]
    pub reduce_animations: bool,
    pub first_run_complete: bool,
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
    /// Start hidden in the tray when launched as `ruststrap.exe --ui`.
    pub launch_minimized_to_tray: bool,
    pub active_preset: ConfigPreset,
    /// Prefer launching Roblox Studio; Studio never receives Player flags/mods/optimizer settings.
    #[serde(default)]
    pub prefer_studio: bool,
    /// Last applied named profile (built-in or custom); legacy configs leave this unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_profile: Option<String>,
    /// Last saved window rectangle (clamped on startup).
    #[serde(default)]
    pub window_bounds: Option<WindowBounds>,
    pub mods: ModsConfig,
    #[serde(default)]
    pub font_swap: FontSwapConfig,
    pub optimizer: OptimizerConfig,
    pub watcher: WatcherConfig,
    #[serde(default)]
    pub discord_rpc: DiscordRpcConfig,
    pub cleaner: CleanerConfig,
    /// Allowlisted Roblox FastFlags written to `ClientAppSettings.json`.
    pub flags: BTreeMap<String, FlagValue>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            language: Language::En,
            accent: AccentMode::Amber,
            ui_scale: 1.0,
            ui_density: UiDensity::Standard,
            crisp_borders: false,
            reduce_animations: false,
            first_run_complete: false,
            close_to_tray: true,
            launch_minimized_to_tray: false,
            active_preset: ConfigPreset::Default,
            prefer_studio: false,
            active_profile: None,
            window_bounds: None,
            mods: ModsConfig::default(),
            font_swap: FontSwapConfig::default(),
            optimizer: OptimizerConfig::default(),
            watcher: WatcherConfig::default(),
            discord_rpc: DiscordRpcConfig::default(),
            cleaner: CleanerConfig::default(),
            flags: default_flags(),
        }
    }
}

pub fn default_flags() -> BTreeMap<String, FlagValue> {
    let mut flags = BTreeMap::new();
    flags.insert(
        "DFIntCSGLevelOfDetailSwitchingDistance".to_string(),
        FlagValue::Int(250),
    );
    flags.insert(
        "DFIntCSGLevelOfDetailSwitchingDistanceL12".to_string(),
        FlagValue::Int(500),
    );
    flags.insert(
        "DFIntCSGLevelOfDetailSwitchingDistanceL23".to_string(),
        FlagValue::Int(750),
    );
    flags.insert(
        "DFIntCSGLevelOfDetailSwitchingDistanceL34".to_string(),
        FlagValue::Int(1000),
    );
    flags
}

/// Configuration for optional local asset overrides.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct FontSwapConfig {
    pub enabled: bool,
    pub pack: Option<String>,
}

/// Configuration for mirroring local asset overrides into Roblox.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct ModsConfig {
    pub enabled: bool,
    pub dir: PathBuf,
    /// Per-mod disable list (top-level mod IDs); empty means all mods enabled.
    #[serde(default)]
    pub disabled: std::collections::BTreeSet<String>,
}

impl Default for ModsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            dir: PathBuf::from("mods"),
            disabled: std::collections::BTreeSet::new(),
        }
    }
}

/// Process priority class applied to `RobloxPlayerBeta.exe` after launch.
/// Intentionally excludes `Realtime` to prevent system starvation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProcessPriority {
    Normal,
    #[default]
    AboveNormal,
    High,
}

impl ProcessPriority {
    pub const ALL: [Self; 3] = [Self::Normal, Self::AboveNormal, Self::High];

    pub const fn as_label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::AboveNormal => "Above Normal",
            Self::High => "High",
        }
    }
}

/// System and engine optimizations applied before/after launching Roblox.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct OptimizerConfig {
    /// Writes `GpuPreference=2;` (High Performance GPU) in DirectX UserGpuPreferences.
    pub high_performance_gpu: bool,
    /// Disables Windows Fullscreen Optimizations via `AppCompatFlags\Layers`.
    pub disable_fullscreen_optimizations: bool,
    /// Priority class applied to the spawned Roblox process.
    pub process_priority: ProcessPriority,
    /// Optional FPS cap written to `GlobalBasicSettings_13.xml` (`FramerateCap`).
    pub fps_cap: Option<u32>,
    /// Manual CPU profile override (defaults to `Auto`).
    pub cpu_profile: CpuProfile,
    /// Manual GPU profile override (defaults to `Auto`).
    pub gpu_profile: GpuProfile,
    /// Opt-in P-core-only process affinity for Intel hybrid CPUs (default OFF).
    pub intel_pcore_affinity: bool,
    /// Opt-in temporary power plan switch for non-X3D CPUs (auto-reverted on exit).
    pub power_plan: PowerPlanMode,
    /// Display refresh rate hint (Hz) for the G-SYNC / FreeSync `refresh - 3` FPS cap tip.
    pub monitor_refresh_hz: u32,
}

impl Default for OptimizerConfig {
    fn default() -> Self {
        Self {
            high_performance_gpu: true,
            disable_fullscreen_optimizations: true,
            process_priority: ProcessPriority::AboveNormal,
            fps_cap: None,
            cpu_profile: CpuProfile::Auto,
            gpu_profile: GpuProfile::Auto,
            intel_pcore_affinity: false,
            power_plan: PowerPlanMode::Balanced,
            monitor_refresh_hz: 144,
        }
    }
}

/// Opt-in background watcher settings (server region toast + power plan revert).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct WatcherConfig {
    /// Show Windows toast notifications when joining a Roblox server (Local Log Read, Opt-In).
    pub server_region_toast: bool,
    /// Send server region toasts silently (no sound).
    pub silent_toast: bool,
    /// Optional preferred region label (e.g. "Singapore", "Dallas") for distance tagging.
    pub preferred_region: String,
    /// Optional online lookup via `https://ipinfo.io/<ip>/json` (strictly OFF by default).
    pub ipinfo_fallback: bool,
}

impl Default for WatcherConfig {
    fn default() -> Self {
        Self {
            server_region_toast: false,
            silent_toast: false,
            preferred_region: String::new(),
            ipinfo_fallback: false,
        }
    }
}

/// Opt-in Discord Rich Presence from BloxstrapRPC log messages (off by default).
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct DiscordRpcConfig {
    pub enabled: bool,
}

/// Cleaner preferences.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct CleanerConfig {
    /// Only delete cache files older than this many days when cleaning (0 = all eligible).
    pub min_age_days: u32,
}

impl Default for CleanerConfig {
    fn default() -> Self {
        Self { min_age_days: 7 }
    }
}

/// Typed primitive value supported in `ClientAppSettings.json`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum FlagValue {
    Bool(bool),
    Int(i64),
    String(String),
}

impl std::fmt::Display for FlagValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bool(b) => write!(f, "{b}"),
            Self::Int(i) => write!(f, "{i}"),
            Self::String(s) => write!(f, "{s}"),
        }
    }
}

impl Config {
    /// Resolves `config.toml` deterministically to `%LocalAppData%\ruststrap\config.toml`.
    /// Only uses an exe-adjacent `config.toml` if `portable.txt` sits beside the executable.
    /// Migrates an existing sibling `config.toml` once if the AppData file does not exist yet.
    pub fn default_path() -> PathBuf {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf));

        let local_appdata = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty());

        Self::resolve_path_with(exe_dir.as_deref(), local_appdata.as_deref())
    }

    pub(crate) fn resolve_path_with(
        exe_dir: Option<&Path>,
        local_appdata: Option<&Path>,
    ) -> PathBuf {
        if let Some(dir) = exe_dir
            && dir.join("portable.txt").is_file()
        {
            return dir.join("config.toml");
        }

        let target = match local_appdata {
            Some(base) => base.join("ruststrap").join("config.toml"),
            None => return exe_dir
                .map(|d| d.join("config.toml"))
                .unwrap_or_else(|| PathBuf::from("config.toml")),
        };

        // One-time migration from sibling config.toml into %LocalAppData%\ruststrap\config.toml.
        if !target.exists()
            && let Some(dir) = exe_dir
        {
            let sibling = dir.join("config.toml");
            if sibling.is_file()
                && let Some(parent) = target.parent()
                && fs::create_dir_all(parent).is_ok()
            {
                let _ = fs::copy(&sibling, &target);
            }
        }

        target
    }

    /// Loads `config.toml` from `path`, falling back to defaults if the file does not exist.
    pub fn load(path: &Path) -> Result<(Self, bool), String> {
        if !path.exists() {
            return Ok((Self::default(), false));
        }

        let raw = fs::read_to_string(path)
            .map_err(|e| format!("failed to read config '{}': {e}", path.display()))?;
        let mut cfg: Self = toml::from_str(&raw)
            .map_err(|e| format!("failed to parse config '{}': {e}", path.display()))?;
        cfg.enforce_borderless_guard();
        Ok((cfg, true))
    }

    /// Persists the configuration atomically to `path` (temp file + rename).
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create config dir '{}': {e}", parent.display()))?;
        }

        // Never persist "Reduce Display Lag" while the server region popup needs borderless mode.
        let mut sanitized = self.clone();
        sanitized.enforce_borderless_guard();
        let body = toml::to_string_pretty(&sanitized)
            .map_err(|e| format!("failed to serialize config.toml: {e}"))?;
        crate::persist::atomic_write(path, body.as_bytes())
    }

    /// Resolves `mods.dir` relative to the config file's parent directory when relative.
    pub fn resolve_mods_dir(&self, config_path: &Path) -> PathBuf {
        if self.mods.dir.is_absolute() {
            return self.mods.dir.clone();
        }
        match config_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            Some(base) => base.join(&self.mods.dir),
            None => self.mods.dir.clone(),
        }
    }

    pub fn clamped_ui_scale(&self) -> f32 {
        self.ui_scale.clamp(0.9, 1.25)
    }

    /// Returns `true` if the headless `--watch` subprocess should be spawned on launch.
    pub fn needs_watcher(&self, power_plan_switched: bool) -> bool {
        self.watcher.server_region_toast || power_plan_switched || self.discord_rpc.enabled
    }

    /// Native Windows toasts over exclusive fullscreen are unreliable; when the server
    /// region popup is enabled, borderless compatibility (Fullscreen Optimizations ON) is
    /// enforced and "Reduce Display Lag" (`disable_fullscreen_optimizations`) is forced off.
    ///
    /// Returns `true` when a value had to be changed.
    pub fn enforce_borderless_guard(&mut self) -> bool {
        if self.watcher.server_region_toast && self.optimizer.disable_fullscreen_optimizations {
            self.optimizer.disable_fullscreen_optimizations = false;
            true
        } else {
            false
        }
    }

    /// Applies a named preset to optimizer/flags/watcher fields without wiping `first_run_complete`.
    pub fn apply_preset(&mut self, preset: ConfigPreset) {
        self.active_preset = preset;
        match preset {
            ConfigPreset::Default => {
                self.optimizer.high_performance_gpu = true;
                self.optimizer.disable_fullscreen_optimizations = true;
                self.optimizer.process_priority = ProcessPriority::AboveNormal;
                self.optimizer.fps_cap = None;
                self.optimizer.power_plan = PowerPlanMode::Balanced;
                self.optimizer.intel_pcore_affinity = false;
                self.flags = default_flags();
            }
            ConfigPreset::Balanced => {
                self.optimizer.high_performance_gpu = true;
                self.optimizer.disable_fullscreen_optimizations = true;
                self.optimizer.process_priority = ProcessPriority::AboveNormal;
                self.optimizer.fps_cap = Some(self.optimizer.monitor_refresh_hz.saturating_sub(3).max(60));
                self.optimizer.power_plan = PowerPlanMode::Balanced;
                self.flags = default_flags();
            }
            ConfigPreset::Competitive => {
                self.optimizer.high_performance_gpu = true;
                self.optimizer.disable_fullscreen_optimizations = true;
                self.optimizer.process_priority = ProcessPriority::High;
                self.optimizer.fps_cap = Some(240);
                self.flags = default_flags();
                self.flags.insert(
                    "FIntGrassMovementReducedMotionFactor".to_string(),
                    FlagValue::Int(0),
                );
            }
            ConfigPreset::LaptopBattery => {
                self.optimizer.high_performance_gpu = false;
                self.optimizer.disable_fullscreen_optimizations = false;
                self.optimizer.process_priority = ProcessPriority::Normal;
                self.optimizer.fps_cap = Some(60);
                self.optimizer.power_plan = PowerPlanMode::Balanced;
                self.optimizer.intel_pcore_affinity = false;
                let mut flags = BTreeMap::new();
                flags.insert(
                    "DFIntCSGLevelOfDetailSwitchingDistance".to_string(),
                    FlagValue::Int(125),
                );
                flags.insert(
                    "DFIntCSGLevelOfDetailSwitchingDistanceL12".to_string(),
                    FlagValue::Int(250),
                );
                flags.insert(
                    "FIntGrassMovementReducedMotionFactor".to_string(),
                    FlagValue::Int(0),
                );
                self.flags = flags;
            }
        }
        self.enforce_borderless_guard();
    }

    /// Applies a named profile's flags and optimizer settings without touching UI/network/privacy settings.
    pub fn apply_profile(&mut self, profile: &crate::profiles::Profile) {
        self.flags = profile.flags.clone();
        self.optimizer = profile.optimizer.clone();
        self.active_profile = Some(profile.name.clone());
        self.enforce_borderless_guard();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ruststrap_cfg_test_{tag}_{nanos}"));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn save_reload_preserves_first_run_complete() {
        let dir = unique_temp_dir("persist");
        let path = dir.join("config.toml");

        let mut cfg = Config::default();
        assert!(!cfg.first_run_complete);
        cfg.first_run_complete = true;
        cfg.theme = ThemeMode::Light;
        cfg.watcher.server_region_toast = true;
        cfg.watcher.preferred_region = "Singapore".to_string();
        cfg.save(&path).expect("save should succeed");

        let (reloaded, loaded) = Config::load(&path).expect("load should succeed");
        assert!(loaded);
        assert!(reloaded.first_run_complete);
        assert_eq!(reloaded.theme, ThemeMode::Light);
        assert!(reloaded.watcher.server_region_toast);
        assert_eq!(reloaded.watcher.preferred_region, "Singapore");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_preferences_roundtrip_with_scale_clamp() {
        let dir = unique_temp_dir("ui_prefs");
        let path = dir.join("config.toml");
        let mut cfg = Config::default();
        cfg.accent = AccentMode::Emerald;
        cfg.ui_scale = 2.0;
        cfg.ui_density = UiDensity::Compact;
        cfg.crisp_borders = true;
        cfg.save(&path).unwrap();

        let (reloaded, _) = Config::load(&path).unwrap();
        assert_eq!(reloaded.accent, AccentMode::Emerald);
        assert_eq!(reloaded.ui_scale, 2.0);
        assert_eq!(reloaded.clamped_ui_scale(), 1.25);
        assert_eq!(reloaded.ui_density, UiDensity::Compact);
        assert!(reloaded.crisp_borders);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_toml_loads_with_defaults() {
        let dir = unique_temp_dir("legacy");
        let path = dir.join("config.toml");
        let legacy = r#"
theme = "dark"
first_run_complete = true

[mods]
enabled = false
dir = "custom_mods"

[optimizer]
high_performance_gpu = true
disable_fullscreen_optimizations = false
process_priority = "high"

[flags]
DFIntCSGLevelOfDetailSwitchingDistance = 200
"#;
        fs::write(&path, legacy).expect("write legacy");

        let (cfg, loaded) = Config::load(&path).expect("legacy load should succeed");
        assert!(loaded);
        assert!(cfg.first_run_complete);
        assert!(!cfg.mods.enabled);
        assert_eq!(cfg.optimizer.process_priority, ProcessPriority::High);
        assert_eq!(cfg.optimizer.cpu_profile, CpuProfile::Auto);
        assert_eq!(cfg.optimizer.gpu_profile, GpuProfile::Auto);
        assert!(!cfg.optimizer.intel_pcore_affinity);
        assert_eq!(cfg.optimizer.power_plan, PowerPlanMode::Balanced);
        assert!(!cfg.watcher.server_region_toast);
        assert!(!cfg.watcher.ipinfo_fallback);
        assert!(!cfg.launch_minimized_to_tray);
        assert_eq!(cfg.cleaner.min_age_days, 7);
        assert_eq!(cfg.accent, AccentMode::Amber);
        assert_eq!(cfg.clamped_ui_scale(), 1.0);
        assert_eq!(cfg.ui_density, UiDensity::Standard);
        assert!(!cfg.crisp_borders);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn portable_txt_and_one_time_migration() {
        let dir = unique_temp_dir("paths");
        let exe_dir = dir.join("exe");
        let appdata = dir.join("appdata");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(&appdata).unwrap();

        // Sibling migration when AppData config is missing
        let sibling = exe_dir.join("config.toml");
        fs::write(&sibling, "first_run_complete = true\n").unwrap();
        let resolved = Config::resolve_path_with(Some(&exe_dir), Some(&appdata));
        assert_eq!(resolved, appdata.join("ruststrap").join("config.toml"));
        assert!(resolved.is_file());

        // portable.txt forces exe-adjacent config.toml
        fs::write(exe_dir.join("portable.txt"), "").unwrap();
        let portable = Config::resolve_path_with(Some(&exe_dir), Some(&appdata));
        assert_eq!(portable, sibling);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn close_to_tray_defaults_true_and_roundtrips_false() {
        let dir = unique_temp_dir("tray");
        let path = dir.join("config.toml");
        fs::write(&path, "first_run_complete = true\n").unwrap();

        let (cfg, _) = Config::load(&path).unwrap();
        assert!(cfg.close_to_tray);

        let mut cfg2 = cfg;
        cfg2.close_to_tray = false;
        cfg2.save(&path).unwrap();

        let (reloaded, _) = Config::load(&path).unwrap();
        assert!(!reloaded.close_to_tray);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn borderless_guard_suppresses_reduce_display_lag_when_region_popup_on() {
        let mut cfg = Config::default();
        cfg.watcher.server_region_toast = true;
        cfg.optimizer.disable_fullscreen_optimizations = true;
        assert!(cfg.enforce_borderless_guard());
        assert!(!cfg.optimizer.disable_fullscreen_optimizations);
        assert!(!cfg.enforce_borderless_guard(), "second guard pass is a no-op");

        // Preset application must keep borderless mode while popup is enabled.
        cfg.apply_preset(ConfigPreset::Competitive);
        assert!(!cfg.optimizer.disable_fullscreen_optimizations);

        // Saving sanitizes legacy/hand-edited values too.
        let dir = unique_temp_dir("borderless");
        let path = dir.join("config.toml");
        cfg.optimizer.disable_fullscreen_optimizations = true;
        cfg.save(&path).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("server_region_toast = true"));
        let (reloaded, _) = Config::load(&path).unwrap();
        assert!(!reloaded.optimizer.disable_fullscreen_optimizations);
        assert!(reloaded.watcher.server_region_toast);

        // A hand-edited TOML with both on is sanitized on load.
        let legacy = "first_run_complete = true\n[optimizer]\ndisable_fullscreen_optimizations = true\n[watcher]\nserver_region_toast = true\n";
        fs::write(&path, legacy).unwrap();
        let (loaded, _) = Config::load(&path).unwrap();
        assert!(!loaded.optimizer.disable_fullscreen_optimizations);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn window_bounds_clamp_to_monitor_and_min_size() {
        let monitors = [(0.0, 0.0, 1920.0, 1080.0), (1920.0, 0.0, 1920.0, 1080.0)];

        // Off-screen coordinates are pulled back onto the monitor.
        let off = clamp_window_bounds(
            WindowBounds { x: 90_000.0, y: -5_000.0, width: 1000.0, height: 700.0 },
            &monitors,
        );
        assert!(off.x >= 0.0 && off.x + off.width <= 1920.0);
        assert!(off.y >= 0.0 && off.y + off.height <= 1080.0);
        assert_eq!(off.width, 1000.0);
        assert_eq!(off.height, 700.0);

        // Tiny sizes grow to the minimum, huge sizes shrink to the monitor.
        let tiny = clamp_window_bounds(
            WindowBounds { x: 100.0, y: 100.0, width: 300.0, height: 200.0 },
            &monitors,
        );
        assert_eq!(tiny.width, MIN_WINDOW_WIDTH);
        assert_eq!(tiny.height, MIN_WINDOW_HEIGHT);

        let huge = clamp_window_bounds(
            WindowBounds { x: -4000.0, y: 0.0, width: 9000.0, height: 5000.0 },
            &monitors,
        );
        assert_eq!(huge.width, 1920.0);
        assert_eq!(huge.height, 1080.0);
        assert_eq!((huge.x, huge.y), (0.0, 0.0));

        // Bounds on the secondary monitor stay there.
        let secondary = clamp_window_bounds(
            WindowBounds { x: 2000.0, y: 40.0, width: 900.0, height: 600.0 },
            &monitors,
        );
        assert!(secondary.x >= 1920.0 && secondary.x + secondary.width <= 3840.0);

        // No monitors at all → safe default fallback.
        let fallback = clamp_window_bounds(WindowBounds::default(), &[]);
        assert_eq!(fallback.x, 40.0);
        assert!(fallback.width >= MIN_WINDOW_WIDTH);
    }
}
