use crate::config::{CpuProfile, FlagValue, GpuProfile, PowerPlanMode};
use std::collections::BTreeMap;
use std::process::Command;

/// Hardware topology and vendor summary detected at runtime.
#[derive(Debug, Clone)]
pub struct HardwareInfo {
    pub cpu_name: String,
    pub gpu_name: String,
    pub physical_cores: usize,
    pub logical_cores: usize,
    /// Distinct `EfficiencyClass` values seen across `RelationProcessorCore` entries.
    pub efficiency_classes: usize,
    /// Bitmask of logical processors belonging to the highest `EfficiencyClass` (P-cores).
    pub pcore_affinity_mask: Option<usize>,
    pub detected_cpu: CpuProfile,
    pub detected_gpu: GpuProfile,
    pub is_hybrid_gpu: bool,
    pub has_intel_igpu_only: bool,
}

impl Default for HardwareInfo {
    fn default() -> Self {
        Self {
            cpu_name: "Unknown CPU".to_string(),
            gpu_name: "Unknown GPU".to_string(),
            physical_cores: 0,
            logical_cores: 0,
            efficiency_classes: 1,
            pcore_affinity_mask: None,
            detected_cpu: CpuProfile::AmdSingleCcdOrStandard,
            detected_gpu: GpuProfile::Nvidia,
            is_hybrid_gpu: false,
            has_intel_igpu_only: false,
        }
    }
}

impl HardwareInfo {
    /// Detects CPU topology (via `GetLogicalProcessorInformationEx` `EfficiencyClass`)
    /// and primary GPU vendor (via DXGI `CreateDXGIFactory1`).
    pub fn detect() -> Self {
        let cpu_name = detect_cpu_name();
        let (physical_cores, logical_cores, efficiency_classes, pcore_affinity_mask) =
            detect_cpu_topology();
        let detected_cpu =
            classify_cpu(&cpu_name, physical_cores, efficiency_classes, pcore_affinity_mask);

        let (gpu_name, detected_gpu, is_hybrid_gpu, has_intel_igpu_only) = detect_gpu_dxgi();

        Self {
            cpu_name,
            gpu_name,
            physical_cores,
            logical_cores,
            efficiency_classes,
            pcore_affinity_mask,
            detected_cpu,
            detected_gpu,
            is_hybrid_gpu,
            has_intel_igpu_only,
        }
    }

    pub fn effective_cpu(&self, override_profile: CpuProfile) -> CpuProfile {
        match override_profile {
            CpuProfile::Auto => self.detected_cpu,
            other => other,
        }
    }

    pub fn effective_gpu(&self, override_profile: GpuProfile) -> GpuProfile {
        match override_profile {
            GpuProfile::Auto => self.detected_gpu,
            other => other,
        }
    }
}

/// Classifies a CPU strictly from brand string + `EfficiencyClass` core topology (no SMT heuristics).
pub fn classify_cpu(
    cpu_name: &str,
    physical_cores: usize,
    efficiency_classes: usize,
    pcore_mask: Option<usize>,
) -> CpuProfile {
    let lower = cpu_name.to_ascii_lowercase();
    let is_intel = lower.contains("intel");
    let is_amd = lower.contains("amd") || lower.contains("ryzen");

    if is_amd && (lower.contains("7900x3d") || lower.contains("7950x3d") || lower.contains("9900x3d") || lower.contains("9950x3d")) {
        return CpuProfile::AmdDualCcdX3d;
    }
    if is_amd && lower.contains("x3d") && physical_cores >= 12 {
        return CpuProfile::AmdDualCcdX3d;
    }
    if is_intel && efficiency_classes > 1 && pcore_mask.is_some() {
        return CpuProfile::IntelHybrid;
    }
    if physical_cores > 0 && physical_cores <= 4 && (lower.contains("u ") || lower.ends_with('u') || lower.contains("n100") || lower.contains("n200") || lower.contains("celeron") || lower.contains("pentium") || lower.contains("athlon")) {
        return CpuProfile::LowEndLaptop;
    }
    if physical_cores > 0 && physical_cores <= 4 && !lower.contains("x3d") {
        return CpuProfile::LowEndLaptop;
    }
    CpuProfile::AmdSingleCcdOrStandard
}

