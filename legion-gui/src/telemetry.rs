use eframe::egui;
use legion_cli::hardware::{
    battery::{self, BatteryDetails},
    custom_mode::{self, CustomModeConfig},
    fan::{self, FanSystemStatus},
    gpu::{self, GpuTelemetry},
    gpu_modes::{self, GpuModeStatus},
    lighting::{self, LightingStatus},
    oled::{self, OledCareSettings},
    platform::{self, PlatformFeatures},
    probe::{self, DmiInfo},
    thermal::{self, ThermalStatus},
};
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{channel, Receiver};
use std::thread;
use std::time::Duration;

// ==============================================================================
// Ultra-Optimized Telemetry Worker
// ------------------------------------------------------------------------------
// - Pre-formats all display strings off the UI thread (zero per-frame allocs!)
// - Calls ctx.request_repaint() ONLY when the hardware snapshot digest changes
//   (true zero-idle repaint when system values remain steady)
// ==============================================================================

#[derive(Clone, Default)]
pub struct SystemTelemetry {
    pub cpu_model: String,
    pub cpu_usage_pct: f32,
    pub cpu_freq_ghz: f32,
    pub cpu_temp_c: u32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_usage_pct: f32,
}

#[derive(Clone, Default)]
pub struct FormattedTelemetry {
    pub gpu_label: String,
    pub hero_subtitle: String,
    pub cpu_temp_badge: String,
    pub gpu_temp_badge: String,
    pub fan_rpm_badge: String,
    pub batt_pct_badge: String,
    pub cpu_freq_str: String,
    pub cpu_usage_str: String,
    pub cpu_temp_str: String,
    pub ram_usage_str: String,
    pub ram_used_str: String,
    pub ram_total_str: String,
    pub gpu_power_str: String,
    pub gpu_temp_str: String,
    pub gpu_clock_str: String,
    pub fan1_rpm_str: String,
    pub fan2_rpm_str: String,
    pub batt_pct_str: String,
    pub batt_health_str: String,
    pub batt_wh_str: String,
    pub batt_cycle_str: String,
    pub batt_power_str: String,
    pub bios_sync_str: String,
}

#[derive(Clone)]
pub struct AppStateSnapshot {
    pub dmi: DmiInfo,
    pub thermal: Option<ThermalStatus>,
    pub fans: Option<FanSystemStatus>,
    pub gpu: Option<GpuTelemetry>,
    pub battery: Option<BatteryDetails>,
    pub platform: PlatformFeatures,
    pub gpu_mode: GpuModeStatus,
    pub oled: OledCareSettings,
    #[allow(dead_code)]
    pub lighting: Option<LightingStatus>,
    pub custom: Option<CustomModeConfig>,
    pub sync_reason: Option<String>,
    pub telemetry: SystemTelemetry,
    pub fmt: FormattedTelemetry,
    digest: u64,
}

impl AppStateSnapshot {
    pub fn refresh_formatted(&mut self) {
        self.fmt = build_formatted(
            &self.dmi,
            self.fans.as_ref(),
            self.gpu.as_ref(),
            self.battery.as_ref(),
            self.sync_reason.as_deref(),
            &self.telemetry,
        );
        self.digest = compute_digest(self);
    }
}

