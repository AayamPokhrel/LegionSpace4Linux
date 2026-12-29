use crate::error::{LegionError, Result};
use crate::hardware::custom_mode::{ensure_custom_mode, get_custom_mode_config, set_firmware_attribute};
use crate::hardware::thermal;
use crate::state::resolve_trusted_bin;
use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuTelemetry {
    pub available: bool,
    pub name: String,
    pub vbios_version: String,
    pub driver_version: String,
    pub current_temp_c: u32,
    pub target_temp_c: u32,
    pub power_draw_w: f32,
    pub power_limit_w: f32,
    pub min_power_limit_w: f32,
    pub max_power_limit_w: f32,
    pub default_power_limit_w: f32,
    #[serde(default)]
    pub powerd_active: bool,
    pub graphics_clock_mhz: u32,
    pub max_graphics_clock_mhz: u32,
    pub memory_clock_mhz: u32,
    pub vram_total_mib: u64,
    pub vram_used_mib: u64,
    pub vram_free_mib: u64,
    // Firmware attributes from custom mode
    pub nv_ac_offset_w: Option<i64>,
    pub nv_ctgp_w: Option<i64>,
    pub nv_ppab_w: Option<i64>,
    pub nv_cpu_boost_w: Option<i64>,
}

pub fn is_nvidia_powerd_active() -> bool {
    Command::new(resolve_trusted_bin("systemctl"))
        .args(["is-active", "--quiet", "nvidia-powerd.service"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn parse_f32_field(field: &str) -> f32 {
    let s = field.trim();
    if s.is_empty() || s.contains("N/A") {
        return 0.0;
    }
    s.parse::<f32>().unwrap_or(0.0)
}

fn parse_u32_field(field: &str) -> u32 {
    let s = field.trim();
    if s.is_empty() || s.contains("N/A") {
        return 0;
    }
    s.parse::<u32>()
        .or_else(|_| s.parse::<f32>().map(|v| v.round().max(0.0) as u32))
        .unwrap_or(0)
}

fn parse_u64_field(field: &str) -> u64 {
    let s = field.trim();
    if s.is_empty() || s.contains("N/A") {
        return 0;
    }
    s.parse::<u64>().unwrap_or(0)
}

fn nvidia_smi_output_has_error(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("not supported")
        || lower.contains("insufficient permissions")
        || lower.contains("permission denied")
        || lower.contains("failed")
        || lower.contains("invalid")
        || lower.contains("error")
        || lower.contains("unable to determine")
}

pub fn get_gpu_telemetry() -> Result<GpuTelemetry> {
    let powerd_active = is_nvidia_powerd_active();
    // 1. Query general info via nvidia-smi csv (include enforced.power.limit for driver 620+ where power.limit is [N/A])
    let query_cmd = Command::new(resolve_trusted_bin("nvidia-smi"))
        .args([
            "--query-gpu=name,vbios_version,driver_version,temperature.gpu,power.draw,power.limit,enforced.power.limit,power.min_limit,power.max_limit,power.default_limit,clocks.current.graphics,clocks.max.graphics,clocks.current.memory,memory.total,memory.used,memory.free",
            "--format=csv,noheader,nounits",
        ])
        .output();

    let output = match query_cmd {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).to_string(),
        _ => {
            return Ok(GpuTelemetry {
                available: false,
                name: "NVIDIA Discrete GPU".into(),
                vbios_version: "N/A".into(),
                driver_version: "N/A".into(),
                current_temp_c: 0,
                target_temp_c: 0,
                power_draw_w: 0.0,
                power_limit_w: 0.0,
                min_power_limit_w: 0.0,
                max_power_limit_w: 0.0,
                default_power_limit_w: 0.0,
                powerd_active,
                graphics_clock_mhz: 0,
                max_graphics_clock_mhz: 0,
                memory_clock_mhz: 0,
                vram_total_mib: 0,
                vram_used_mib: 0,
                vram_free_mib: 0,
                nv_ac_offset_w: None,
                nv_ctgp_w: None,
                nv_ppab_w: None,
                nv_cpu_boost_w: None,
            });
        }
    };

    let first_line = output.lines().next().unwrap_or("").trim();
    let fields: Vec<&str> = first_line.split(',').map(|s| s.trim()).collect();
    if fields.len() < 16 {
        return Err(LegionError::ParseError(
            "Unexpected nvidia-smi telemetry output format".into(),
        ));
    }

    // Query custom mode firmware attributes for NVIDIA hardware
    let fw_cfg = get_custom_mode_config().ok();
    let get_attr = |name: &str| -> Option<i64> {
        fw_cfg
            .as_ref()
            .and_then(|c| c.attributes.iter().find(|a| a.name == name))
            .map(|a| a.current_value)
    };

    let nv_ac_offset_w = get_attr("gpu_nv_ac_offset");
    let nv_ctgp_w = get_attr("gpu_nv_ctgp");
    let nv_ppab_w = get_attr("gpu_nv_ppab");
    let nv_cpu_boost_w = get_attr("gpu_nv_cpu_boost");
    let target_temp_c = get_attr("gpu_temp").map(|v| v.max(0) as u32).unwrap_or(87);

    // Prefer enforced.power.limit when power.limit reports [N/A] (NVIDIA driver 620+ on laptops)
    let raw_limit = parse_f32_field(fields[5]);
    let enforced_limit = parse_f32_field(fields[6]);
    let power_limit_w = if enforced_limit > 0.0 {
        enforced_limit
    } else {
        raw_limit
    };

    Ok(GpuTelemetry {
        available: true,
        name: fields[0].to_string(),
        vbios_version: fields[1].to_string(),
        driver_version: fields[2].to_string(),
        current_temp_c: parse_u32_field(fields[3]),
        target_temp_c,
        power_draw_w: parse_f32_field(fields[4]),
        power_limit_w,
        min_power_limit_w: parse_f32_field(fields[7]),
        max_power_limit_w: parse_f32_field(fields[8]),
        default_power_limit_w: parse_f32_field(fields[9]),
        powerd_active,
        graphics_clock_mhz: parse_u32_field(fields[10]),
        max_graphics_clock_mhz: parse_u32_field(fields[11]),
        memory_clock_mhz: parse_u32_field(fields[12]),
        vram_total_mib: parse_u64_field(fields[13]),
        vram_used_mib: parse_u64_field(fields[14]),
        vram_free_mib: parse_u64_field(fields[15]),
        nv_ac_offset_w,
        nv_ctgp_w,
        nv_ppab_w,
        nv_cpu_boost_w,
    })
}

/// Set GPU power limit. Returns a human-readable message describing what was applied.
/// On mobile RTX GPUs where `nvidia-smi -pl` prints "not supported in current scope"
/// while exiting 0, this falls back to Lenovo's firmware profile tiers + `nvidia-powerd`
/// Dynamic Boost (e.g. 100 W base cTGP + 15 W PPAB = 115 W max).
pub fn set_gpu_power_limit(watts: f32) -> Result<String> {
    if crate::dbus_client::should_use_daemon() {
        return crate::dbus_client::set_gpu_power_limit(watts);
    }

    let telem = get_gpu_telemetry()?;
    if !telem.available {
        return Err(LegionError::DeviceNotFound(
            "NVIDIA discrete GPU is unavailable or powered down".into(),
        ));
    }

    let min_w = if telem.min_power_limit_w > 0.0 {
        telem.min_power_limit_w
    } else {
        5.0
    };
    let max_w = if telem.max_power_limit_w > 0.0 {
        telem.max_power_limit_w
    } else {
        115.0
    };

    if watts < min_w || watts > max_w {
        return Err(LegionError::InvalidValue(format!(
            "Requested GPU power limit {:.1} W is out of range [{:.1}..{:.1} W]",
            watts, min_w, max_w
        )));
    }

    let watts_str = format!("{:.1}", watts);
    let output = Command::new(resolve_trusted_bin("nvidia-smi"))
        .args(["-pl", &watts_str])
        .output()
        .map_err(LegionError::Io)?;

    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let combined_trim = combined.trim();

    if output.status.success() && !nvidia_smi_output_has_error(combined_trim) {
        return Ok(format!("Applied direct GPU power limit: {:.1} W", watts));
    }

    // Laptop GPU fallback: nvidia-smi -pl is disabled by NVIDIA mobile drivers (even as root).
    let lower = combined_trim.to_lowercase();
    if lower.contains("not supported") {
        if !telem.powerd_active {
            return Err(LegionError::UnsupportedFeature(
                "nvidia-smi -pl is not supported on this laptop GPU, and nvidia-powerd.service is NOT running \
                 (GPU stays capped at 50 W base fallback). Start it with: sudo systemctl enable --now nvidia-powerd"
                    .into(),
            ));
        }

        let ctgp = telem.nv_ctgp_w.unwrap_or(100);
        let ppab = telem.nv_ppab_w.unwrap_or(15);

        // Map exact firmware TGP tiers observed on Legion Pro 5 16ADR10 (83LT):
        //   low-power   ->  50 W base
        //   balanced    ->  80 W base
        //   performance ->  90 W base
        //   max-power / custom -> 100 W base cTGP + 15 W Dynamic Boost (nvidia-powerd) = 115 W max
        let rounded = watts.round() as i64;
        if rounded >= ctgp {
            let cur_prof = thermal::get_thermal_status()
                .ok()
                .map(|s| s.current_profile)
                .unwrap_or_default();
            if cur_prof != "custom" && cur_prof != "max-power" {
                thermal::set_thermal_profile("custom")?;
            }
            // If in custom mode, raise writable AC baseline offset to maximum (85 W)
            if thermal::get_thermal_status()
                .map(|s| s.current_profile == "custom")
                .unwrap_or(false)
            {
                let _ = set_firmware_attribute("gpu_nv_ac_offset", 85);
            }
            // Wait briefly for nvidia-powerd to sync the updated ceiling
            std::thread::sleep(std::time::Duration::from_millis(600));
            let after = get_gpu_telemetry()?;
            return Ok(format!(
                "Activated full laptop GPU envelope (static {:.0} W cTGP enforced + {} W Dynamic Boost = {:.0} W max via nvidia-powerd). \
                 Note: nvidia-smi reports {:.0} W at idle because NVIDIA mobile driver {} blocks static -pl pinning; \
                 the extra {} W engages automatically under GPU load.",
                after.power_limit_w,
                ppab,
                after.max_power_limit_w,
                after.power_limit_w,
                after.driver_version,
                ppab
            ));
        } else if rounded == 90 {
            thermal::set_thermal_profile("performance")?;
            return Ok(format!(
                "Switched to 'performance' profile (90 W base TGP enforced, up to {} W with Dynamic Boost).",
                ctgp + ppab
            ));
        } else if rounded == 80 {
            thermal::set_thermal_profile("balanced")?;
            return Ok(format!(
                "Switched to 'balanced' profile (80 W base TGP enforced, up to {} W with Dynamic Boost).",
                ctgp + ppab
            ));
        } else if rounded == 50 {
            thermal::set_thermal_profile("low-power")?;
            return Ok("Switched to 'low-power' profile (50 W base TGP enforced).".into());
        } else {
            return Err(LegionError::UnsupportedFeature(format!(
                "Arbitrary static cap {:.1} W is blocked by NVIDIA mobile driver {} ('not supported in current scope'). \
                 Supported hardware TGP tiers via thermal profiles + nvidia-powerd: \
                 50 W (quiet), 80 W (balanced), 90 W (performance), {} W base / {} W Dynamic Boost (max-power or custom).",
                watts,
                telem.driver_version,
                ctgp,
                ctgp + ppab
            )));
        }
    }

    Err(LegionError::InvalidValue(format!(
        "Failed to set GPU power limit: {}",
        combined_trim
    )))
}

pub fn lock_gpu_clocks(min_mhz: u32, max_mhz: u32) -> Result<()> {
    if crate::dbus_client::should_use_daemon() {
        return crate::dbus_client::lock_gpu_clocks(min_mhz, max_mhz);
    }

    if min_mhz > max_mhz {
        return Err(LegionError::InvalidValue(format!(
            "Minimum clock ({} MHz) cannot exceed maximum clock ({} MHz)",
            min_mhz, max_mhz
        )));
    }
    let clocks_arg = format!("{},{}", min_mhz, max_mhz);
    let output = Command::new(resolve_trusted_bin("nvidia-smi"))
        .args(["-lgc", &clocks_arg])
        .output()
        .map_err(LegionError::Io)?;

    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let combined_trim = combined.trim();

    if !output.status.success() || nvidia_smi_output_has_error(combined_trim) {
        return Err(LegionError::InvalidValue(format!(
            "Failed to lock GPU clocks: {}",
            combined_trim
        )));
    }

    Ok(())
}

pub fn reset_gpu_clocks() -> Result<()> {
    if crate::dbus_client::should_use_daemon() {
        return crate::dbus_client::reset_gpu_clocks();
    }

    let output = Command::new(resolve_trusted_bin("nvidia-smi"))
        .args(["-rgc"])
        .output()
        .map_err(LegionError::Io)?;

    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let combined_trim = combined.trim();

    if !output.status.success() || nvidia_smi_output_has_error(combined_trim) {
        return Err(LegionError::InvalidValue(format!(
            "Failed to reset GPU clocks: {}",
            combined_trim
        )));
    }

    Ok(())
}

pub fn set_gpu_tuning_settings(
    power_limit: Option<f32>,
    gpu_temp: Option<i64>,
    ac_offset: Option<i64>,
    ctgp: Option<i64>,
    ppab: Option<i64>,
    cpu_boost: Option<i64>,
) -> Result<Vec<String>> {
    let mut messages = Vec::new();
    let needs_custom =
        gpu_temp.is_some() || ac_offset.is_some() || ctgp.is_some() || ppab.is_some() || cpu_boost.is_some();

    if needs_custom {
        ensure_custom_mode()?;
    }

    if let Some(pl) = power_limit {
        messages.push(set_gpu_power_limit(pl)?);
    }
    if let Some(t) = gpu_temp {
        set_firmware_attribute("gpu_temp", t)?;
        messages.push(format!("Set gpu_temp = {} °C", t));
    }
    if let Some(off) = ac_offset {
        set_firmware_attribute("gpu_nv_ac_offset", off)?;
        messages.push(format!("Set gpu_nv_ac_offset = {} W", off));
    }
    if let Some(c) = ctgp {
        set_firmware_attribute("gpu_nv_ctgp", c)?;
        messages.push(format!("Set gpu_nv_ctgp = {} W", c));
    }
    if let Some(p) = ppab {
        set_firmware_attribute("gpu_nv_ppab", p)?;
        messages.push(format!("Set gpu_nv_ppab = {} W", p));
    }
    if let Some(b) = cpu_boost {
        set_firmware_attribute("gpu_nv_cpu_boost", b)?;
        messages.push(format!("Set gpu_nv_cpu_boost = {} W", b));
    }
    Ok(messages)
}