/// Returns whether a requested power plan is allowed for the effective CPU profile.
/// `AmdDualCcdX3d` MUST stay on Balanced to avoid breaking CCD1 core parking.
pub fn resolve_allowed_power_plan(cpu: CpuProfile, requested: PowerPlanMode) -> (PowerPlanMode, Option<&'static str>) {
    if cpu == CpuProfile::AmdDualCcdX3d && requested != PowerPlanMode::Balanced {
        return (
            PowerPlanMode::Balanced,
            Some("X3D dual-CCD guard: kept Balanced to preserve CCD1 core parking"),
        );
    }
    (requested, None)
}

/// Returns concise, safe OS/BIOS checklist items for the given CPU profile.
pub fn cpu_checklist(profile: CpuProfile) -> &'static [&'static str] {
    match profile {
        CpuProfile::AmdDualCcdX3d => &[
            "Power Plan: stock Balanced (never High/Ultimate Performance)",
            "AMD Chipset Drivers: install latest with 3D V-Cache Optimizer",
            "BIOS: Global C-State Control = Enabled",
            "Windows Game Bar: Enabled (required for CCD0 game parking)",
        ],
        CpuProfile::IntelHybrid => &[
            "Power Plan: stock Balanced on Windows 11 (Thread Director)",
            "P-Core Affinity: opt-in toggle below (default OFF)",
            "Chipset: keep Intel Dynamic Tuning / DTT updated",
        ],
        CpuProfile::AmdSingleCcdOrStandard => &[
            "Power Plan: Balanced or opt-in temp High/Ultimate while playing",
            "Chipset: keep AMD/Intel chipset drivers current",
            "Background: close heavy browser tabs or overlays",
        ],
        CpuProfile::LowEndLaptop => &[
            "Plugged In: optional temp High Performance plan (auto-reverts)",
            "On Battery: keep Balanced and cap FPS at 60",
            "Thermals: elevate vents and avoid throttling overlays",
        ],
        CpuProfile::Auto => &[],
    }
}

/// Returns concise, vendor-safe checklist items for the given GPU profile.
/// Does NOT recommend undocumented GPU driver registry keys.
pub fn gpu_checklist(profile: GpuProfile, monitor_refresh_hz: u32) -> Vec<String> {
    let cap_tip = format!(
        "VRR FPS Cap Tip: set cap to {} FPS ({}Hz - 3) for G-SYNC / FreeSync",
        monitor_refresh_hz.saturating_sub(3).max(30),
        monitor_refresh_hz
    );
    match profile {
        GpuProfile::Nvidia => vec![
            "NVIDIA App: Low Latency Mode = On (avoid Ultra if CPU-bound)".into(),
            "NVIDIA App: Power management = Normal or Prefer max perf per-app".into(),
            cap_tip,
        ],
        GpuProfile::Amd => vec![
            "AMD Adrenalin: Anti-Lag = On for competitive play".into(),
            "AMD Adrenalin: disable Radeon Chill / Boost for consistent frame pacing".into(),
            cap_tip,
        ],
        GpuProfile::IntelDiscreteOrIgpu => vec![
            "Intel Graphics Software: keep Game/Performance drivers up to date".into(),
            "Apply allowlisted CSG LOD + Grass preset below for lighter iGPU load".into(),
            cap_tip,
        ],
        GpuProfile::Auto => vec![cap_tip],
    }
}

/// Returns the allowlisted FastFlag preset tuned for Intel-only iGPUs.
pub fn intel_igpu_flag_preset() -> BTreeMap<String, FlagValue> {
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
        "DFIntCSGLevelOfDetailSwitchingDistanceL23".to_string(),
        FlagValue::Int(400),
    );
    flags.insert(
        "DFIntCSGLevelOfDetailSwitchingDistanceL34".to_string(),
        FlagValue::Int(600),
    );
    flags.insert(
        "FIntGrassMovementReducedMotionFactor".to_string(),
        FlagValue::Int(0),
    );
    flags
}

