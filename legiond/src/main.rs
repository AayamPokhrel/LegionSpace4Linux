use legion_cli::dbus_client::{DBUS_NAME, DBUS_PATH};
use legion_cli::hardware::{
    battery, custom_mode, fan, gpu,
    gpu_modes::{self, GpuWorkingMode},
    lighting::{self, LightingEffect, RgbColor},
    platform, thermal,
};
use legion_cli::state::{
    is_allowed_fw_attr, load_state, read_boot_id, reconcile_state, save_state_atomic, unix_now,
    HardwareSnapshot, PersistedRgb, PersistedState, TrackedFans, TrackedGpuMode, TrackedValue,
    DAEMON_STATE_FILE,
};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use zbus::blocking::connection::Builder as ConnBuilder;
use zbus::blocking::{Connection, Proxy};
use zbus::fdo::Error as FdoError;
use zbus::interface;
use zbus::message::Header;
use zbus::zvariant::Value;

const POLKIT_ACTION_CONTROL: &str = "org.legionspace.legion.control";
const POLKIT_ACTION_TUNING: &str = "org.legionspace.legion.tuning";

fn check_polkit(conn: &Connection, hdr: &Header<'_>, action_id: &str) -> zbus::fdo::Result<()> {
    let sender = hdr
        .sender()
        .ok_or_else(|| FdoError::AccessDenied("Missing D-Bus caller identity".into()))?;
    let sender_str = sender.as_str();

    let polkit = Proxy::new(
        conn,
        "org.freedesktop.PolicyKit1",
        "/org/freedesktop/PolicyKit1/Authority",
        "org.freedesktop.PolicyKit1.Authority",
    )
    .map_err(|e| FdoError::Failed(format!("Polkit authority unavailable: {}", e)))?;

    let mut subject_details: HashMap<&str, Value<'_>> = HashMap::new();
    subject_details.insert("name", Value::from(sender_str));
    let subject = ("system-bus-name", subject_details);
    let details: HashMap<&str, &str> = HashMap::new();
    let flags: u32 = 1; // AllowUserInteraction
    let cancellation_id = "";

    let (is_authorized, _is_challenge, _out_details): (bool, bool, HashMap<String, String>) = polkit
        .call(
            "CheckAuthorization",
            &(subject, action_id, details, flags, cancellation_id),
        )
        .map_err(|e| FdoError::AccessDenied(format!("Polkit check failed: {}", e)))?;

    if !is_authorized {
        return Err(FdoError::AccessDenied(format!(
            "Polkit authorization denied for action '{}'",
            action_id
        )));
    }
    Ok(())
}

fn to_fdo_err(e: impl std::fmt::Display) -> FdoError {
    FdoError::Failed(e.to_string())
}

fn collect_hw_snapshot() -> HardwareSnapshot {
    let thermal_profile = thermal::get_thermal_status().ok().map(|s| s.current_profile);

    let (fan1_target, fan2_target) = match fan::get_fan_status() {
        Ok(fs) => (
            fs.fans.first().map(|f| f.target_rpm),
            fs.fans.get(1).map(|f| f.target_rpm),
        ),
        Err(_) => (None, None),
    };

    let mut custom_attrs = BTreeMap::new();
    if let Ok(cfg) = custom_mode::get_custom_mode_config() {
        for a in cfg.attributes {
            if is_allowed_fw_attr(&a.name) {
                custom_attrs.insert(a.name, (a.current_value, a.default_value, a.writable));
            }
        }
    }

    let bat = battery::get_battery_details().ok();
    let conservation_mode = bat.as_ref().map(|b| b.conservation_mode);
    let usb_charging = bat.as_ref().and_then(|b| b.usb_charging);
    let rapid_charge = Some(platform::get_rapid_charge());
    let fn_lock = platform::get_platform_features().fn_lock;
    let kbd_backlight = lighting::get_lighting_status()
        .ok()
        .and_then(|l| l.acpi_backlight_level);
    let camera_power = platform::get_camera_power().ok();

    let (gpu_control, gpu_d3cold) = gpu_modes::read_nvidia_pm_pair();

    HardwareSnapshot {
        thermal_profile,
        fan1_target,
        fan2_target,
        custom_attrs,
        conservation_mode,
        rapid_charge,
        usb_charging,
        fn_lock,
        kbd_backlight,
        camera_power,
        gpu_control,
        gpu_d3cold,
    }
}