fn build_formatted(
    dmi: &DmiInfo,
    fans: Option<&FanSystemStatus>,
    gpu: Option<&GpuTelemetry>,
    battery: Option<&BatteryDetails>,
    sync_reason: Option<&str>,
    t: &SystemTelemetry,
) -> FormattedTelemetry {
    let cpu_short = t.cpu_model.replace(" with Radeon Graphics", "");
    let gpu_label = gpu
        .map(|g| g.name.replace("NVIDIA GeForce ", ""))
        .unwrap_or_else(|| "NVIDIA dGPU".into());
    let ram_label = if t.ram_total_gb > 0.0 {
        format!("{:.0} GB RAM", t.ram_total_gb.round())
    } else {
        "DDR5 RAM".into()
    };
    let fan1 = fans.and_then(|f| f.fans.first()).map(|f| f.current_rpm).unwrap_or(0);
    let fan2 = fans.and_then(|f| f.fans.get(1)).map(|f| f.current_rpm).unwrap_or(0);
    let gpu_temp = gpu.map(|g| g.current_temp_c).unwrap_or(0);
    let batt_pct = battery.map(|b| b.capacity_percent).unwrap_or(0);

    let sync_label = match sync_reason {
        Some("app_apply") => "Synced (app)",
        Some("boot_upheld") => "Upheld (boot)",
        Some("external_sync") => "Synced (system)",
        Some("windows_or_bios_change_synced") => "Synced (BIOS/Win)",
        Some("boot_mixed_sync_and_upheld") => "Synced + Upheld",
        Some(other) => other,
        None => "legiond offline",
    }
    .to_owned();

    let (batt_health_str, batt_wh_str, batt_cycle_str, batt_power_str) = match battery {
        Some(b) => (
            b.health_percent
                .map(|h| format!("Health: {:.1}%", h))
                .unwrap_or_else(|| "Health: N/A".into()),
            format!("{:.1} / {:.1} Wh (Design)", b.energy_full_wh, b.energy_design_wh),
            format!(
                "Charge Cycles: {}",
                b.cycle_count.map(|c| c.to_string()).unwrap_or_else(|| "N/A".into())
            ),
            format!("Power Draw: {:.2} W", b.power_now_w),
        ),
        None => (
            "Health: N/A".into(),
            "N/A".into(),
            "Charge Cycles: N/A".into(),
            "Power Draw: N/A".into(),
        ),
    };

    FormattedTelemetry {
        hero_subtitle: format!("{} · {} · {}", cpu_short, gpu_label, ram_label),
        gpu_label,
        cpu_temp_badge: format!("{} °C CPU", t.cpu_temp_c),
        gpu_temp_badge: format!("{} °C GPU", gpu_temp),
        fan_rpm_badge: format!("{} RPM", fan1),
        batt_pct_badge: format!("{}% Battery", batt_pct),
        cpu_freq_str: format!("{:.2} GHz", t.cpu_freq_ghz),
        cpu_usage_str: format!("{:.0}%", t.cpu_usage_pct),
        cpu_temp_str: format!("{} °C", t.cpu_temp_c),
        ram_usage_str: format!("{:.0}%", t.ram_usage_pct),
        ram_used_str: format!("{:.1} GB", t.ram_used_gb),
        ram_total_str: format!("{:.1} GB", t.ram_total_gb),
        gpu_power_str: format!("{:.1} W", gpu.map(|g| g.power_draw_w).unwrap_or(0.0)),
        gpu_temp_str: format!("{}°C", gpu_temp),
        gpu_clock_str: format!("{} MHz", gpu.map(|g| g.graphics_clock_mhz).unwrap_or(0)),
        fan1_rpm_str: format!("{} RPM", fan1),
        fan2_rpm_str: format!("{} RPM", fan2),
        batt_pct_str: format!("{}%", batt_pct),
        batt_health_str,
        batt_wh_str,
        batt_cycle_str,
        batt_power_str,
        bios_sync_str: format!("BIOS {} · {}", dmi.bios_version, sync_label),
    }
}

fn compute_digest(s: &AppStateSnapshot) -> u64 {
    let mut h = DefaultHasher::new();
    s.telemetry.cpu_temp_c.hash(&mut h);
    (s.telemetry.cpu_usage_pct.round() as i32).hash(&mut h);
    ((s.telemetry.cpu_freq_ghz * 10.0).round() as i32).hash(&mut h);
    ((s.telemetry.ram_used_gb * 10.0).round() as i32).hash(&mut h);
    if let Some(t) = &s.thermal {
        t.active_mode.hash(&mut h);
        t.power_led_color.hash(&mut h);
    }
    if let Some(f) = &s.fans {
        for fan in &f.fans {
            (fan.current_rpm / 25).hash(&mut h);
            fan.target_rpm.hash(&mut h);
        }
    }
    if let Some(g) = &s.gpu {
        g.current_temp_c.hash(&mut h);
        ((g.power_draw_w * 2.0).round() as i32).hash(&mut h);
        (g.power_limit_w.round() as i32).hash(&mut h);
        (g.graphics_clock_mhz / 25).hash(&mut h);
        g.powerd_active.hash(&mut h);
    }
    if let Some(b) = &s.battery {
        b.capacity_percent.hash(&mut h);
        b.status.hash(&mut h);
        b.conservation_mode.hash(&mut h);
        b.usb_charging.hash(&mut h);
        ((b.power_now_w * 4.0).round() as i32).hash(&mut h);
    }
    s.platform.rapid_charge.hash(&mut h);
    s.platform.fn_lock.hash(&mut h);
    s.platform.camera_power.hash(&mut h);
    format!("{:?}", s.gpu_mode.active_mode).hash(&mut h);
    s.gpu_mode.ac_connected.hash(&mut h);
    s.gpu_mode.powermizer_mode.hash(&mut h);
    s.gpu_mode.running_processes.len().hash(&mut h);
    s.oled.master_oled_protection.hash(&mut h);
    s.oled.pixel_shift_enabled.hash(&mut h);
    s.oled.taskbar_dimming_enabled.hash(&mut h);
    s.oled.default_dark_mode.hash(&mut h);
    s.oled.lcd_overdrive_enabled.hash(&mut h);
    s.oled.adaptive_refresh_rate.hash(&mut h);
    (s.oled.screen_on_seconds / 60).hash(&mut h);
    s.sync_reason.hash(&mut h);
    if let Some(l) = &s.lighting {
        l.acpi_backlight_level.hash(&mut h);
    }
    h.finish()
}

