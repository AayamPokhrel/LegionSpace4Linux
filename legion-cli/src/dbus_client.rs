use crate::error::{LegionError, Result};
use crate::hardware::battery::BatteryDetails;
use crate::hardware::fan::FanSystemStatus;
use crate::hardware::gpu_modes::GpuModeStatus;
use crate::hardware::thermal::ThermalStatus;
use crate::state::PersistedState;
use std::sync::atomic::{AtomicBool, Ordering};
use zbus::blocking::{Connection, Proxy};

pub const DBUS_NAME: &str = "org.legionspace.Legion1";
pub const DBUS_PATH: &str = "/org/legionspace/Legion1";
pub const DBUS_IFACE: &str = "org.legionspace.Legion1";

static DAEMON_MODE: AtomicBool = AtomicBool::new(false);

pub fn set_daemon_mode(enabled: bool) {
    DAEMON_MODE.store(enabled, Ordering::SeqCst);
}

pub fn is_daemon_mode() -> bool {
    DAEMON_MODE.load(Ordering::SeqCst)
}

/// Returns true when the caller should delegate privileged operations to `legiond` over D-Bus.
pub fn should_use_daemon() -> bool {
    if is_daemon_mode() {
        return false;
    }
    unsafe { libc::geteuid() != 0 }
}

fn proxy() -> Result<(Connection, Proxy<'static>)> {
    let conn = Connection::system().map_err(|e| {
        LegionError::UnsupportedFeature(format!(
            "Could not connect to system D-Bus for legiond: {}",
            e
        ))
    })?;
    let proxy = Proxy::new(&conn, DBUS_NAME, DBUS_PATH, DBUS_IFACE).map_err(|e| {
        LegionError::UnsupportedFeature(format!(
            "legiond D-Bus service ({}) unavailable: {}. Ensure legiond.service is installed and running.",
            DBUS_NAME, e
        ))
    })?;
    Ok((conn, proxy))
}

fn map_zbus_err(e: zbus::Error) -> LegionError {
    let msg = e.to_string();
    if msg.contains("AccessDenied") || msg.contains("Polkit") || msg.contains("not authorized") {
        LegionError::PermissionDenied {
            path: DBUS_NAME.to_string(),
            action: "authorize via Polkit",
        }
    } else if msg.contains("ServiceUnknown") || msg.contains("NameHasNoOwner") {
        LegionError::UnsupportedFeature(
            "legiond.service is not running or installed. Start it with: sudo systemctl enable --now legiond.service"
                .into(),
        )
    } else {
        LegionError::UnsupportedFeature(msg)
    }
}

pub fn ping() -> Result<String> {
    let (_conn, p) = proxy()?;
    p.call("Ping", &()).map_err(map_zbus_err)
}

pub fn is_available() -> bool {
    ping().is_ok()
}

pub fn get_sync_state() -> Result<PersistedState> {
    let (_conn, p) = proxy()?;
    let json: String = p.call("GetSyncState", &()).map_err(map_zbus_err)?;
    serde_json::from_str(&json).map_err(|e| LegionError::ParseError(e.to_string()))
}

pub fn reapply_saved() -> Result<String> {
    let (_conn, p) = proxy()?;
    p.call("ReapplySaved", &()).map_err(map_zbus_err)
}

pub fn set_thermal_profile(target: &str) -> Result<ThermalStatus> {
    let (_conn, p) = proxy()?;
    let json: String = p.call("SetThermalProfile", &(target,)).map_err(map_zbus_err)?;
    serde_json::from_str(&json).map_err(|e| LegionError::ParseError(e.to_string()))
}

pub fn set_fan_target(fan_id: u32, target_rpm: u32) -> Result<()> {
    let (_conn, p) = proxy()?;
    let _json: String = p
        .call("SetFanTarget", &(fan_id, target_rpm))
        .map_err(map_zbus_err)?;
    Ok(())
}

pub fn set_both_fans(target1: u32, target2: u32) -> Result<FanSystemStatus> {
    let (_conn, p) = proxy()?;
    let json: String = p
        .call("SetBothFans", &(target1, target2))
        .map_err(map_zbus_err)?;
    serde_json::from_str(&json).map_err(|e| LegionError::ParseError(e.to_string()))
}

pub fn set_fan_full() -> Result<FanSystemStatus> {
    let (_conn, p) = proxy()?;
    let json: String = p.call("SetFanFull", &()).map_err(map_zbus_err)?;
    serde_json::from_str(&json).map_err(|e| LegionError::ParseError(e.to_string()))
}