fn effect_from_code(code: u8) -> Result<LightingEffect, FdoError> {
    match code {
        0x00 => Ok(LightingEffect::Off),
        0x01 => Ok(LightingEffect::Static),
        0x03 => Ok(LightingEffect::Breath),
        0x09 => Ok(LightingEffect::Wave),
        other => Err(FdoError::InvalidArgs(format!(
            "Invalid RGB effect code 0x{:02x}",
            other
        ))),
    }
}

fn apply_persisted_rgb(rgb: &PersistedRgb) -> Result<(), String> {
    match rgb.kind.as_str() {
        "preset" => {
            if let Some(ref p) = rgb.preset {
                lighting::apply_preset(p).map_err(|e| e.to_string())?;
            }
        }
        "all" => {
            let eff = effect_from_code(rgb.effect_code).map_err(|e| e.to_string())?;
            let col = RgbColor::new(rgb.zones[0][0], rgb.zones[0][1], rgb.zones[0][2]);
            lighting::set_all_zones(eff, rgb.speed, rgb.brightness, col)
                .map_err(|e| e.to_string())?;
        }
        "zones" => {
            for z in 1..=4u8 {
                let idx = (z - 1) as usize;
                let eff = effect_from_code(rgb.zone_effects[idx]).map_err(|e| e.to_string())?;
                let col = RgbColor::new(rgb.zones[idx][0], rgb.zones[idx][1], rgb.zones[idx][2]);
                lighting::set_zone_color(z, eff, rgb.speed, rgb.brightness, col)
                    .map_err(|e| e.to_string())?;
            }
            lighting::commit_rgb_profile(rgb.profile_idx, rgb.brightness)
                .map_err(|e| e.to_string())?;
        }
        "off" => {
            lighting::apply_preset("off").map_err(|e| e.to_string())?;
        }
        _ => {}
    }
    Ok(())
}

fn save_locked(state: &PersistedState) {
    if let Err(e) = save_state_atomic(Path::new(DAEMON_STATE_FILE), state) {
        eprintln!("legiond: failed to persist state to {}: {}", DAEMON_STATE_FILE, e);
    }
}

fn sync_from_hw_after_action(state: &mut PersistedState, detail: impl Into<String>) {
    let hw = collect_hw_snapshot();
    if let Some(p) = hw.thermal_profile {
        state.thermal_profile = Some(TrackedValue::synced(p));
    }
    if let (Some(f1), Some(f2)) = (hw.fan1_target, hw.fan2_target) {
        state.fans = Some(TrackedFans {
            manual: f1 > 0 || f2 > 0,
            desired_fan1: f1,
            desired_fan2: f2,
            last_hw_fan1_target: f1,
            last_hw_fan2_target: f2,
        });
    }
    if let Some(v) = hw.conservation_mode {
        state.conservation_mode = Some(TrackedValue::synced(v));
    }
    if let Some(v) = hw.rapid_charge {
        state.rapid_charge = Some(TrackedValue::synced(v));
    }
    if let Some(v) = hw.usb_charging {
        state.usb_charging = Some(TrackedValue::synced(v));
    }
    if let Some(v) = hw.fn_lock {
        state.fn_lock = Some(TrackedValue::synced(v));
    }
    if let Some(v) = hw.kbd_backlight {
        state.kbd_backlight = Some(TrackedValue::synced(v));
    }
    if let Some(v) = hw.camera_power {
        state.camera_power = Some(TrackedValue::synced(v));
    }
    if let (Some(ctrl), Some(d3)) = (hw.gpu_control, hw.gpu_d3cold) {
        if let Some(ref mut gm) = state.gpu_mode {
            gm.last_hw_control = ctrl;
            gm.last_hw_d3cold = d3;
        }
    }
    let active_custom = state
        .thermal_profile
        .as_ref()
        .map(|t| t.last_hw == "custom")
        .unwrap_or(false);
    for (name, (cur, _def, _w)) in hw.custom_attrs {
        match state.custom_attrs.get_mut(&name) {
            Some(t) => {
                t.last_hw = cur;
                if active_custom {
                    t.desired = cur;
                }
            }
            None => {
                state.custom_attrs.insert(name, TrackedValue::synced(cur));
            }
        }
    }
    state.last_sync_reason = "app_apply".to_string();
    state.last_sync_details = vec![detail.into()];
    state.last_updated_unix = unix_now();
    save_locked(state);
}

