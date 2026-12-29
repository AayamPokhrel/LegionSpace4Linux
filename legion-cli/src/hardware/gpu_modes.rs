use crate::error::{LegionError, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuWorkingMode {
    Hybrid,
    #[serde(rename = "dgpu")]
    DGpuOnly,
    #[serde(rename = "igpu")]
    IGpuOnly,
    #[serde(rename = "auto")]
    HybridAuto,
}

impl std::fmt::Display for GpuWorkingMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GpuWorkingMode::Hybrid => write!(f, "Hybrid (Optimus)"),
            GpuWorkingMode::DGpuOnly => write!(f, "dGPU Mode (Discrete)"),
            GpuWorkingMode::IGpuOnly => write!(f, "Hybrid-iGPU Mode (Eco)"),
            GpuWorkingMode::HybridAuto => write!(f, "Hybrid-Auto Mode"),
        }
    }
}

impl std::str::FromStr for GpuWorkingMode {
    type Err = LegionError;

    fn from_str(s: &str) -> Result<Self> {
        match s.to_lowercase().trim() {
            "hybrid" | "optimus" => Ok(GpuWorkingMode::Hybrid),
            "dgpu" | "discrete" | "dedicated" => Ok(GpuWorkingMode::DGpuOnly),
            "igpu" | "integrated" | "eco" | "battery" => Ok(GpuWorkingMode::IGpuOnly),
            "auto" | "hybrid-auto" | "hybrid_auto" => Ok(GpuWorkingMode::HybridAuto),
            _ => Err(LegionError::InvalidValue(format!(
                "Invalid GPU mode '{}'. Valid modes: hybrid, dgpu, igpu, auto",
                s
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuProcessInfo {
    pub pid: u32,
    pub name: String,
    pub used_memory_mib: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuModeStatus {
    pub active_mode: GpuWorkingMode,
    pub mux_status: String,
    pub dgpu_power_state: String,
    pub powermizer_mode: Option<u32>,
    pub running_processes: Vec<GpuProcessInfo>,
    pub ac_connected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuConfigFile {
    pub active_mode: GpuWorkingMode,
    #[serde(default)]
    pub powermizer_mode: Option<u32>,
}

pub fn get_config_dir() -> PathBuf {
    // Security (C4): never construct /home/{SUDO_USER} directly.
    // Use XDG_CONFIG_HOME (if absolute) or HOME of the invoking user.
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        let p = PathBuf::from(xdg);
        if p.is_absolute() && !p.to_string_lossy().contains("..") {
            return p.join("legionspace");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let p = PathBuf::from(home);
        if p.is_absolute() {
            return p.join(".config").join("legionspace");
        }
    }
    PathBuf::from("/tmp/legionspace-config")
}

/// No-op: privileged daemon owns /var/lib/legiond (0600 root:root) and user apps
/// run unprivileged, so path-based chown via SUDO_UID/SUDO_GID is no longer used (C4).
#[cfg(unix)]
pub fn fix_file_owner<P: AsRef<Path>>(_path: P) {}

pub fn is_ac_connected() -> bool {
    let adp_paths = [
        "/sys/class/power_supply/ADP0/online",
        "/sys/class/power_supply/ADP1/online",
        "/sys/class/power_supply/AC/online",
    ];
    let mut found_any = false;
    for p in adp_paths {
        if let Ok(val) = fs::read_to_string(p) {
            found_any = true;
            if val.trim() == "1" {
                return true;
            }
        }
    }
    if found_any {
        return false;
    }
    // Fallback: scan /sys/class/power_supply for any Mains adapter
    if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let dir = entry.path();
            if let Ok(t) = fs::read_to_string(dir.join("type")) {
                if t.trim() == "Mains" {
                    if let Ok(val) = fs::read_to_string(dir.join("online")) {
                        return val.trim() == "1";
                    }
                }
            }
        }
    }
    false
}

pub fn load_gpu_config() -> GpuConfigFile {
    let path = get_config_dir().join("gpu_mode.json");
    if let Ok(data) = fs::read_to_string(&path) {
        if let Ok(cfg) = serde_json::from_str::<GpuConfigFile>(&data) {
            return cfg;
        }
        if let Ok(mode) = serde_json::from_str::<GpuWorkingMode>(&data) {
            return GpuConfigFile {
                active_mode: mode,
                powermizer_mode: Some(0),
            };
        }
    }
    GpuConfigFile {
        active_mode: GpuWorkingMode::Hybrid,
        powermizer_mode: Some(0),
    }
}

pub fn save_gpu_config(cfg: &GpuConfigFile) {
    let dir = get_config_dir();
    let _ = fs::create_dir_all(&dir);
    fix_file_owner(&dir);
    let path = dir.join("gpu_mode.json");
    if let Ok(data) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(&path, data);
        fix_file_owner(&path);
    }
}

pub fn get_saved_gpu_mode() -> GpuWorkingMode {
    load_gpu_config().active_mode
}

pub fn save_gpu_mode(mode: GpuWorkingMode) {
    let mut cfg = load_gpu_config();
    cfg.active_mode = mode;
    save_gpu_config(&cfg);
}

pub fn get_saved_powermizer_mode() -> u32 {
    load_gpu_config().powermizer_mode.unwrap_or(0)
}

pub fn save_powermizer_mode(mode: u32) {
    let mut cfg = load_gpu_config();
    cfg.powermizer_mode = Some(mode);
    save_gpu_config(&cfg);
}

fn get_nvidia_pci_dir() -> PathBuf {
    let standard = PathBuf::from("/sys/bus/pci/devices/0000:01:00.0");
    if standard.exists() {
        return standard;
    }
    if let Ok(entries) = fs::read_dir("/sys/bus/pci/devices") {
        for entry in entries.flatten() {
            let vendor_path = entry.path().join("vendor");
            if let Ok(vendor) = fs::read_to_string(vendor_path) {
                if vendor.trim().eq_ignore_ascii_case("0x10de") {
                    return entry.path();
                }
            }
        }
    }
    standard
}

pub fn get_gpu_runtime_pm_state() -> String {
    let p = get_nvidia_pci_dir().join("power/runtime_status");
    if let Ok(s) = fs::read_to_string(p) {
        return s.trim().to_string();
    }
    "active".to_string()
}

pub fn get_mux_status() -> String {
    // Dynamically scan /sys/class/drm/card*-eDP-* and inspect the owning PCI GPU vendor
    // (0x10de = NVIDIA dGPU, 0x1002 = AMD iGPU, 0x8086 = Intel iGPU).
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.contains("-eDP-") {
                continue;
            }
            let path = entry.path();
            let status = fs::read_to_string(path.join("status"))
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            if status != "connected" {
                continue;
            }
            if let Some(card_name) = name.split('-').next() {
                let vendor = fs::read_to_string(format!("/sys/class/drm/{}/device/vendor", card_name))
                    .map(|s| s.trim().to_lowercase())
                    .unwrap_or_default();
                if vendor == "0x10de" {
                    return format!("Discrete dGPU driving internal panel ({})", name);
                } else if vendor == "0x1002" {
                    return format!("Dynamic Display Switch (AMD iGPU driving {})", name);
                } else if vendor == "0x8086" {
                    return format!("Dynamic Display Switch (Intel iGPU driving {})", name);
                }
            }
        }
    }
    "Advanced Optimus (Dynamic DDS)".to_string()
}

pub fn get_gpu_processes() -> Vec<GpuProcessInfo> {
    let mut procs = Vec::new();
    let mut seen_pids = std::collections::HashSet::new();

    // 1. Compute processes (exact VRAM via CSV)
    let output = Command::new(crate::state::resolve_trusted_bin("nvidia-smi"))
        .args([
            "--query-compute-apps=pid,process_name,used_gpu_memory",
            "--format=csv,noheader,nounits",
        ])
        .output();

    if let Ok(out) = output {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
            if parts.len() >= 3 {
                if let (Ok(pid), Ok(mem)) = (parts[0].parse::<u32>(), parts[2].parse::<u64>()) {
                    seen_pids.insert(pid);
                    procs.push(GpuProcessInfo {
                        pid,
                        name: parts[1].to_string(),
                        used_memory_mib: mem,
                    });
                }
            }
        }
    }

    // 2. Graphics + compute processes via `nvidia-smi pmon -c 1`
    if let Ok(out) = Command::new(crate::state::resolve_trusted_bin("nvidia-smi"))
        .args(["pmon", "-c", "1"])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                let cols: Vec<&str> = trimmed.split_whitespace().collect();
                if cols.len() >= 10 {
                    if let Ok(pid) = cols[1].parse::<u32>() {
                        if seen_pids.insert(pid) {
                            let proc_name = cols[9].to_string();
                            procs.push(GpuProcessInfo {
                                pid,
                                name: format!("{} [{}]", proc_name, cols[2]),
                                used_memory_mib: 0,
                            });
                        }
                    }
                }
            }
        }
    }

    procs
}