pub fn set_fan_auto() -> Result<FanSystemStatus> {
    let (_conn, p) = proxy()?;
    let json: String = p.call("SetFanAuto", &()).map_err(map_zbus_err)?;
    serde_json::from_str(&json).map_err(|e| LegionError::ParseError(e.to_string()))
}

pub fn set_vpc_fan_mode(mode: u32) -> Result<()> {
    let (_conn, p) = proxy()?;
    let _: bool = p.call("SetVpcFanMode", &(mode,)).map_err(map_zbus_err)?;
    Ok(())
}

pub fn set_conservation_mode(enable: bool) -> Result<BatteryDetails> {
    let (_conn, p) = proxy()?;
    let json: String = p
        .call("SetConservationMode", &(enable,))
        .map_err(map_zbus_err)?;
    serde_json::from_str(&json).map_err(|e| LegionError::ParseError(e.to_string()))
}

pub fn set_usb_charging(enable: bool) -> Result<BatteryDetails> {
    let (_conn, p) = proxy()?;
    let json: String = p.call("SetUsbCharging", &(enable,)).map_err(map_zbus_err)?;
    serde_json::from_str(&json).map_err(|e| LegionError::ParseError(e.to_string()))
}

pub fn set_rapid_charge(enable: bool) -> Result<bool> {
    let (_conn, p) = proxy()?;
    p.call("SetRapidCharge", &(enable,)).map_err(map_zbus_err)
}

pub fn set_fn_lock(enable: bool) -> Result<bool> {
    let (_conn, p) = proxy()?;
    p.call("SetFnLock", &(enable,)).map_err(map_zbus_err)
}

pub fn set_kbd_backlight(level: u32) -> Result<()> {
    let (_conn, p) = proxy()?;
    let _: bool = p.call("SetKbdBacklight", &(level,)).map_err(map_zbus_err)?;
    Ok(())
}

pub fn set_camera_power(enable: bool) -> Result<bool> {
    let (_conn, p) = proxy()?;
    p.call("SetCameraPower", &(enable,)).map_err(map_zbus_err)
}

pub fn set_firmware_attribute(name: &str, value: i64) -> Result<()> {
    let (_conn, p) = proxy()?;
    let _: bool = p
        .call("SetFirmwareAttribute", &(name, value))
        .map_err(map_zbus_err)?;
    Ok(())
}

pub fn set_gpu_power_limit(watts: f32) -> Result<String> {
    let (_conn, p) = proxy()?;
    p.call("SetGpuPowerLimit", &(watts as f64))
        .map_err(map_zbus_err)
}

pub fn lock_gpu_clocks(min_mhz: u32, max_mhz: u32) -> Result<()> {
    let (_conn, p) = proxy()?;
    let _: bool = p
        .call("LockGpuClocks", &(min_mhz, max_mhz))
        .map_err(map_zbus_err)?;
    Ok(())
}

pub fn reset_gpu_clocks() -> Result<()> {
    let (_conn, p) = proxy()?;
    let _: bool = p.call("ResetGpuClocks", &()).map_err(map_zbus_err)?;
    Ok(())
}

pub fn set_gpu_working_mode(mode: &str) -> Result<GpuModeStatus> {
    let (_conn, p) = proxy()?;
    let json: String = p.call("SetGpuWorkingMode", &(mode,)).map_err(map_zbus_err)?;
    serde_json::from_str(&json).map_err(|e| LegionError::ParseError(e.to_string()))
}

pub fn set_rgb_zone(
    zone: u8,
    effect_code: u8,
    speed: u8,
    brightness: u8,
    r: u8,
    g: u8,
    b: u8,
) -> Result<()> {
    let (_conn, p) = proxy()?;
    let _: bool = p
        .call("SetRgbZone", &(zone, effect_code, speed, brightness, r, g, b))
        .map_err(map_zbus_err)?;
    Ok(())
}

pub fn set_rgb_all(
    effect_code: u8,
    speed: u8,
    brightness: u8,
    r: u8,
    g: u8,
    b: u8,
) -> Result<()> {
    let (_conn, p) = proxy()?;
    let _: bool = p
        .call("SetRgbAll", &(effect_code, speed, brightness, r, g, b))
        .map_err(map_zbus_err)?;
    Ok(())
}

pub fn commit_rgb_profile(profile_idx: u8, brightness: u8) -> Result<()> {
    let (_conn, p) = proxy()?;
    let _: bool = p
        .call("CommitRgb", &(profile_idx, brightness))
        .map_err(map_zbus_err)?;
    Ok(())
}

pub fn apply_rgb_preset(name: &str) -> Result<()> {
    let (_conn, p) = proxy()?;
    let _: bool = p.call("ApplyRgbPreset", &(name,)).map_err(map_zbus_err)?;
    Ok(())
}