/// Opens the official vendor GPU driver companion app safely (no registry edits).
#[cfg(windows)]
pub fn open_driver_app(profile: GpuProfile) -> Result<String, String> {
    let candidates: &[&str] = match profile {
        GpuProfile::Nvidia => &[
            r"C:\Program Files\NVIDIA Corporation\NVIDIA App\CEF\NVIDIA App.exe",
            r"C:\Program Files\NVIDIA Corporation\NVIDIA GeForce Experience\NVIDIA GeForce Experience.exe",
        ],
        GpuProfile::Amd => &[
            r"C:\Program Files\AMD\CNext\CNext\RadeonSoftware.exe",
        ],
        GpuProfile::IntelDiscreteOrIgpu => &[
            r"C:\Program Files\Intel\Intel Graphics Software\IntelGraphicsSoftware.exe",
        ],
        GpuProfile::Auto => &[],
    };

    for path in candidates {
        if std::path::Path::new(path).is_file() {
            Command::new(path)
                .spawn()
                .map_err(|e| format!("failed to launch '{path}': {e}"))?;
            return Ok(format!("opened {path}"));
        }
    }

    // Fallback URI protocols for Store-installed apps.
    let fallback_uri = match profile {
        GpuProfile::Nvidia => Some("nvidia-app:"),
        GpuProfile::Amd => None,
        GpuProfile::IntelDiscreteOrIgpu => None,
        GpuProfile::Auto => None,
    };
    if let Some(uri) = fallback_uri
        && Command::new("cmd").args(["/C", "start", "", uri]).spawn().is_ok()
    {
        return Ok(format!("opened {uri}"));
    }

    Err(format!(
        "driver app for {} not found at standard install path",
        profile.as_label()
    ))
}

#[cfg(not(windows))]
pub fn open_driver_app(_profile: GpuProfile) -> Result<String, String> {
    Err("only supported on Windows".to_string())
}

#[cfg(windows)]
fn detect_cpu_name() -> String {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
        RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::PCWSTR;

    let subkey: Vec<u16> = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let val_name: Vec<u16> = "ProcessorNameString"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR::from_raw(subkey.as_ptr()),
            None,
            KEY_QUERY_VALUE,
            &mut key,
        ) != ERROR_SUCCESS
        {
            return "Unknown CPU".to_string();
        }
        let mut ty = REG_VALUE_TYPE::default();
        let mut len: u32 = 0;
        if RegQueryValueExW(
            key,
            PCWSTR::from_raw(val_name.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut len),
        ) != ERROR_SUCCESS
            || ty != REG_SZ
            || len == 0
        {
            let _ = RegCloseKey(key);
            return "Unknown CPU".to_string();
        }
        let mut buf = vec![0u8; len as usize];
        let ok = RegQueryValueExW(
            key,
            PCWSTR::from_raw(val_name.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut len),
        ) == ERROR_SUCCESS;
        let _ = RegCloseKey(key);
        if !ok {
            return "Unknown CPU".to_string();
        }
        let mut wide: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        while wide.last() == Some(&0) {
            wide.pop();
        }
        String::from_utf16_lossy(&wide).trim().to_string()
    }
}

#[cfg(not(windows))]
fn detect_cpu_name() -> String {
    "Unknown CPU".to_string()
}

/// Reads `EfficiencyClass` directly from `GetLogicalProcessorInformationEx(RelationProcessorCore)`.
#[cfg(windows)]
fn detect_cpu_topology() -> (usize, usize, usize, Option<usize>) {
    use std::collections::BTreeMap as Map;
    use windows::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore,
        SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };

    unsafe {
        let mut len: u32 = 0;
        let _ = GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut len);
        if len == 0 {
            return (0, 0, 1, None);
        }

        let mut buf = vec![0u8; len as usize];
        let ptr = buf.as_mut_ptr() as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX;
        if GetLogicalProcessorInformationEx(RelationProcessorCore, Some(ptr), &mut len).is_err() {
            return (0, 0, 1, None);
        }

        let mut offset = 0usize;
        let mut physical = 0usize;
        let mut logical = 0usize;
        // efficiency_class -> group 0 mask
        let mut masks_by_class: Map<u8, usize> = Map::new();

        while offset < len as usize {
            let entry = &*(buf.as_ptr().add(offset) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX);
            if entry.Size == 0 {
                break;
            }
            if entry.Relationship == RelationProcessorCore {
                physical += 1;
                let proc = &entry.Anonymous.Processor;
                let eff = proc.EfficiencyClass;
                for i in 0..proc.GroupCount as usize {
                    let group = &proc.GroupMask[i];
                    logical += group.Mask.count_ones() as usize;
                    if group.Group == 0 {
                        *masks_by_class.entry(eff).or_insert(0) |= group.Mask;
                    }
                }
            }
            offset += entry.Size as usize;
        }

        let classes = masks_by_class.len().max(1);
        let pcore_mask = if classes > 1 {
            masks_by_class
                .iter()
                .next_back()
                .map(|(_, mask)| *mask)
                .filter(|m| *m != 0)
        } else {
            None
        };

        (physical, logical, classes, pcore_mask)
    }
}