fn execute_reconcile(state: &mut PersistedState, is_new_boot: bool) -> Vec<String> {
    let boot_id = read_boot_id();
    let hw = collect_hw_snapshot();
    let actions = reconcile_state(state, &hw, &boot_id, is_new_boot);
    let mut notes = Vec::new();

    for (name, val) in &actions.apply_custom_attrs {
        match custom_mode::set_firmware_attribute(name, *val) {
            Ok(()) => {
                if let Some(slot) = state.custom_attrs.get_mut(name) {
                    slot.last_hw = *val;
                }
                notes.push(format!("restored {}={}", name, val));
            }
            Err(e) => notes.push(format!("failed restoring {}={}: {}", name, val, e)),
        }
    }

    if let Some((f1, f2)) = actions.apply_fans {
        match fan::set_both_fans(f1, f2) {
            Ok(updated) => {
                let u1 = updated.fans.first().map(|f| f.target_rpm).unwrap_or(f1);
                let u2 = updated.fans.get(1).map(|f| f.target_rpm).unwrap_or(f2);
                if let Some(ref mut tf) = state.fans {
                    tf.last_hw_fan1_target = u1;
                    tf.last_hw_fan2_target = u2;
                }
                notes.push(format!("restored fans=({},{})", u1, u2));
            }
            Err(e) => notes.push(format!("failed restoring fans: {}", e)),
        }
    }

    if let Some(ref mode_str) = actions.apply_gpu_mode {
        if let Ok(mode) = mode_str.parse::<GpuWorkingMode>() {
            match gpu_modes::set_gpu_working_mode_sysfs_only(mode) {
                Ok((ctrl, d3)) => {
                    if let Some(ref mut gm) = state.gpu_mode {
                        gm.last_hw_control = ctrl;
                        gm.last_hw_d3cold = d3;
                    }
                    notes.push(format!("restored gpu_mode={}", mode_str));
                }
                Err(e) => notes.push(format!("failed restoring gpu_mode={}: {}", mode_str, e)),
            }
        }
    }

    if actions.reapply_rgb {
        if let Some(ref rgb) = state.rgb {
            match apply_persisted_rgb(rgb) {
                Ok(()) => notes.push("restored saved RGB profile".to_string()),
                Err(e) => notes.push(format!("failed restoring RGB: {}", e)),
            }
        }
    }

    if !actions.synced_external.is_empty() {
        notes.push(format!(
            "synced external changes: {}",
            actions.synced_external.join(", ")
        ));
    }

    if !notes.is_empty() {
        state.last_sync_details = notes.clone();
    }

    if actions.state_changed || !notes.is_empty() {
        save_locked(state);
    }

    notes
}

struct LegionDaemon {
    conn: Connection,
    state: Arc<Mutex<PersistedState>>,
}

#[interface(name = "org.legionspace.Legion1")]
impl LegionDaemon {
    fn ping(&self) -> String {
        "ok".to_string()
    }

    fn get_sync_state(&self) -> zbus::fdo::Result<String> {
        let st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        serde_json::to_string(&*st).map_err(to_fdo_err)
    }