pub fn read_cpu_model() -> String {
    if let Ok(info) = fs::read_to_string("/proc/cpuinfo") {
        for line in info.lines() {
            if line.starts_with("model name") {
                if let Some(val) = line.split(':').nth(1) {
                    let s = val.trim();
                    if !s.is_empty() {
                        return s.to_string();
                    }
                }
            }
        }
    }
    "AMD Ryzen CPU".to_string()
}

struct CpuSample {
    idle: f64,
    total: f64,
}

fn read_cpu_sample() -> Option<CpuSample> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    let line = stat.lines().next()?;
    let mut iter = line.split_whitespace().skip(1).filter_map(|s| s.parse::<f64>().ok());
    let mut total = 0.0;
    let mut idle = 0.0;
    for (idx, val) in iter.by_ref().enumerate() {
        total += val;
        if idx == 3 || idx == 4 {
            idle += val;
        }
    }
    if total > 0.0 {
        Some(CpuSample { idle, total })
    } else {
        None
    }
}

pub fn read_cpu_freq_ghz() -> f32 {
    if let Ok(info) = fs::read_to_string("/proc/cpuinfo") {
        let mut sum = 0.0f32;
        let mut count = 0u32;
        for line in info.lines() {
            if line.starts_with("cpu MHz") {
                if let Some(val_str) = line.split(':').nth(1) {
                    if let Ok(mhz) = val_str.trim().parse::<f32>() {
                        sum += mhz;
                        count += 1;
                    }
                }
            }
        }
        if count > 0 {
            return (sum / count as f32) / 1000.0;
        }
    }
    0.0
}

pub fn read_ram_stats() -> (f32, f32, f32) {
    if let Ok(info) = fs::read_to_string("/proc/meminfo") {
        let mut total_kb = 0.0;
        let mut avail_kb = 0.0;
        for line in info.lines() {
            if line.starts_with("MemTotal:") {
                total_kb = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0.0);
            } else if line.starts_with("MemAvailable:") {
                avail_kb = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0.0);
            }
        }
        if total_kb > 0.0 {
            let total_gb = total_kb / (1024.0 * 1024.0);
            let used_gb = (total_kb - avail_kb) / (1024.0 * 1024.0);
            return (used_gb, total_gb, (used_gb / total_gb) * 100.0);
        }
    }
    (0.0, 0.0, 0.0)
}

