use eframe::egui::{self, RichText, Vec2};
use legion_cli::hardware::{
    custom_mode, gpu,
    gpu_modes::{self, GpuWorkingMode},
    thermal,
};

use crate::icons::{draw_icon_check, draw_icon_gpu, draw_icon_power, draw_icon_thermometer};
use crate::telemetry::AppStateSnapshot;
use crate::theme::CARD_RADIUS;
use crate::widgets::{
    glass_button, glass_card, glass_pill_badge, glass_section_header, glass_selectable_card,
    glass_slider_f32, glass_slider_i64, GlassBatch,
};

pub struct PowerSliders {
    pub pl1: i64,
    pub pl2: i64,
    pub pl3: i64,
    pub cpu_temp: i64,
    pub gpu_temp: i64,
    pub ac_offset: i64,
    pub gpu_pl: f32,
}

impl Default for PowerSliders {
    fn default() -> Self {
        Self {
            pl1: 70,
            pl2: 85,
            pl3: 102,
            cpu_temp: 100,
            gpu_temp: 87,
            ac_offset: 55,
            gpu_pl: 100.0,
        }
    }
}

impl PowerSliders {
    pub fn from_snapshot(state: &AppStateSnapshot) -> Self {
        let mut s = Self::default();
        if let Some(c) = &state.custom {
            for attr in &c.attributes {
                match attr.name.as_str() {
                    "ppt_pl1_spl" => s.pl1 = attr.current_value,
                    "ppt_pl2_sppt" => s.pl2 = attr.current_value,
                    "ppt_pl3_fppt" => s.pl3 = attr.current_value,
                    "cpu_temp" => s.cpu_temp = attr.current_value,
                    "gpu_temp" => s.gpu_temp = attr.current_value,
                    "gpu_nv_ac_offset" => s.ac_offset = attr.current_value,
                    _ => {}
                }
            }
        }
        if let Some(g) = &state.gpu {
            if g.power_limit_w > 0.0 {
                s.gpu_pl = g.power_limit_w;
            }
        }
        s
    }
}