    fn reapply_saved(&self, #[zbus(header)] hdr: Header<'_>) -> zbus::fdo::Result<String> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        let mut notes = Vec::new();

        if let Some(ref prof) = st.thermal_profile {
            let desired = prof.desired.clone();
            if thermal::set_thermal_profile(&desired).is_ok() {
                notes.push(format!("profile={}", desired));
            }
        }
        if st.thermal_profile.as_ref().map(|t| t.desired.as_str()) == Some("custom") {
            let saved_attrs: Vec<(String, i64)> = st
                .custom_attrs
                .iter()
                .map(|(k, v)| (k.clone(), v.desired))
                .collect();
            for (name, val) in saved_attrs {
                if custom_mode::set_firmware_attribute(&name, val).is_ok() {
                    notes.push(format!("{}={}", name, val));
                }
            }
        }
        if let Some(ref tf) = st.fans {
            if tf.manual {
                let _ = fan::set_both_fans(tf.desired_fan1, tf.desired_fan2);
                notes.push(format!("fans=({},{})", tf.desired_fan1, tf.desired_fan2));
            }
        }
        let desired_gpu_mode = st.gpu_mode.as_ref().map(|gm| gm.desired_mode.clone());
        if let Some(mode_str) = desired_gpu_mode {
            if let Ok(mode) = mode_str.parse::<GpuWorkingMode>() {
                if let Ok((ctrl, d3)) = gpu_modes::set_gpu_working_mode_sysfs_only(mode) {
                    if let Some(ref mut g) = st.gpu_mode {
                        g.last_hw_control = ctrl;
                        g.last_hw_d3cold = d3;
                    }
                    notes.push(format!("gpu_mode={}", mode_str));
                }
            }
        }
        if let Some(ref rgb) = st.rgb {
            if apply_persisted_rgb(rgb).is_ok() {
                notes.push("rgb=reapplied".to_string());
            }
        }

        sync_from_hw_after_action(&mut st, format!("reapplied: {}", notes.join(", ")));
        serde_json::to_string(&notes).map_err(to_fdo_err)
    }

    fn set_thermal_profile(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        target: &str,
    ) -> zbus::fdo::Result<String> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let lower = target.to_lowercase();
        let allowed = [
            "quiet",
            "low",
            "low-power",
            "balance",
            "balanced",
            "perf",
            "performance",
            "max",
            "max-power",
            "turbo",
            "extreme",
            "custom",
        ];
        if !allowed.contains(&lower.as_str()) {
            return Err(FdoError::InvalidArgs(format!(
                "Invalid thermal profile '{}'",
                target
            )));
        }

        let updated = thermal::set_thermal_profile(&lower).map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        let cur = updated.current_profile.clone();
        // If switching back to 'custom', only update last_hw of custom attrs — keep user's desired values intact!
        st.thermal_profile = Some(TrackedValue::synced(cur.clone()));
        st.last_sync_reason = "app_apply".to_string();
        st.last_sync_details = vec![format!("thermal_profile={}", cur)];
        st.last_updated_unix = unix_now();
        save_locked(&st);