pub fn read_cpu_temp_c() -> u32 {
    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(name) = fs::read_to_string(p.join("name")) {
                let name = name.trim();
                if name == "k10temp" || name == "coretemp" || name == "zenpower" {
                    for temp_file in ["temp1_input", "temp2_input", "temp3_input"] {
                        if let Ok(val_str) = fs::read_to_string(p.join(temp_file)) {
                            if let Ok(mut val) = val_str.trim().parse::<u32>() {
                                if val > 1000 {
                                    val /= 1000;
                                }
                                if (20..=115).contains(&val) {
                                    return val;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        for entry in entries.flatten() {
            if let Ok(val_str) = fs::read_to_string(entry.path().join("temp1_input")) {
                if let Ok(mut val) = val_str.trim().parse::<u32>() {
                    if val > 1000 {
                        val /= 1000;
                    }
                    if (25..=105).contains(&val) {
                        return val;
                    }
                }
            }
        }
    }
    0
}

pub fn start_telemetry_thread(ctx: egui::Context) -> (Receiver<AppStateSnapshot>, AppStateSnapshot) {
    let (tx, rx) = channel();

    let cpu_model = read_cpu_model();
    let dmi = probe::probe_dmi();
    let (init_ram_used, init_ram_total, init_ram_pct) = read_ram_stats();
    let init_tel = SystemTelemetry {
        cpu_model: cpu_model.clone(),
        cpu_usage_pct: 0.0,
        cpu_freq_ghz: read_cpu_freq_ghz(),
        cpu_temp_c: read_cpu_temp_c(),
        ram_used_gb: init_ram_used,
        ram_total_gb: init_ram_total,
        ram_usage_pct: init_ram_pct,
    };

    let mut initial = AppStateSnapshot {
        dmi,
        thermal: thermal::get_thermal_status().ok(),
        fans: fan::get_fan_status().ok(),
        gpu: gpu::get_gpu_telemetry().ok(),
        battery: battery::get_battery_details().ok(),
        platform: platform::get_platform_features(),
        gpu_mode: gpu_modes::get_gpu_mode_status(),
        oled: oled::load_oled_settings(),
        lighting: lighting::get_lighting_status().ok(),
        custom: custom_mode::get_custom_mode_config().ok(),
        sync_reason: legion_cli::dbus_client::get_sync_state().ok().map(|s| s.last_sync_reason),
        telemetry: init_tel,
        fmt: FormattedTelemetry::default(),
        digest: 0,
    };
    initial.refresh_formatted();
    let init_digest = initial.digest;
    let dmi_static = initial.dmi.clone();

    thread::spawn(move || {
        let mut prev_sample = read_cpu_sample();
        let mut cpu_pct = 0.0f32;
        let mut last_digest = init_digest;

        loop {
            thread::sleep(Duration::from_millis(1200));

            if let Some(curr) = read_cpu_sample() {
                if let Some(prev) = prev_sample {
                    let idle_delta = curr.idle - prev.idle;
                    let total_delta = curr.total - prev.total;
                    if total_delta > 0.0 {
                        cpu_pct = ((1.0 - (idle_delta / total_delta)) as f32 * 100.0).clamp(0.0, 100.0);
                    }
                }
                prev_sample = Some(curr);
            }

            let (ram_used, ram_total, ram_pct) = read_ram_stats();
            let tel = SystemTelemetry {
                cpu_model: cpu_model.clone(),
                cpu_usage_pct: cpu_pct,
                cpu_freq_ghz: read_cpu_freq_ghz(),
                cpu_temp_c: read_cpu_temp_c(),
                ram_used_gb: ram_used,
                ram_total_gb: ram_total,
                ram_usage_pct: ram_pct,
            };

            let mut snap = AppStateSnapshot {
                dmi: dmi_static.clone(),
                thermal: thermal::get_thermal_status().ok(),
                fans: fan::get_fan_status().ok(),
                gpu: gpu::get_gpu_telemetry().ok(),
                battery: battery::get_battery_details().ok(),
                platform: platform::get_platform_features(),
                gpu_mode: gpu_modes::get_gpu_mode_status(),
                oled: oled::load_oled_settings(),
                lighting: lighting::get_lighting_status().ok(),
                custom: custom_mode::get_custom_mode_config().ok(),
                sync_reason: legion_cli::dbus_client::get_sync_state().ok().map(|s| s.last_sync_reason),
                telemetry: tel,
                fmt: FormattedTelemetry::default(),
                digest: 0,
            };
            snap.refresh_formatted();

            // Wake the UI thread ONLY when displayed telemetry/state actually changed
            if snap.digest != last_digest {
                last_digest = snap.digest;
                if tx.send(snap).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        }
    });

    (rx, initial)
}

pub fn configure_system_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates = [
        "/usr/share/fonts/inter/InterVariable.ttf",
        "/usr/share/fonts/truetype/inter/InterVariable.ttf",
        "/usr/share/fonts/inter/Inter-Regular.ttf",
        "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ];

    for path in candidates {
        if let Ok(font_bytes) = fs::read(path) {
            fonts.font_data.insert(
                "system_ui".to_owned(),
                egui::FontData::from_owned(font_bytes),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "system_ui".to_owned());
            break;
        }
    }

    ctx.set_fonts(fonts);
}
