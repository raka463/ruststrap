use crate::config::{
    Config, ConfigPreset, FlagValue, OptimizerConfig, ProcessPriority, PowerPlanMode,
};
use crate::flags::{self, Allowlist};
use crate::persist;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const PROFILE_SCHEMA_VERSION: u32 = 1;
pub const MAX_PROFILE_JSON_BYTES: usize = 256 * 1024;
pub const MAX_PROFILE_FLAGS: usize = 128;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub schema_version: u32,
    pub name: String,
    pub flags: BTreeMap<String, FlagValue>,
    pub optimizer: OptimizerConfig,
}

impl Profile {
    pub fn from_preset(name: &str, preset: ConfigPreset) -> Self {
        let mut cfg = Config::default();
        cfg.apply_preset(preset);
        Self {
            schema_version: PROFILE_SCHEMA_VERSION,
            name: name.to_string(),
            flags: cfg.flags,
            optimizer: cfg.optimizer,
        }
    }

    pub fn visual() -> Self {
        let mut profile = Self::from_preset("Visual", ConfigPreset::Default);
        profile.flags = BTreeMap::from([
            ("DFIntCSGLevelOfDetailSwitchingDistance".into(), FlagValue::Int(500)),
            ("DFIntCSGLevelOfDetailSwitchingDistanceL12".into(), FlagValue::Int(1000)),
            ("DFIntCSGLevelOfDetailSwitchingDistanceL23".into(), FlagValue::Int(1500)),
            ("DFIntCSGLevelOfDetailSwitchingDistanceL34".into(), FlagValue::Int(2000)),
        ]);
        profile.optimizer.process_priority = ProcessPriority::AboveNormal;
        profile.optimizer.fps_cap = None;
        profile.optimizer.power_plan = PowerPlanMode::Balanced;
        profile.optimizer.high_performance_gpu = true;
        profile.optimizer.disable_fullscreen_optimizations = true;
        profile.optimizer.intel_pcore_affinity = false;
        profile
    }
}

/// Built-in profiles; UI labels: Reset to Default, Balanced, Competitive, Visual, Battery Saver.
pub fn builtin_profiles() -> Vec<Profile> {
    vec![
        Profile::from_preset("Reset to Default", ConfigPreset::Default),
        Profile::from_preset("Balanced", ConfigPreset::Balanced),
        Profile::from_preset("Competitive", ConfigPreset::Competitive),
        Profile::visual(),
        Profile::from_preset("Battery Saver", ConfigPreset::LaptopBattery),
    ]
}

pub fn builtin_profile(id: &str) -> Option<Profile> {
    let key = id.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    match key.as_str() {
        "default" | "reset_to_default" => Some(Profile::from_preset("Reset to Default", ConfigPreset::Default)),
        "balanced" => Some(Profile::from_preset("Balanced", ConfigPreset::Balanced)),
        "competitive" => Some(Profile::from_preset("Competitive", ConfigPreset::Competitive)),
        "visual" => Some(Profile::visual()),
        "laptop_battery" | "battery_saver" => Some(Profile::from_preset("Battery Saver", ConfigPreset::LaptopBattery)),
        _ => None,
    }
}

