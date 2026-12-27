use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// UI color theme persisted in `config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

/// Top-level configuration loaded from `config.toml`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    pub theme: ThemeMode,
    pub first_run_complete: bool,
    pub mods: ModsConfig,
    pub optimizer: OptimizerConfig,
    /// Allowlisted Roblox FastFlags written to `ClientAppSettings.json`.
    pub flags: BTreeMap<String, FlagValue>,
}

impl Default for Config {
    fn default() -> Self {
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

        Self {
            theme: ThemeMode::Dark,
            first_run_complete: false,
            mods: ModsConfig::default(),
            optimizer: OptimizerConfig::default(),
            flags,
        }
    }
}

/// Configuration for mirroring local asset overrides into Roblox.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct ModsConfig {
    pub enabled: bool,
    pub dir: PathBuf,
}

impl Default for ModsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            dir: PathBuf::from("mods"),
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
#[derive(Debug, Clone, Deserialize, Serialize)]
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
}

impl Default for OptimizerConfig {
    fn default() -> Self {
        Self {
            high_performance_gpu: true,
            disable_fullscreen_optimizations: true,
            process_priority: ProcessPriority::AboveNormal,
            fps_cap: None,
        }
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
    /// Resolves `config.toml` next to the executable first, then in the current directory.
    pub fn default_path() -> PathBuf {
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            let candidate = dir.join("config.toml");
            if candidate.exists() {
                return candidate;
            }
        }
        PathBuf::from("config.toml")
    }

    /// Loads `config.toml` from `path`, falling back to defaults if the file does not exist.
    pub fn load(path: &Path) -> Result<(Self, bool), String> {
        if !path.exists() {
            return Ok((Self::default(), false));
        }

        let raw = fs::read_to_string(path)
            .map_err(|e| format!("failed to read config '{}': {e}", path.display()))?;
        let cfg: Self = toml::from_str(&raw)
            .map_err(|e| format!("failed to parse config '{}': {e}", path.display()))?;
        Ok((cfg, true))
    }

    /// Persists the configuration atomically to `path`.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create config dir '{}': {e}", parent.display()))?;
        }

        let body = toml::to_string_pretty(self)
            .map_err(|e| format!("failed to serialize config.toml: {e}"))?;
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, body)
            .map_err(|e| format!("failed to write temp config '{}': {e}", tmp.display()))?;
        if let Err(e) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("failed to replace '{}': {e}", path.display()));
        }
        Ok(())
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
}
