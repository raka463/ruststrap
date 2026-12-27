use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Top-level configuration loaded from `config.toml`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProcessPriority {
    Normal,
    #[default]
    AboveNormal,
    High,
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
}