        serde_json::to_string(&updated).map_err(to_fdo_err)
    }

    fn set_fan_target(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        fan_id: u32,
        rpm: u32,
    ) -> zbus::fdo::Result<String> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        fan::set_fan_target(fan_id, rpm).map_err(to_fdo_err)?;
        let updated = fan::get_fan_status().map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        sync_from_hw_after_action(&mut st, format!("fan{}={}", fan_id, rpm));
        serde_json::to_string(&updated).map_err(to_fdo_err)
    }

    fn set_both_fans(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        fan1_rpm: u32,
        fan2_rpm: u32,
    ) -> zbus::fdo::Result<String> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let updated = fan::set_both_fans(fan1_rpm, fan2_rpm).map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        sync_from_hw_after_action(&mut st, format!("fans=({},{})", fan1_rpm, fan2_rpm));
        serde_json::to_string(&updated).map_err(to_fdo_err)
    }

    fn set_fan_full(&self, #[zbus(header)] hdr: Header<'_>) -> zbus::fdo::Result<String> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let updated = fan::set_full_speed().map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        sync_from_hw_after_action(&mut st, "fans=full");
        serde_json::to_string(&updated).map_err(to_fdo_err)
    }

    fn set_fan_auto(&self, #[zbus(header)] hdr: Header<'_>) -> zbus::fdo::Result<String> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let updated = fan::set_auto().map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        sync_from_hw_after_action(&mut st, "fans=auto");
        serde_json::to_string(&updated).map_err(to_fdo_err)
    }

    fn set_vpc_fan_mode(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        mode: u32,
    ) -> zbus::fdo::Result<bool> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        if mode > 4 {
            return Err(FdoError::InvalidArgs(format!("Invalid VPC fan mode {}", mode)));
        }
        fan::set_vpc_fan_mode(mode).map_err(to_fdo_err)?;
        Ok(true)
    }

    fn set_conservation_mode(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        enable: bool,
    ) -> zbus::fdo::Result<String> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let updated = battery::set_conservation_mode(enable).map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        sync_from_hw_after_action(&mut st, format!("conservation_mode={}", enable));
        serde_json::to_string(&updated).map_err(to_fdo_err)
    }

    fn set_usb_charging(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        enable: bool,
    ) -> zbus::fdo::Result<String> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let updated = battery::set_usb_charging(enable).map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        sync_from_hw_after_action(&mut st, format!("usb_charging={}", enable));
        serde_json::to_string(&updated).map_err(to_fdo_err)
    }

    fn set_rapid_charge(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        enable: bool,
    ) -> zbus::fdo::Result<bool> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let actual = platform::set_rapid_charge(enable).map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        sync_from_hw_after_action(&mut st, format!("rapid_charge={}", actual));
        Ok(actual)
    }

    fn set_fn_lock(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        enable: bool,
    ) -> zbus::fdo::Result<bool> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let actual = platform::set_fn_lock(enable).map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        sync_from_hw_after_action(&mut st, format!("fn_lock={}", actual));
        Ok(actual)
    }

    fn set_kbd_backlight(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        level: u32,
    ) -> zbus::fdo::Result<bool> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        lighting::set_acpi_backlight(level).map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        sync_from_hw_after_action(&mut st, format!("kbd_backlight={}", level));
        Ok(true)
    }

    fn set_camera_power(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        enable: bool,
    ) -> zbus::fdo::Result<bool> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let actual = platform::set_camera_power(enable).map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        sync_from_hw_after_action(&mut st, format!("camera_power={}", actual));
        Ok(actual)
    }

    fn set_firmware_attribute(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        name: &str,
        value: i64,
    ) -> zbus::fdo::Result<bool> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_TUNING)?;
        if !is_allowed_fw_attr(name) {
            return Err(FdoError::InvalidArgs(format!(
                "Firmware attribute '{}' is not in the security allowlist",
                name
            )));
        }
        custom_mode::set_firmware_attribute(name, value).map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        st.custom_attrs
            .insert(name.to_string(), TrackedValue::synced(value));
        st.last_sync_reason = "app_apply".to_string();
        st.last_sync_details = vec![format!("{}={}", name, value)];
        st.last_updated_unix = unix_now();
        save_locked(&st);
        Ok(true)
    }

    fn set_gpu_power_limit(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        watts: f64,
    ) -> zbus::fdo::Result<String> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        if !watts.is_finite() || watts <= 0.0 || watts > 500.0 {
            return Err(FdoError::InvalidArgs(format!("Invalid wattage: {}", watts)));
        }
        let msg = gpu::set_gpu_power_limit(watts as f32).map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        sync_from_hw_after_action(&mut st, format!("gpu_power_limit={:.1}W", watts));
        Ok(msg)
    }

    fn lock_gpu_clocks(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        min_mhz: u32,
        max_mhz: u32,
    ) -> zbus::fdo::Result<bool> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_TUNING)?;
        gpu::lock_gpu_clocks(min_mhz, max_mhz).map_err(to_fdo_err)?;
        Ok(true)
    }

    fn reset_gpu_clocks(&self, #[zbus(header)] hdr: Header<'_>) -> zbus::fdo::Result<bool> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_TUNING)?;
        gpu::reset_gpu_clocks().map_err(to_fdo_err)?;
        Ok(true)
    }

    fn set_gpu_working_mode(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        mode_str: &str,
    ) -> zbus::fdo::Result<String> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let mode: GpuWorkingMode = mode_str.parse().map_err(to_fdo_err)?;
        let (ctrl, d3) = gpu_modes::set_gpu_working_mode_sysfs_only(mode).map_err(to_fdo_err)?;
        let mode_key = match mode {
            GpuWorkingMode::Hybrid => "hybrid",
            GpuWorkingMode::DGpuOnly => "dgpu",
            GpuWorkingMode::IGpuOnly => "igpu",
            GpuWorkingMode::HybridAuto => "auto",
        };
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        st.gpu_mode = Some(TrackedGpuMode {
            desired_mode: mode_key.to_string(),
            last_hw_control: ctrl,
            last_hw_d3cold: d3,
        });
        st.last_sync_reason = "app_apply".to_string();
        st.last_sync_details = vec![format!("gpu_mode={}", mode_key)];
        st.last_updated_unix = unix_now();
        save_locked(&st);

        let status = gpu_modes::GpuModeStatus {
            active_mode: mode,
            mux_status: gpu_modes::get_mux_status(),
            dgpu_power_state: gpu_modes::get_gpu_runtime_pm_state(),
            powermizer_mode: None, // Applied in unprivileged user session (nvidia-settings)
            running_processes: gpu_modes::get_gpu_processes(),
            ac_connected: gpu_modes::is_ac_connected(),
        };
        serde_json::to_string(&status).map_err(to_fdo_err)
    }

    #[allow(clippy::too_many_arguments)]
    fn set_rgb_zone(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        zone: u8,
        effect_code: u8,
        speed: u8,
        brightness: u8,
        r: u8,
        g: u8,
        b: u8,
    ) -> zbus::fdo::Result<bool> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        if !(1..=4).contains(&zone) {
            return Err(FdoError::InvalidArgs("Zone must be 1..=4".into()));
        }
        let eff = effect_from_code(effect_code)?;
        let sp = speed.clamp(1, 4);
        let br = brightness.clamp(0, 3);
        lighting::set_zone_color(zone, eff, sp, br, RgbColor::new(r, g, b)).map_err(to_fdo_err)?;

        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        let mut rgb = st.rgb.clone().unwrap_or(PersistedRgb {
            kind: "zones".into(),
            preset: None,
            effect_code,
            speed: sp,
            brightness: br,
            zones: [[0, 211, 254]; 4],
            zone_effects: [0x01; 4],
            profile_idx: 1,
        });
        let idx = (zone - 1) as usize;
        rgb.kind = "zones".into();
        rgb.preset = None;
        rgb.zones[idx] = [r, g, b];
        rgb.zone_effects[idx] = effect_code;
        rgb.speed = sp;
        rgb.brightness = br;
        st.rgb = Some(rgb);
        st.last_sync_reason = "app_apply".into();
        st.last_sync_details = vec![format!("rgb zone {} updated", zone)];
        st.last_updated_unix = unix_now();
        save_locked(&st);
        Ok(true)
    }

    fn set_rgb_all(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        effect_code: u8,
        speed: u8,
        brightness: u8,
        r: u8,
        g: u8,
        b: u8,
    ) -> zbus::fdo::Result<bool> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let eff = effect_from_code(effect_code)?;
        let sp = speed.clamp(1, 4);
        let br = brightness.clamp(0, 3);
        lighting::set_all_zones(eff, sp, br, RgbColor::new(r, g, b)).map_err(to_fdo_err)?;

        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        st.rgb = Some(PersistedRgb {
            kind: if eff == LightingEffect::Off || br == 0 {
                "off".into()
            } else {
                "all".into()
            },
            preset: None,
            effect_code,
            speed: sp,
            brightness: br,
            zones: [[r, g, b]; 4],
            zone_effects: [effect_code; 4],
            profile_idx: 1,
        });
        st.last_sync_reason = "app_apply".into();
        st.last_sync_details = vec!["rgb all zones updated".into()];
        st.last_updated_unix = unix_now();
        save_locked(&st);
        Ok(true)
    }

    fn commit_rgb(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        profile_idx: u8,
        brightness: u8,
    ) -> zbus::fdo::Result<bool> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let idx = profile_idx.clamp(1, 4);
        let br = brightness.clamp(0, 3);
        lighting::commit_rgb_profile(idx, br).map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        if let Some(ref mut rgb) = st.rgb {
            rgb.profile_idx = idx;
            rgb.brightness = br;
            save_locked(&st);
        }
        Ok(true)
    }

    fn apply_rgb_preset(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        name: &str,
    ) -> zbus::fdo::Result<bool> {
        check_polkit(&self.conn, &hdr, POLKIT_ACTION_CONTROL)?;
        let lower = name.to_lowercase();
        let allowed = [
            "legion-blue",
            "cyan",
            "default",
            "crimson",
            "red",
            "stealth",
            "off",
            "cyberpunk",
            "spectrum",
            "wave",
            "rainbow",
        ];
        if !allowed.contains(&lower.as_str()) {
            return Err(FdoError::InvalidArgs(format!("Unknown RGB preset '{}'", name)));
        }
        lighting::apply_preset(&lower).map_err(to_fdo_err)?;
        let mut st = self.state.lock().map_err(|_| FdoError::Failed("state lock poisoned".into()))?;
        st.rgb = Some(PersistedRgb {
            kind: "preset".into(),
            preset: Some(lower.clone()),
            effect_code: 0x01,
            speed: 2,
            brightness: 3,
            zones: [[0, 211, 254]; 4],
            zone_effects: [0x01; 4],
            profile_idx: 1,
        });
        st.last_sync_reason = "app_apply".into();
        st.last_sync_details = vec![format!("rgb preset={}", lower)];
        st.last_updated_unix = unix_now();
        save_locked(&st);
        Ok(true)
    }
}