fn prepare_nvidia_settings_command() -> Option<Command> {
    // Security (C5): never invoke nvidia-settings with untrusted Xauthority as root.
    if unsafe { libc::geteuid() == 0 } {
        return None;
    }

    let mut cmd = Command::new(crate::state::resolve_trusted_bin("nvidia-settings"));

    if let Ok(disp) = std::env::var("DISPLAY") {
        cmd.env("DISPLAY", disp);
    } else {
        cmd.env("DISPLAY", ":0");
    }

    if let Ok(xauth) = std::env::var("XAUTHORITY") {
        let p = Path::new(&xauth);
        if p.is_file() {
            cmd.env("XAUTHORITY", p);
        }
    } else {
        let uid = unsafe { libc::getuid() };
        let run_user = format!("/run/user/{}", uid);
        if let Ok(entries) = fs::read_dir(&run_user) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let s = name.to_string_lossy();
                if !(s.starts_with(".mutter-Xwaylandauth") || s.starts_with("Xauthority")) {
                    continue;
                }
                let path = entry.path();
                if let Ok(meta) = fs::symlink_metadata(&path) {
                    use std::os::unix::fs::MetadataExt;
                    if meta.file_type().is_file() && meta.uid() == uid {
                        cmd.env("XAUTHORITY", path);
                        break;
                    }
                }
            }
        }
    }

    Some(cmd)
}