pub fn render_power(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    state: &mut AppStateSnapshot,
    sliders: &mut PowerSliders,
    notify: &mut impl FnMut(String),
) {
    let t = batch.theme;

    // 1. GPU Working Mode & Hardware MUX
    glass_card(ui, batch, 20.0, CARD_RADIUS + 2.0, |ui, batch| {
        glass_section_header(
            ui,
            t,
            "GPU Working Mode & MUX Switch",
            "Hardware MUX routing, runtime power management, and active discrete processes",
            draw_icon_gpu,
        );
        ui.add_space(16.0);

        let current_mode = state.gpu_mode.active_mode;
        let mut switch_mode = None;

        ui.columns(4, |cols| {
            let modes = [
                (GpuWorkingMode::Hybrid, "Hybrid (Optimus)", "Dynamic iGPU & dGPU switching"),
                (GpuWorkingMode::DGpuOnly, "dGPU Mode", "MUX direct to discrete GPU"),
                (GpuWorkingMode::IGpuOnly, "Hybrid-iGPU", "dGPU suspended (D3cold) eco"),
                (GpuWorkingMode::HybridAuto, "Hybrid-Auto", "dGPU on AC, eco on battery"),
            ];
            for (idx, (mode, title, desc)) in modes.iter().enumerate() {
                let active = current_mode == *mode;
                if glass_selectable_card(
                    &mut cols[idx],
                    batch,
                    format!("lg_gpu_mode_{:?}", mode),
                    active,
                    14.0,
                    |ui, _batch| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(*title)
                                    .size(13.0)
                                    .strong()
                                    .color(if active { t.ink_primary } else { t.ink_secondary }),
                            );
                            if active {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let (cr, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                                    draw_icon_check(ui.painter(), cr.center(), 10.0, t.ink_primary);
                                });
                            }
                        });
                        ui.add_space(5.0);
                        ui.label(RichText::new(*desc).size(11.0).color(t.ink_muted));
                    },
                ) {
                    switch_mode = Some(*mode);
                }
            }
        });

        if let Some(target_mode) = switch_mode {
            match gpu_modes::set_gpu_working_mode(target_mode) {
                Ok(updated) => {
                    state.gpu_mode = updated.clone();
                    state.refresh_formatted();
                    notify(format!("Switched GPU Mode to {}", updated.active_mode));
                }
                Err(e) => notify(format!("Error: {}", e)),
            }
        }

        ui.add_space(14.0);

        ui.horizontal_wrapped(|ui| {
            let mux_txt = format!("MUX: {}", state.gpu_mode.mux_status);
            let pm_txt = format!("PCI PM: {}", state.gpu_mode.dgpu_power_state);
            let ac_txt = if state.gpu_mode.ac_connected {
                "Power: AC Connected"
            } else {
                "Power: Battery (DC)"
            };
            let ac_dot = if state.gpu_mode.ac_connected {
                Some(t.dot_ok)
            } else {
                Some(t.dot_warn)
            };
            glass_pill_badge(ui, batch, &mux_txt, None);
            ui.add_space(6.0);
            glass_pill_badge(ui, batch, &pm_txt, None);
            ui.add_space(6.0);
            glass_pill_badge(ui, batch, ac_txt, ac_dot);
        });

        ui.add_space(14.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("NVIDIA PowerMizer:").size(12.5).strong().color(t.ink_secondary));
            ui.add_space(8.0);
            let current_pm = state.gpu_mode.powermizer_mode.unwrap_or(0);
            for (lvl, label) in [(0, "Adaptive (0)"), (1, "Max Perf (1)"), (2, "Auto (2)")] {
                if glass_button(
                    ui,
                    batch,
                    format!("pm_btn_{}", lvl),
                    label,
                    108.0,
                    current_pm == lvl,
                    None,
                ) {
                    match gpu_modes::set_powermizer_mode(lvl) {
                        Ok(()) => {
                            state.gpu_mode.powermizer_mode = Some(lvl);
                            state.refresh_formatted();
                            notify(format!("PowerMizer set to: {}", label));
                        }
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
                ui.add_space(6.0);
            }
        });

        ui.add_space(14.0);
        ui.label(RichText::new("Active Discrete GPU Applications").size(13.0).strong().color(t.ink_primary));
        ui.add_space(6.0);

        glass_card(ui, batch, 12.0, CARD_RADIUS - 2.0, |ui, _batch| {
            if state.gpu_mode.running_processes.is_empty() {
                ui.label(
                    RichText::new("No active graphics or compute processes keeping the dGPU awake.")
                        .size(12.0)
                        .color(t.ink_muted),
                );
            } else {
                for p in &state.gpu_mode.running_processes {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("PID {}", p.pid)).size(11.5).color(t.ink_muted));
                        ui.add_space(8.0);
                        ui.label(RichText::new(&p.name).size(12.5).strong().color(t.ink_primary));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{} MiB", p.used_memory_mib))
                                    .size(12.0)
                                    .color(t.ink_secondary),
                            );
                        });
                    });
                    ui.add_space(3.0);
                }
            }
        });
    });

    ui.add_space(16.0);

    // 2. Custom Power Limits & Firmware Envelopes
    glass_card(ui, batch, 20.0, CARD_RADIUS + 2.0, |ui, batch| {
        glass_section_header(
            ui,
            t,
            "Custom Mode Hardware Envelopes",
            "CPU package limits and GPU TGP tiers synced with platform-profile firmware",
            draw_icon_power,
        );
        ui.add_space(16.0);

        let attr_range = |name: &str, d_min: i64, d_max: i64| -> std::ops::RangeInclusive<i64> {
            state
                .custom
                .as_ref()
                .and_then(|c| c.attributes.iter().find(|a| a.name == name))
                .and_then(|a| match (a.min_value, a.max_value) {
                    (Some(mn), Some(mx)) if mn < mx => Some(mn..=mx),
                    _ => None,
                })
                .unwrap_or(d_min..=d_max)
        };

        ui.columns(2, |cols| {
            // CPU Column
            glass_card(&mut cols[0], batch, 16.0, CARD_RADIUS, |ui, batch| {
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
                    draw_icon_thermometer(ui.painter(), ir, t.glyph_primary);
                    ui.label(RichText::new("CPU Package Limits").size(14.0).strong().color(t.ink_primary));
                });
                ui.add_space(12.0);
                glass_slider_i64(ui, batch, "sl_pl1", &mut sliders.pl1, attr_range("ppt_pl1_spl", 50, 85), "W", "PL1 Sustained Power Limit");
                ui.add_space(10.0);
                glass_slider_i64(ui, batch, "sl_pl2", &mut sliders.pl2, attr_range("ppt_pl2_sppt", 60, 130), "W", "PL2 Slow Package Tracking");
                ui.add_space(10.0);
                glass_slider_i64(ui, batch, "sl_pl3", &mut sliders.pl3, attr_range("ppt_pl3_fppt", 70, 150), "W", "PL3 Fast Peak Power");
                ui.add_space(10.0);
                glass_slider_i64(ui, batch, "sl_cput", &mut sliders.cpu_temp, attr_range("cpu_temp", 85, 100), "°C", "CPU Throttle Ceiling");
            });

            // GPU Column
            glass_card(&mut cols[1], batch, 16.0, CARD_RADIUS, |ui, batch| {
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
                    draw_icon_gpu(ui.painter(), ir, t.glyph_primary);
                    ui.label(RichText::new("GPU Thermal & TGP Limits").size(14.0).strong().color(t.ink_primary));
                });
                ui.add_space(12.0);

                let gpu_max = state.gpu.as_ref().map(|g| g.max_power_limit_w).filter(|v| *v > 0.0).unwrap_or(115.0);
                let gpu_min = state.gpu.as_ref().map(|g| g.min_power_limit_w).filter(|v| *v > 0.0).unwrap_or(5.0);
                let ctgp = state.gpu.as_ref().and_then(|g| g.nv_ctgp_w).unwrap_or(100);
                let ppab = state.gpu.as_ref().and_then(|g| g.nv_ppab_w).unwrap_or(15);
                let cpu_boost = state.gpu.as_ref().and_then(|g| g.nv_cpu_boost_w).unwrap_or(15);
                let enforced = state.gpu.as_ref().map(|g| g.power_limit_w).unwrap_or(0.0);
                let powerd_on = state.gpu.as_ref().map(|g| g.powerd_active).unwrap_or(false);

                glass_slider_f32(ui, batch, "sl_gpu_pl", &mut sliders.gpu_pl, gpu_min..=gpu_max, "W", "Target TGP (50/80/90/115W tiers)");
                ui.add_space(10.0);
                glass_slider_i64(ui, batch, "sl_acoff", &mut sliders.ac_offset, attr_range("gpu_nv_ac_offset", 10, 85), "W", "GPU AC Baseline Offset");
                ui.add_space(10.0);
                glass_slider_i64(ui, batch, "sl_gput", &mut sliders.gpu_temp, attr_range("gpu_temp", 75, 87), "°C", "GPU Throttle Ceiling");
                ui.add_space(12.0);

                ui.horizontal_wrapped(|ui| {
                    glass_pill_badge(ui, batch, &format!("Enforced {:.0} W", enforced), None);
                    ui.add_space(5.0);
                    glass_pill_badge(ui, batch, &format!("cTGP {} W (RO)", ctgp), None);
                    ui.add_space(5.0);
                    glass_pill_badge(ui, batch, &format!("PPAB {} W (RO)", ppab), None);
                    ui.add_space(5.0);
                    glass_pill_badge(ui, batch, &format!("CPU Boost {} W (RO)", cpu_boost), None);
                    ui.add_space(5.0);
                    glass_pill_badge(
                        ui,
                        batch,
                        if powerd_on { "nvidia-powerd active" } else { "nvidia-powerd INACTIVE (50W cap)" },
                        Some(if powerd_on { t.dot_ok } else { t.dot_err }),
                    );
                });
            });
        });

        ui.add_space(16.0);

        ui.horizontal_wrapped(|ui| {
            if glass_button(ui, batch, "pwr_apply", "Apply Custom Envelopes", 190.0, true, None) {
                let mut errs = Vec::new();
                let mut notes = Vec::new();
                if let Err(e) = custom_mode::ensure_custom_mode() {
                    errs.push(e.to_string());
                }
                for (attr, val) in [
                    ("ppt_pl1_spl", sliders.pl1),
                    ("ppt_pl2_sppt", sliders.pl2),
                    ("ppt_pl3_fppt", sliders.pl3),
                    ("cpu_temp", sliders.cpu_temp),
                ] {
                    if let Err(e) = custom_mode::set_firmware_attribute(attr, val) {
                        errs.push(format!("{}: {}", attr, e));
                    }
                }
                match gpu::set_gpu_tuning_settings(
                    Some(sliders.gpu_pl),
                    Some(sliders.gpu_temp),
                    Some(sliders.ac_offset),
                    None,
                    None,
                    None,
                ) {
                    Ok(msgs) => notes.extend(msgs),
                    Err(e) => errs.push(e.to_string()),
                }
                state.custom = custom_mode::get_custom_mode_config().ok();
                state.gpu = gpu::get_gpu_telemetry().ok();
                state.thermal = thermal::get_thermal_status().ok();
                state.refresh_formatted();
                if errs.is_empty() {
                    notify(notes.first().cloned().unwrap_or_else(|| "Custom envelopes applied to firmware.".into()));
                } else {
                    notify(format!("Error: {}", errs.join(" | ")));
                }
            }

            ui.add_space(8.0);
            if glass_button(ui, batch, "pwr_sync", "Sync Live Values", 145.0, false, None) {
                *sliders = PowerSliders::from_snapshot(state);
                notify("Synced sliders from live hardware values".into());
            }

            ui.add_space(8.0);
            if glass_button(ui, batch, "pwr_max", "Max 115W Boost", 145.0, false, None) {
                sliders.gpu_pl = state.gpu.as_ref().map(|g| g.max_power_limit_w).filter(|v| *v > 0.0).unwrap_or(115.0);
                sliders.ac_offset = 85;
                match gpu::set_gpu_tuning_settings(Some(sliders.gpu_pl), None, Some(85), None, None, None) {
                    Ok(msgs) => {
                        state.gpu = gpu::get_gpu_telemetry().ok();
                        state.thermal = thermal::get_thermal_status().ok();
                        state.refresh_formatted();
                        notify(msgs.join(" · "));
                    }
                    Err(e) => notify(format!("Error: {}", e)),
                }
            }

            ui.add_space(8.0);
            if glass_button(ui, batch, "pwr_reapply", "Re-apply Saved", 140.0, false, None) {
                match legion_cli::dbus_client::reapply_saved() {
                    Ok(msg) => {
                        state.thermal = thermal::get_thermal_status().ok();
                        state.gpu = gpu::get_gpu_telemetry().ok();
                        state.custom = custom_mode::get_custom_mode_config().ok();
                        state.refresh_formatted();
                        notify(msg);
                    }
                    Err(e) => notify(format!("Error: {}", e)),
                }
            }
        });
    });
}