fn main() {
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("legiond must run as root (managed via legiond.service).");
        std::process::exit(1);
    }

    // Mark process as daemon so legion-cli hardware helpers execute directly instead of calling D-Bus
    legion_cli::dbus_client::set_daemon_mode(true);

    let boot_id = read_boot_id();
    let (mut initial_state, is_new_boot) = match load_state(Path::new(DAEMON_STATE_FILE)) {
        Some(s) => {
            let new_boot = !boot_id.is_empty() && s.last_boot_id != boot_id;
            (s, new_boot)
        }
        None => (PersistedState::default(), false),
    };

    let notes = execute_reconcile(&mut initial_state, is_new_boot);
    if !notes.is_empty() {
        eprintln!(
            "legiond: startup reconciliation (new_boot={}): {}",
            is_new_boot,
            notes.join("; ")
        );
    } else {
        save_locked(&initial_state);
    }

    let state = Arc::new(Mutex::new(initial_state));

    // Background watcher: detect external changes (Fn+Q, powerprofilesctl, sysfs writes)
    // and track AC/DC transitions when gpu_mode == "auto".
    let watcher_state = Arc::clone(&state);
    thread::spawn(move || {
        let mut last_ac = gpu_modes::is_ac_connected();
        loop {
            thread::sleep(Duration::from_secs(2));
            let cur_ac = gpu_modes::is_ac_connected();
            if let Ok(mut st) = watcher_state.lock() {
                if cur_ac != last_ac {
                    last_ac = cur_ac;
                    if st.gpu_mode.as_ref().map(|g| g.desired_mode.as_str()) == Some("auto") {
                        if let Ok((ctrl, d3)) =
                            gpu_modes::set_gpu_working_mode_sysfs_only(GpuWorkingMode::HybridAuto)
                        {
                            if let Some(ref mut g) = st.gpu_mode {
                                g.last_hw_control = ctrl;
                                g.last_hw_d3cold = d3;
                            }
                            st.last_sync_reason = "hybrid_auto_ac_switch".into();
                            st.last_sync_details =
                                vec![format!("ac_connected={}", cur_ac)];
                            st.last_updated_unix = unix_now();
                            save_locked(&st);
                        }
                    }
                }
                let _ = execute_reconcile(&mut st, false);
            }
        }
    });

    // Expose D-Bus system service
    let client_conn = match Connection::system() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("legiond: failed to connect to system D-Bus for Polkit checks: {}", e);
            std::process::exit(1);
        }
    };

    let daemon = LegionDaemon {
        conn: client_conn,
        state,
    };

    let _server_conn = match ConnBuilder::system()
        .and_then(|b| b.name(DBUS_NAME))
        .and_then(|b| b.serve_at(DBUS_PATH, daemon))
        .and_then(|b| b.build())
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("legiond: failed to register D-Bus service {}: {}", DBUS_NAME, e);
            std::process::exit(1);
        }
    };

    eprintln!("legiond: serving {} at {}", DBUS_NAME, DBUS_PATH);
    loop {
        thread::park();
    }
}
