use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DAEMON_STATE_DIR: &str = "/var/lib/legiond";
pub const DAEMON_STATE_FILE: &str = "/var/lib/legiond/state.json";

/// Strict allowlist of firmware tuning attributes permitted for privileged writes.
pub const ALLOWED_FW_ATTRS: &[&str] = &[
    "ppt_pl1_spl",
    "ppt_pl2_sppt",
    "ppt_pl3_fppt",
    "ppt_cpu_cl",
    "cpu_temp",
    "gpu_temp",
    "gpu_nv_ac_offset",
    "gpu_nv_ctgp",
    "gpu_nv_ppab",
    "gpu_nv_cpu_boost",
];

pub fn is_allowed_fw_attr(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.contains('\0')
        && ALLOWED_FW_ATTRS.contains(&name)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrackedValue<T> {
    pub desired: T,
    pub last_hw: T,
}

impl<T: Clone> TrackedValue<T> {
    pub fn synced(val: T) -> Self {
        Self {
            desired: val.clone(),
            last_hw: val,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrackedFans {
    pub manual: bool,
    pub desired_fan1: u32,
    pub desired_fan2: u32,
    pub last_hw_fan1_target: u32,
    pub last_hw_fan2_target: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrackedGpuMode {
    pub desired_mode: String,
    pub last_hw_control: String,
    pub last_hw_d3cold: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistedRgb {
    /// "zones" | "all" | "preset" | "off"
    pub kind: String,
    pub preset: Option<String>,
    pub effect_code: u8,
    pub speed: u8,
    pub brightness: u8,
    pub zones: [[u8; 3]; 4],
    pub zone_effects: [u8; 4],
    pub profile_idx: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedState {
    pub version: u32,
    pub last_boot_id: String,
    pub last_sync_reason: String,
    pub last_sync_details: Vec<String>,
    pub last_updated_unix: u64,
    pub thermal_profile: Option<TrackedValue<String>>,
    pub fans: Option<TrackedFans>,
    pub custom_attrs: BTreeMap<String, TrackedValue<i64>>,
    pub conservation_mode: Option<TrackedValue<bool>>,
    pub rapid_charge: Option<TrackedValue<bool>>,
    pub usb_charging: Option<TrackedValue<bool>>,
    pub fn_lock: Option<TrackedValue<bool>>,
    pub kbd_backlight: Option<TrackedValue<u32>>,
    pub camera_power: Option<TrackedValue<bool>>,
    pub gpu_mode: Option<TrackedGpuMode>,
    pub rgb: Option<PersistedRgb>,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            version: 1,
            last_boot_id: read_boot_id(),
            last_sync_reason: "initialized".to_string(),
            last_sync_details: Vec::new(),
            last_updated_unix: unix_now(),
            thermal_profile: None,
            fans: None,
            custom_attrs: BTreeMap::new(),
            conservation_mode: None,
            rapid_charge: None,
            usb_charging: None,
            fn_lock: None,
            kbd_backlight: None,
            camera_power: None,
            gpu_mode: None,
            rgb: None,
        }
    }
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn read_boot_id() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Resolve a system binary via known trusted absolute directories instead of trusting caller PATH.
pub fn resolve_trusted_bin(name: &str) -> PathBuf {
    let candidates = [
        "/usr/bin",
        "/usr/local/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
    ];
    for dir in candidates {
        let p = Path::new(dir).join(name);
        if p.exists() {
            return p;
        }
    }
    PathBuf::from(name)
}

pub fn load_state(path: &Path) -> Option<PersistedState> {
    let data = fs::read_to_string(path).ok()?;
    serde_json::from_str::<PersistedState>(&data).ok()
}

/// Atomic 0600 write (no symlink following) to prevent corruption or symlink attacks.
pub fn save_state_atomic(path: &Path, state: &PersistedState) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no parent dir"))?;
    fs::create_dir_all(parent)?;

    let tmp_name = format!(
        ".{}.tmp.{}",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("state"),
        std::process::id()
    );
    let tmp_path = parent.join(tmp_name);
    let _ = fs::remove_file(&tmp_path);

    let json = serde_json::to_string_pretty(state)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp_path)?;
    file.write_all(json.as_bytes())?;
    file.sync_all()?;
    drop(file);

    fs::rename(&tmp_path, path)?;
    Ok(())
}

/// Live hardware snapshot used by legiond for boot reconciliation and runtime external-change sync.
#[derive(Debug, Clone)]
pub struct HardwareSnapshot {
    pub thermal_profile: Option<String>,
    pub fan1_target: Option<u32>,
    pub fan2_target: Option<u32>,
    pub custom_attrs: BTreeMap<String, (i64, Option<i64>, bool)>, // (current, default, writable)
    pub conservation_mode: Option<bool>,
    pub rapid_charge: Option<bool>,
    pub usb_charging: Option<bool>,
    pub fn_lock: Option<bool>,
    pub kbd_backlight: Option<u32>,
    pub camera_power: Option<bool>,
    pub gpu_control: Option<String>,
    pub gpu_d3cold: Option<String>,
}

/// Decisions produced by reconciling `PersistedState` with `HardwareSnapshot`.
#[derive(Debug, Default)]
pub struct ReconcileActions {
    pub apply_custom_attrs: Vec<(String, i64)>,
    pub apply_fans: Option<(u32, u32)>,
    pub apply_gpu_mode: Option<String>,
    pub reapply_rgb: bool,
    pub synced_external: Vec<String>,
    pub upheld_saved: Vec<String>,
    pub state_changed: bool,
}

fn sync_opt_field<T: Clone + PartialEq + std::fmt::Debug>(
    slot: &mut Option<TrackedValue<T>>,
    hw: Option<T>,
    label: &str,
    actions: &mut ReconcileActions,
) -> bool {
    let Some(hw_val) = hw else {
        return false;
    };
    match slot {
        Some(tracked) => {
            if tracked.last_hw != hw_val {
                tracked.desired = hw_val.clone();
                tracked.last_hw = hw_val;
                actions.synced_external.push(label.to_string());
                actions.state_changed = true;
                return true;
            }
            false
        }
        None => {
            *slot = Some(TrackedValue::synced(hw_val));
            actions.state_changed = true;
            false
        }
    }
}

/// Reconcile saved state against live hardware.
/// - `is_new_boot == true`: first legiond start after reboot (new kernel boot_id).
///   * EC-persistent settings changed across reboot (e.g. from Windows / BIOS / Fn+Q) -> SYNC to hw!
///   * Volatile/kernel settings (PCI PM, custom attrs when EC stayed in `custom` and reset to default,
///     manual fan target when EC stayed on same profile and reset to 0, write-only RGB) -> UPHOLD saved!
///   * If EC profile changed externally (e.g. coming back from Windows on a different mode),
///     DO NOT overwrite Windows' mode and DO preserve saved custom_attrs desired values without forgetting them!
/// - `is_new_boot == false`: same Linux boot (daemon restart or runtime 2s poll).
///   * Any `hw != last_hw` means another Linux tool or hotkey changed it -> SYNC to hw!
pub fn reconcile_state(
    state: &mut PersistedState,
    hw: &HardwareSnapshot,
    current_boot_id: &str,
    is_new_boot: bool,
) -> ReconcileActions {
    let mut actions = ReconcileActions::default();

    let prev_profile = state.thermal_profile.as_ref().map(|t| t.last_hw.clone());
    let profile_changed_externally =
        sync_opt_field(&mut state.thermal_profile, hw.thermal_profile.clone(), "thermal_profile", &mut actions);
    let active_profile = hw
        .thermal_profile
        .as_deref()
        .unwrap_or_else(|| prev_profile.as_deref().unwrap_or(""));

    // EC-persistent settings: always honor external changes (Windows, BIOS, Fn+Q, powerprofilesctl)
    sync_opt_field(&mut state.conservation_mode, hw.conservation_mode, "conservation_mode", &mut actions);
    sync_opt_field(&mut state.rapid_charge, hw.rapid_charge, "rapid_charge", &mut actions);
    sync_opt_field(&mut state.usb_charging, hw.usb_charging, "usb_charging", &mut actions);
    sync_opt_field(&mut state.fn_lock, hw.fn_lock, "fn_lock", &mut actions);
    sync_opt_field(&mut state.kbd_backlight, hw.kbd_backlight, "kbd_backlight", &mut actions);
    sync_opt_field(&mut state.camera_power, hw.camera_power, "camera_power", &mut actions);

    // Custom mode firmware attributes
    for (name, &(hw_cur, hw_default, writable)) in &hw.custom_attrs {
        if !is_allowed_fw_attr(name) {
            continue;
        }
        match state.custom_attrs.get_mut(name) {
            Some(tracked) => {
                if tracked.last_hw != hw_cur {
                    if is_new_boot
                        && !profile_changed_externally
                        && active_profile == "custom"
                        && writable
                        && Some(hw_cur) == hw_default
                        && Some(tracked.desired) != hw_default
                    {
                        // Cold boot reset a volatile custom knob to factory default while profile stayed custom
                        actions.apply_custom_attrs.push((name.clone(), tracked.desired));
                        actions.upheld_saved.push(name.clone());
                    } else if active_profile != "custom" || profile_changed_externally {
                        // Profile changed or not in custom mode: show live hw in last_hw, NEVER forget saved desired!
                        tracked.last_hw = hw_cur;
                        actions.state_changed = true;
                    } else {
                        // Changed externally while in custom mode (e.g. Windows Legion Space or sysfs write)
                        tracked.desired = hw_cur;
                        tracked.last_hw = hw_cur;
                        actions.synced_external.push(name.clone());
                        actions.state_changed = true;
                    }
                }
            }
            None => {
                state.custom_attrs.insert(name.clone(), TrackedValue::synced(hw_cur));
                actions.state_changed = true;
            }
        }
    }

    // Fans
    if let (Some(f1), Some(f2)) = (hw.fan1_target, hw.fan2_target) {
        match &mut state.fans {
            Some(tf) => {
                if tf.last_hw_fan1_target != f1 || tf.last_hw_fan2_target != f2 {
                    if is_new_boot
                        && !profile_changed_externally
                        && tf.manual
                        && f1 == 0
                        && f2 == 0
                        && (tf.desired_fan1 > 0 || tf.desired_fan2 > 0)
                    {
                        actions.apply_fans = Some((tf.desired_fan1, tf.desired_fan2));
                        actions.upheld_saved.push("fans".to_string());
                    } else {
                        tf.last_hw_fan1_target = f1;
                        tf.last_hw_fan2_target = f2;
                        tf.desired_fan1 = f1;
                        tf.desired_fan2 = f2;
                        tf.manual = f1 > 0 || f2 > 0;
                        actions.synced_external.push("fans".to_string());
                        actions.state_changed = true;
                    }
                }
            }
            None => {
                state.fans = Some(TrackedFans {
                    manual: f1 > 0 || f2 > 0,
                    desired_fan1: f1,
                    desired_fan2: f2,
                    last_hw_fan1_target: f1,
                    last_hw_fan2_target: f2,
                });
                actions.state_changed = true;
            }
        }
    }

    // GPU PCI Runtime PM (Linux-only volatile kernel state)
    if let (Some(ctrl), Some(d3)) = (&hw.gpu_control, &hw.gpu_d3cold) {
        match &mut state.gpu_mode {
            Some(gm) => {
                if is_new_boot {
                    actions.apply_gpu_mode = Some(gm.desired_mode.clone());
                    actions.upheld_saved.push("gpu_mode".to_string());
                } else if gm.last_hw_control != *ctrl || gm.last_hw_d3cold != *d3 {
                    gm.last_hw_control = ctrl.clone();
                    gm.last_hw_d3cold = d3.clone();
                    // Infer mode if changed externally inside Linux
                    gm.desired_mode = if ctrl == "on" && d3 == "0" {
                        "dgpu".to_string()
                    } else {
                        "hybrid".to_string()
                    };
                    actions.synced_external.push("gpu_mode".to_string());
                    actions.state_changed = true;
                }
            }
            None => {
                state.gpu_mode = Some(TrackedGpuMode {
                    desired_mode: if ctrl == "on" && d3 == "0" {
                        "dgpu".to_string()
                    } else {
                        "hybrid".to_string()
                    },
                    last_hw_control: ctrl.clone(),
                    last_hw_d3cold: d3.clone(),
                });
                actions.state_changed = true;
            }
        }
    }

    // Write-only RGB (cannot be read back from ITE 8258 firmware): restore on fresh boot only
    if is_new_boot && state.rgb.is_some() {
        actions.reapply_rgb = true;
        actions.upheld_saved.push("rgb".to_string());
    }

    if is_new_boot || state.last_boot_id != current_boot_id {
        state.last_boot_id = current_boot_id.to_string();
        actions.state_changed = true;
    }

    if !actions.synced_external.is_empty() && !actions.upheld_saved.is_empty() {
        state.last_sync_reason = if is_new_boot {
            "boot_mixed_sync_and_upheld".to_string()
        } else {
            "external_sync".to_string()
        };
    } else if !actions.synced_external.is_empty() {
        state.last_sync_reason = if is_new_boot {
            "windows_or_bios_change_synced".to_string()
        } else {
            "external_sync".to_string()
        };
    } else if !actions.upheld_saved.is_empty() {
        state.last_sync_reason = "boot_upheld".to_string();
    }

    if actions.state_changed || !actions.synced_external.is_empty() || !actions.upheld_saved.is_empty() {
        let mut details = Vec::new();
        if !actions.synced_external.is_empty() {
            details.push(format!("synced: {}", actions.synced_external.join(", ")));
        }
        if !actions.upheld_saved.is_empty() {
            details.push(format!("upheld: {}", actions.upheld_saved.join(", ")));
        }
        if !details.is_empty() {
            state.last_sync_details = details;
        }
        state.last_updated_unix = unix_now();
    }

    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_hw() -> HardwareSnapshot {
        let mut custom_attrs = BTreeMap::new();
        custom_attrs.insert("ppt_pl1_spl".into(), (85, Some(70), true));
        custom_attrs.insert("gpu_temp".into(), (80, Some(87), true));
        HardwareSnapshot {
            thermal_profile: Some("custom".into()),
            fan1_target: Some(0),
            fan2_target: Some(0),
            custom_attrs,
            conservation_mode: Some(true),
            rapid_charge: Some(false),
            usb_charging: Some(true),
            fn_lock: Some(false),
            kbd_backlight: Some(0),
            camera_power: Some(true),
            gpu_control: Some("on".into()),
            gpu_d3cold: Some("0".into()),
        }
    }

    #[test]
    fn fw_attr_allowlist_blocks_traversal() {
        assert!(is_allowed_fw_attr("ppt_pl1_spl"));
        assert!(is_allowed_fw_attr("gpu_nv_ac_offset"));
        assert!(!is_allowed_fw_attr("../foo"));
        assert!(!is_allowed_fw_attr("/etc/passwd"));
        assert!(!is_allowed_fw_attr("ppt_pl1_spl/current_value"));
        assert!(!is_allowed_fw_attr("unknown_attr"));
        assert!(!is_allowed_fw_attr(""));
    }

    #[test]
    fn boot_from_windows_syncs_profile_and_preserves_custom_desired() {
        let mut st = PersistedState::default();
        st.last_boot_id = "boot-1".into();
        let hw1 = base_hw();
        reconcile_state(&mut st, &hw1, "boot-1", false);
        assert_eq!(st.custom_attrs["ppt_pl1_spl"].desired, 85);

        // Come back from Windows where user switched profile to balanced and turned off conservation
        let mut hw2 = base_hw();
        hw2.thermal_profile = Some("balanced".into());
        hw2.conservation_mode = Some(false);
        hw2.custom_attrs.insert("ppt_pl1_spl".into(), (70, Some(70), true));

        let actions = reconcile_state(&mut st, &hw2, "boot-2", true);
        assert_eq!(st.thermal_profile.as_ref().unwrap().desired, "balanced");
        assert_eq!(st.conservation_mode.as_ref().unwrap().desired, false);
        // Saved custom value MUST NOT be forgotten!
        assert_eq!(st.custom_attrs["ppt_pl1_spl"].desired, 85);
        assert_eq!(st.custom_attrs["ppt_pl1_spl"].last_hw, 70);
        assert!(actions.apply_custom_attrs.is_empty());
        assert!(actions.synced_external.contains(&"thermal_profile".to_string()));
        assert!(actions.synced_external.contains(&"conservation_mode".to_string()));
    }

    #[test]
    fn linux_cold_boot_upholds_volatile_custom_and_manual_fans() {
        let mut st = PersistedState::default();
        st.last_boot_id = "boot-1".into();
        let mut hw1 = base_hw();
        hw1.fan1_target = Some(3800);
        hw1.fan2_target = Some(3800);
        reconcile_state(&mut st, &hw1, "boot-1", false);

        // Reboot into Linux without touching Windows: profile stayed custom, EC reset volatile attrs/fans to default
        let mut hw2 = base_hw();
        hw2.custom_attrs.insert("ppt_pl1_spl".into(), (70, Some(70), true));
        hw2.custom_attrs.insert("gpu_temp".into(), (87, Some(87), true));
        hw2.fan1_target = Some(0);
        hw2.fan2_target = Some(0);

        let actions = reconcile_state(&mut st, &hw2, "boot-2", true);
        assert!(actions.apply_custom_attrs.contains(&("ppt_pl1_spl".into(), 85)));
        assert!(actions.apply_custom_attrs.contains(&("gpu_temp".into(), 80)));
        assert_eq!(actions.apply_fans, Some((3800, 3800)));
    }

    #[test]
    fn runtime_external_tweak_syncs_instead_of_overwriting() {
        let mut st = PersistedState::default();
        st.last_boot_id = "boot-1".into();
        reconcile_state(&mut st, &base_hw(), "boot-1", false);

        let mut hw2 = base_hw();
        hw2.fn_lock = Some(true);
        hw2.thermal_profile = Some("performance".into());
        let actions = reconcile_state(&mut st, &hw2, "boot-1", false);
        assert_eq!(st.fn_lock.as_ref().unwrap().desired, true);
        assert_eq!(st.thermal_profile.as_ref().unwrap().desired, "performance");
        assert!(actions.apply_custom_attrs.is_empty());
        assert!(actions.apply_fans.is_none());
        assert!(!actions.reapply_rgb);
    }
}