pub fn get_powermizer_mode() -> Option<u32> {
    if let Some(mut cmd) = prepare_nvidia_settings_command() {
        cmd.args(["-q", "GPUPowerMizerMode"]);

        if let Ok(output) = cmd.output() {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                for line in text.lines() {
                    if line.contains("Attribute 'GPUPowerMizerMode'") {
                        if let Some(pos) = line.find("): ") {
                            let val_str = &line[pos + 3..].trim_end_matches('.');
                            if let Ok(val) = val_str.trim().parse::<u32>() {
                                return Some(val);
                            }
                        }
                    }
                }
            }
        }
    }

    // Fall back to saved configured powermizer mode
    Some(get_saved_powermizer_mode())
}

pub fn set_powermizer_mode(mode: u32) -> Result<()> {
    if mode > 2 {
        return Err(LegionError::InvalidValue(format!(
            "Invalid PowerMizer mode {}. Valid values: 0 (Adaptive), 1 (Prefer Maximum Performance), 2 (Auto)",
            mode
        )));
    }
    // Always persist the user's selected PowerMizer mode
    save_powermizer_mode(mode);

    let mut cmd = prepare_nvidia_settings_command().ok_or_else(|| {
        LegionError::UnsupportedFeature(
            "PowerMizer (nvidia-settings) must be run inside the user's graphical session, not as root."
                .into(),
        )
    })?;
    cmd.args(["-a", &format!("[gpu:0]/GPUPowerMizerMode={}", mode)]);

    let output = cmd.output().map_err(LegionError::Io)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(LegionError::UnsupportedFeature(format!(
            "nvidia-settings failed to apply GPUPowerMizerMode={}: {} {}",
            mode,
            stderr.trim(),
            stdout.trim()
        )));
    }
    Ok(())
}