pub fn builtin_for_preset(preset: ConfigPreset) -> Profile {
    match preset {
        ConfigPreset::Default => Profile::from_preset("Reset to Default", ConfigPreset::Default),
        ConfigPreset::Balanced => Profile::from_preset("Balanced", ConfigPreset::Balanced),
        ConfigPreset::Competitive => Profile::from_preset("Competitive", ConfigPreset::Competitive),
        ConfigPreset::LaptopBattery => Profile::from_preset("Battery Saver", ConfigPreset::LaptopBattery),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileStore {
    pub custom: Vec<Profile>,
}

impl ProfileStore {
    pub fn path_for(config_path: &Path) -> PathBuf {
        config_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|d| d.join("profiles.json"))
            .unwrap_or_else(|| PathBuf::from("profiles.json"))
    }

    pub fn load(config_path: &Path) -> Self {
        fs::read_to_string(Self::path_for(config_path))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, config_path: &Path) -> Result<(), String> {
        persist::atomic_write_json(&Self::path_for(config_path), self)
    }

    pub fn find(&self, name: &str) -> Option<&Profile> {
        self.custom.iter().find(|p| p.name.eq_ignore_ascii_case(name.trim()))
    }

    /// Inserts or replaces a custom profile by case-insensitive name.
    pub fn upsert(&mut self, profile: Profile) {
        if let Some(existing) = self.custom.iter_mut().find(|p| p.name.eq_ignore_ascii_case(&profile.name)) {
            *existing = profile;
        } else {
            self.custom.push(profile);
        }
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.custom.len();
        self.custom.retain(|p| !p.name.eq_ignore_ascii_case(name.trim()));
        self.custom.len() != before
    }

    pub fn names(&self) -> Vec<String> {
        self.custom.iter().map(|p| p.name.clone()).collect()
    }
}

/// Validates schema, safe name, optimizer caps, and every flag against the active allowlist.
pub fn validate_profile(profile: &Profile, allowlist: &Allowlist) -> Result<(), String> {
    if profile.schema_version != PROFILE_SCHEMA_VERSION {
        return Err(format!("unsupported profile schema version {}", profile.schema_version));
    }
    let name = profile.name.trim();
    if name.is_empty() || name.chars().count() > 48 {
        return Err("profile name must be 1..=48 characters".into());
    }
    if name.chars().any(|c| c.is_control()) {
        return Err("profile name contains control characters".into());
    }
    if profile.flags.len() > MAX_PROFILE_FLAGS {
        return Err(format!("profile contains too many flags (max {MAX_PROFILE_FLAGS})"));
    }
    if let Some(cap) = profile.optimizer.fps_cap
        && !(30..=1000).contains(&cap)
    {
        return Err("profile FPS cap must be between 30 and 1000".into());
    }
    for (key, value) in &profile.flags {
        match flags::check_flag(key, value, allowlist) {
            flags::FlagCheckResult::Allowed { .. } => {}
            flags::FlagCheckResult::Blocked { reason } | flags::FlagCheckResult::Invalid { reason } => {
                return Err(format!("profile flag '{key}' rejected: {reason}"));
            }
        }
    }
    Ok(())
}

pub fn import_profile_json(raw: &str, allowlist: &Allowlist) -> Result<Profile, String> {
    if raw.len() > MAX_PROFILE_JSON_BYTES {
        return Err(format!("profile import exceeds {MAX_PROFILE_JSON_BYTES} bytes"));
    }
    let mut profile: Profile = serde_json::from_str(raw)
        .map_err(|e| format!("invalid profile JSON: {e}"))?;
    profile.name = profile.name.trim().to_string();
    validate_profile(&profile, allowlist)?;
    Ok(profile)
}

pub fn export_profile_json(profile: &Profile, allowlist: &Allowlist) -> Result<String, String> {
    validate_profile(profile, allowlist)?;
    let mut body = serde_json::to_string_pretty(profile)
        .map_err(|e| format!("failed to serialize profile: {e}"))?;
    body.push('\n');
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_active_preset_maps_to_builtin_profile() {
        let mut cfg = Config::default();
        cfg.active_preset = ConfigPreset::Competitive;
        let profile = builtin_for_preset(cfg.active_preset);
        assert_eq!(profile.name, "Competitive");
        assert_eq!(profile.optimizer.fps_cap, Some(240));
        assert!(profile.flags.contains_key("FIntGrassMovementReducedMotionFactor"));
        assert!(builtin_profile("laptop_battery").unwrap().name == "Battery Saver");
        assert!(builtin_profile("visual").unwrap().flags.len() == 4);
    }

    #[test]
    fn import_rejects_unknown_field_oversize_and_blocked_flags() {
        let allowlist = Allowlist::built_in();
        let unknown = r#"{"schema_version":1,"name":"X","flags":{},"optimizer":{},"extra":1}"#;
        assert!(import_profile_json(unknown, &allowlist).is_err());
        let oversize = "x".repeat(MAX_PROFILE_JSON_BYTES + 1);
        assert!(import_profile_json(&oversize, &allowlist).is_err());
        let mut profile = Profile::from_preset("Blocked", ConfigPreset::Default);
        profile.flags.insert("NotAllowedFlag".into(), FlagValue::Bool(true));
        let raw = serde_json::to_string(&profile).unwrap();
        assert!(import_profile_json(&raw, &allowlist).is_err());
        // A valid built-in round-trips.
        let raw = export_profile_json(&builtin_profile("competitive").unwrap(), &allowlist).unwrap();
        let parsed = import_profile_json(&raw, &allowlist).unwrap();
        assert_eq!(parsed.name, "Competitive");
    }

    #[test]
    fn applying_profile_preserves_ui_and_watcher_privacy_settings() {
        let mut cfg = Config::default();
        cfg.theme = crate::config::ThemeMode::Amoled;
        cfg.close_to_tray = false;
        cfg.watcher.ipinfo_fallback = false;
        cfg.watcher.server_region_toast = false;
        cfg.optimizer.fps_cap = Some(60);
        let profile = builtin_profile("visual").unwrap();
        cfg.apply_profile(&profile);
        assert_eq!(cfg.theme, crate::config::ThemeMode::Amoled);
        assert!(!cfg.close_to_tray);
        assert!(!cfg.watcher.ipinfo_fallback);
        assert!(!cfg.watcher.server_region_toast);
        assert_eq!(cfg.optimizer.fps_cap, None);
        assert_eq!(cfg.active_profile.as_deref(), Some("Visual"));
    }

    #[test]
    fn borderless_guard_survives_competitive_profile() {
        let mut cfg = Config::default();
        cfg.watcher.server_region_toast = true;
        cfg.optimizer.disable_fullscreen_optimizations = false;
        let profile = builtin_profile("competitive").unwrap();
        cfg.apply_profile(&profile);
        assert!(cfg.watcher.server_region_toast);
        assert!(!cfg.optimizer.disable_fullscreen_optimizations);
    }

    #[test]
    fn store_upsert_clone_and_remove_roundtrip() {
        let dir = std::env::temp_dir().join(format!("ruststrap_profiles_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.toml");
        let mut store = ProfileStore::default();
        let mut p = builtin_profile("visual").unwrap();
        p.name = "My Visual".into();
        store.upsert(p.clone());
        store.save(&cfg_path).unwrap();
        let loaded = ProfileStore::load(&cfg_path);
        assert_eq!(loaded.find("my visual").unwrap().name, "My Visual");
        let mut changed = p;
        changed.optimizer.fps_cap = Some(120);
        store.upsert(changed);
        assert_eq!(store.custom.len(), 1);
        assert!(store.remove("MY VISUAL"));
        assert!(store.custom.is_empty());
        let _ = fs::remove_dir_all(dir);
    }
}
