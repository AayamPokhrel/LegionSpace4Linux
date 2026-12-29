use crate::error::{LegionError, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

const VPC_PATH: &str = "/sys/devices/pci0000:00/0000:00:14.3/PNP0C09:00/VPC2004:00";

pub fn get_vpc_node(name: &str) -> Option<PathBuf> {
    let p = Path::new(VPC_PATH).join(name);
    if p.exists() {
        return Some(p);
    }
    // Fallback: search /sys/bus/platform/devices/VPC2004:00/
    let alt = Path::new("/sys/bus/platform/devices/VPC2004:00").join(name);
    if alt.exists() {
        return Some(alt);
    }
    None
}

/// Find the USB device directory for the integrated camera (e.g. /sys/bus/usb/devices/5-1)
/// Security (C9): verifies exact Lenovo integrated camera PID (174f:11b5) or USB Video class (0x0e).
fn find_camera_usb_path() -> Option<PathBuf> {
    let entries = fs::read_dir("/sys/bus/usb/devices").ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.join("authorized").exists() {
            continue;
        }
        let vendor = fs::read_to_string(p.join("idVendor"))
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();
        let product_id = fs::read_to_string(p.join("idProduct"))
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();

        // Exact known integrated camera match
        if vendor == "174f" && product_id == "11b5" {
            return Some(p);
        }

        // Otherwise require a known camera vendor AND a child interface with USB Video class 0e
        if matches!(vendor.as_str(), "174f" | "13d3" | "04f2" | "0408") {
            let dir_name = entry.file_name().to_string_lossy().to_string();
            let prefix = format!("{}:", dir_name);
            if let Ok(all) = fs::read_dir("/sys/bus/usb/devices") {
                for iface in all.flatten() {
                    let iname = iface.file_name().to_string_lossy().to_string();
                    if iname.starts_with(&prefix) {
                        if let Ok(cls) = fs::read_to_string(iface.path().join("bInterfaceClass")) {
                            if cls.trim() == "0e" {
                                return Some(p);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

#[repr(C)]
struct V4L2Control {
    id: u32,
    value: i32,
}

const V4L2_CID_PRIVACY: u32 = 0x009a0910;
// VIDIOC_G_CTRL: _IOWR('V', 27, struct v4l2_control) = 0xc008561b
const VIDIOC_G_CTRL: libc::c_ulong = 0xc008561b;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlatformFeatures {
    pub camera_power: Option<bool>,
    pub fn_lock: Option<bool>,
    pub usb_charging: Option<bool>,
    pub conservation_mode: Option<bool>,
    pub rapid_charge: Option<bool>,
    pub fan_mode: Option<u32>,
}

pub fn get_platform_features() -> PlatformFeatures {
    let read_bool = |name: &str| -> Option<bool> {
        let node = get_vpc_node(name)?;
        let val = fs::read_to_string(node).ok()?;
        match val.trim() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        }
    };

    let read_u32 = |name: &str| -> Option<u32> {
        let node = get_vpc_node(name)?;
        let val = fs::read_to_string(node).ok()?;
        val.trim().parse::<u32>().ok()
    };

    PlatformFeatures {
        camera_power: get_camera_power().ok(),
        fn_lock: read_bool("fn_lock"),
        usb_charging: read_bool("usb_charging"),
        conservation_mode: read_bool("conservation_mode"),
        rapid_charge: Some(get_rapid_charge()),
        fan_mode: read_u32("fan_mode"),
    }
}

pub fn set_fn_lock(enable: bool) -> Result<bool> {
    if crate::dbus_client::should_use_daemon() {
        return crate::dbus_client::set_fn_lock(enable);
    }

    let node = get_vpc_node("fn_lock")
        .ok_or_else(|| LegionError::UnsupportedFeature("VPC fn_lock not found".into()))?;
    fs::write(&node, if enable { "1" } else { "0" }).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            LegionError::PermissionDenied {
                path: node.display().to_string(),
                action: "write",
            }
        } else {
            LegionError::Io(e)
        }
    })?;
    Ok(enable)
}

pub fn get_rapid_charge() -> bool {
    if let Ok(types) = fs::read_to_string("/sys/class/power_supply/BAT0/charge_types") {
        // Sysfs format is e.g. "Fast Standard [Long_Life]"; only the bracketed token is active.
        return types.split_whitespace().any(|tok| tok == "[Fast]");
    }
    false
}

pub fn set_rapid_charge(enable: bool) -> Result<bool> {
    if crate::dbus_client::should_use_daemon() {
        return crate::dbus_client::set_rapid_charge(enable);
    }

    let path = Path::new("/sys/class/power_supply/BAT0/charge_types");
    if !path.exists() {
        return Err(LegionError::UnsupportedFeature(
            "BAT0 charge_types interface not found".into(),
        ));
    }

    let available = fs::read_to_string(path).unwrap_or_default();
    let val = if enable {
        "Fast"
    } else if available.contains("Standard") {
        "Standard"
    } else {
        "Normal"
    };

    fs::write(path, val).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            LegionError::PermissionDenied {
                path: path.display().to_string(),
                action: "write",
            }
        } else {
            LegionError::Io(e)
        }
    })?;
    Ok(get_rapid_charge())
}

pub fn get_camera_power() -> Result<bool> {
    // 1. Check if USB device is unauthorized (software disabled)
    if let Some(usb) = find_camera_usb_path() {
        if let Ok(auth) = fs::read_to_string(usb.join("authorized")) {
            if auth.trim() == "0" {
                return Ok(false);
            }
        }
    }

    // 2. Check V4L2 device node for physical e-shutter privacy state
    for dev in ["/dev/video0", "/dev/video1"] {
        if Path::new(dev).exists() {
            if let Ok(file) = fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(dev)
            {
                let mut ctrl = V4L2Control {
                    id: V4L2_CID_PRIVACY,
                    value: 0,
                };
                unsafe {
                    if libc::ioctl(file.as_raw_fd(), VIDIOC_G_CTRL, &mut ctrl) == 0 {
                        // value == 1 means privacy is ON (shutter closed => camera disabled)
                        // value == 0 means privacy is OFF (shutter open => camera enabled)
                        return Ok(ctrl.value == 0);
                    }
                }
                // If ioctl didn't return privacy ctrl, existence of /dev/video0 means camera is active
                return Ok(true);
            }
        }
    }

    // 3. Fallback to VPC camera_power attribute if present
    if let Some(node) = get_vpc_node("camera_power") {
        if let Ok(val) = fs::read_to_string(&node) {
            if val.trim() == "1" {
                return Ok(true);
            }
        }
    }

    // 4. If /dev/video0 didn't exist but USB was found, shutter might have cut connection
    if find_camera_usb_path().is_some() {
        return Ok(false);
    }

    Ok(false)
}

pub fn set_camera_power(enable: bool) -> Result<bool> {
    if crate::dbus_client::should_use_daemon() {
        return crate::dbus_client::set_camera_power(enable);
    }

    let mut modified = false;

    // 1. Set USB authorized state if available
    if let Some(usb) = find_camera_usb_path() {
        let auth_path = usb.join("authorized");
        let val = if enable { "1" } else { "0" };
        if fs::write(&auth_path, val).is_ok() {
            modified = true;
        }
    }

    // 2. Also write to VPC camera_power if available
    if let Some(node) = get_vpc_node("camera_power") {
        let val = if enable { "1" } else { "0" };
        if fs::write(node, val).is_ok() {
            modified = true;
        }
    }

    if !modified {
        return Err(LegionError::UnsupportedFeature(
            "Neither USB camera authorized control nor VPC camera_power was writable".into(),
        ));
    }

    std::thread::sleep(std::time::Duration::from_millis(150));
    get_camera_power()
}