pub fn get_gpu_mode_status() -> GpuModeStatus {
    // Prefer daemon's synchronized mode when available so external/reboot sync reflects immediately
    let active_mode = crate::dbus_client::get_sync_state()
        .ok()
        .and_then(|s| s.gpu_mode)
        .and_then(|gm| gm.desired_mode.parse::<GpuWorkingMode>().ok())
        .unwrap_or_else(get_saved_gpu_mode);
    let mux_status = get_mux_status();
    let dgpu_power_state = get_gpu_runtime_pm_state();
    let powermizer_mode = get_powermizer_mode();
    let running_processes = get_gpu_processes();
    let ac_connected = is_ac_connected();

    GpuModeStatus {
        active_mode,
        mux_status,
        dgpu_power_state,
        powermizer_mode,
        running_processes,
        ac_connected,
    }
}

pub fn read_nvidia_pm_pair() -> (Option<String>, Option<String>) {
    let pci = get_nvidia_pci_dir();
    let ctrl = fs::read_to_string(pci.join("power/control"))
        .ok()
        .map(|s| s.trim().to_string());
    let d3 = fs::read_to_string(pci.join("d3cold_allowed"))
        .ok()
        .map(|s| s.trim().to_string());
    (ctrl, d3)
}

/// Apply only root-level PCI runtime PM / D3cold knobs (used by `legiond`).
pub fn set_gpu_working_mode_sysfs_only(mode: GpuWorkingMode) -> Result<(String, String)> {
    let pci = get_nvidia_pci_dir();
    let control_path = pci.join("power/control");
    let d3cold_path = pci.join("d3cold_allowed");

    let (ctrl_val, d3_val) = match mode {
        GpuWorkingMode::Hybrid | GpuWorkingMode::IGpuOnly => ("auto", "1"),
        GpuWorkingMode::DGpuOnly => ("on", "0"),
        GpuWorkingMode::HybridAuto => {
            if is_ac_connected() {
                ("on", "0")
            } else {
                ("auto", "1")
            }
        }
    };

    write_sysfs_checked(&control_path, ctrl_val)?;
    write_sysfs_checked(&d3cold_path, d3_val)?;
    Ok((ctrl_val.to_string(), d3_val.to_string()))
}

fn write_sysfs_checked(path: &Path, val: &str) -> Result<()> {
    if !path.exists() {
        return Err(LegionError::UnsupportedFeature(format!(
            "Sysfs path '{}' does not exist",
            path.display()
        )));
    }
    fs::write(path, val).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            LegionError::PermissionDenied {
                path: path.display().to_string(),
                action: "write",
            }
        } else {
            LegionError::Io(e)
        }
    })
}

pub fn set_gpu_working_mode(mode: GpuWorkingMode) -> Result<GpuModeStatus> {
    let mode_key = match mode {
        GpuWorkingMode::Hybrid => "hybrid",
        GpuWorkingMode::DGpuOnly => "dgpu",
        GpuWorkingMode::IGpuOnly => "igpu",
        GpuWorkingMode::HybridAuto => "auto",
    };

    let target_pm = match mode {
        GpuWorkingMode::DGpuOnly => 1,
        GpuWorkingMode::Hybrid | GpuWorkingMode::IGpuOnly => 0,
        GpuWorkingMode::HybridAuto => {
            if is_ac_connected() { 1 } else { 0 }
        }
    };

    if crate::dbus_client::should_use_daemon() {
        let mut status = crate::dbus_client::set_gpu_working_mode(mode_key)?;
        save_gpu_mode(mode);
        let _ = set_powermizer_mode(target_pm);
        status.powermizer_mode = get_powermizer_mode();
        return Ok(status);
    }

    set_gpu_working_mode_sysfs_only(mode)?;
    if unsafe { libc::geteuid() != 0 } {
        let _ = set_powermizer_mode(target_pm);
    }
    save_gpu_mode(mode);
    Ok(get_gpu_mode_status())
}
