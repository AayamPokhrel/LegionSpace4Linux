use crate::error::{LegionError, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

const FW_ATTR_BASE: &str = "/sys/class/firmware-attributes/lenovo-wmi-other-0/attributes";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttributeInfo {
    pub name: String,
    pub display_name: String,
    pub current_value: i64,
    pub min_value: Option<i64>,
    pub max_value: Option<i64>,
    pub default_value: Option<i64>,
    #[serde(default)]
    pub scalar_increment: Option<i64>,
    #[serde(default = "default_true")]
    pub writable: bool,
    pub attr_type: String,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomModeConfig {
    pub supported: bool,
    pub attributes: Vec<AttributeInfo>,
}

fn read_string(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn read_i64(path: impl AsRef<Path>) -> Option<i64> {
    read_string(path).and_then(|s| s.parse::<i64>().ok())
}

fn is_attr_writable(min_val: Option<i64>, max_val: Option<i64>, step: Option<i64>) -> bool {
    !(min_val == Some(0) && max_val == Some(0) && step.unwrap_or(0) == 0)
}

pub fn ensure_custom_mode() -> Result<()> {
    if let Ok(status) = crate::hardware::thermal::get_thermal_status() {
        if status.current_profile != "custom" {
            crate::hardware::thermal::set_thermal_profile("custom")?;
        }
    }
    Ok(())
}

pub fn get_custom_mode_config() -> Result<CustomModeConfig> {
    let base = Path::new(FW_ATTR_BASE);
    if !base.exists() {
        return Ok(CustomModeConfig {
            supported: false,
            attributes: Vec::new(),
        });
    }

    let mut attributes = Vec::new();
    let entries = fs::read_dir(base).map_err(|e| LegionError::Io(e))?;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        let name = entry.file_name().to_string_lossy().to_string();
        let display_name = read_string(path.join("display_name")).unwrap_or_else(|| name.clone());
        let current_value = read_i64(path.join("current_value")).unwrap_or(0);
        let min_value = read_i64(path.join("min_value"));
        let max_value = read_i64(path.join("max_value"));
        let default_value = read_i64(path.join("default_value"));
        let scalar_increment = read_i64(path.join("scalar_increment"));
        let writable = is_attr_writable(min_value, max_value, scalar_increment);
        let attr_type = read_string(path.join("type")).unwrap_or_else(|| "integer".into());

        attributes.push(AttributeInfo {
            name,
            display_name,
            current_value,
            min_value,
            max_value,
            default_value,
            scalar_increment,
            writable,
            attr_type,
        });
    }

    attributes.sort_by(|a, b| a.name.cmp(&b.name));

    Ok(CustomModeConfig {
        supported: true,
        attributes,
    })
}

pub fn set_firmware_attribute(attr_name: &str, value: i64) -> Result<()> {
    // Security (C1): enforce strict allowlist and reject path traversal characters
    if !crate::state::is_allowed_fw_attr(attr_name) {
        return Err(LegionError::InvalidValue(format!(
            "Firmware attribute '{}' is not allowed. Allowed: {}",
            attr_name,
            crate::state::ALLOWED_FW_ATTRS.join(", ")
        )));
    }

    if crate::dbus_client::should_use_daemon() {
        return crate::dbus_client::set_firmware_attribute(attr_name, value);
    }

    let attr_dir = Path::new(FW_ATTR_BASE).join(attr_name);
    if !attr_dir.exists() {
        return Err(LegionError::UnsupportedFeature(format!(
            "Firmware attribute '{}' does not exist",
            attr_name
        )));
    }

    let min_val = read_i64(attr_dir.join("min_value"));
    let max_val = read_i64(attr_dir.join("max_value"));
    let step_val = read_i64(attr_dir.join("scalar_increment"));

    if !is_attr_writable(min_val, max_val, step_val) {
        let cur = read_i64(attr_dir.join("current_value"));
        return Err(LegionError::UnsupportedFeature(format!(
            "Firmware attribute '{}' is read-only on this BIOS/kernel (capdata bounds 0..0, current value: {}).",
            attr_name,
            cur.map(|v| v.to_string()).unwrap_or_else(|| "unknown".into())
        )));
    }

    if let (Some(min), Some(max)) = (min_val, max_val) {
        if min < max && (value < min || value > max) {
            return Err(LegionError::InvalidValue(format!(
                "Value {} for '{}' is out of bounds [{}-{}]",
                value, attr_name, min, max
            )));
        }
    }

    let target_file = attr_dir.join("current_value");
    fs::write(&target_file, value.to_string()).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            LegionError::PermissionDenied {
                path: target_file.display().to_string(),
                action: "write",
            }
        } else if e.raw_os_error() == Some(16) {
            LegionError::UnsupportedFeature(format!(
                "Firmware attribute '{}' is locked by EC/BIOS (Device busy). \
                 Ensure AC power is connected and thermal profile is set to 'custom' \
                 (not 'max-power' or 'performance').",
                attr_name
            ))
        } else {
            LegionError::Io(e)
        }
    })
}