#[cfg(not(windows))]
fn detect_cpu_topology() -> (usize, usize, usize, Option<usize>) {
    (0, 0, 1, None)
}

#[cfg(windows)]
fn detect_gpu_dxgi() -> (String, GpuProfile, bool, bool) {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
    };

    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return ("Unknown GPU".to_string(), GpuProfile::Nvidia, false, false);
    };

    let mut vendors: Vec<(u32, String, u64)> = Vec::new();
    let mut idx = 0u32;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(idx) } {
        idx += 1;
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
            continue;
        }
        let end = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..end])
            .trim()
            .to_string();
        let vram = desc.DedicatedVideoMemory as u64;
        vendors.push((desc.VendorId, name, vram));
    }

    if vendors.is_empty() {
        return ("Unknown GPU".to_string(), GpuProfile::Nvidia, false, false);
    }

    // Pick the adapter with highest dedicated VRAM as primary.
    vendors.sort_by_key(|(_, _, vram)| std::cmp::Reverse(*vram));
    let (primary_vendor, primary_name, _) = vendors[0].clone();

    let has_nvidia = vendors.iter().any(|(v, _, _)| *v == 0x10DE);
    let has_amd = vendors.iter().any(|(v, _, _)| *v == 0x1002);
    let has_intel = vendors.iter().any(|(v, _, _)| *v == 0x8086);

    let is_hybrid = (has_nvidia || has_amd) && has_intel || (has_nvidia && has_amd);
    let intel_only = has_intel && !has_nvidia && !has_amd;

    let profile = match primary_vendor {
        0x10DE => GpuProfile::Nvidia,
        0x1002 => GpuProfile::Amd,
        0x8086 => GpuProfile::IntelDiscreteOrIgpu,
        _ => GpuProfile::Nvidia,
    };

    (primary_name, profile, is_hybrid, intel_only)
}

#[cfg(not(windows))]
fn detect_gpu_dxgi() -> (String, GpuProfile, bool, bool) {
    ("Unknown GPU".to_string(), GpuProfile::Nvidia, false, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x3d_power_plan_guard_blocks_high_and_ultimate() {
        let (plan, msg) =
            resolve_allowed_power_plan(CpuProfile::AmdDualCcdX3d, PowerPlanMode::HighPerformance);
        assert_eq!(plan, PowerPlanMode::Balanced);
        assert!(msg.is_some());

        let (plan2, msg2) =
            resolve_allowed_power_plan(CpuProfile::AmdDualCcdX3d, PowerPlanMode::UltimatePerformance);
        assert_eq!(plan2, PowerPlanMode::Balanced);
        assert!(msg2.is_some());

        let (plan3, msg3) = resolve_allowed_power_plan(
            CpuProfile::AmdSingleCcdOrStandard,
            PowerPlanMode::HighPerformance,
        );
        assert_eq!(plan3, PowerPlanMode::HighPerformance);
        assert!(msg3.is_none());
    }

    #[test]
    fn classifies_hybrid_and_x3d_cpus() {
        assert_eq!(
            classify_cpu("AMD Ryzen 9 7950X3D 16-Core Processor", 16, 1, None),
            CpuProfile::AmdDualCcdX3d
        );
        assert_eq!(
            classify_cpu("Intel(R) Core(TM) i7-13700K", 16, 2, Some(0xFFFF)),
            CpuProfile::IntelHybrid
        );
        assert_eq!(
            classify_cpu("AMD Ryzen 7 7800X3D 8-Core Processor", 8, 1, None),
            CpuProfile::AmdSingleCcdOrStandard
        );
    }
}
