use eframe::egui::{self, Pos2, RichText, Vec2};
use legion_cli::hardware::{
    battery,
    gpu_modes::{self, GpuWorkingMode},
    platform, thermal,
};

use crate::icons::*;
use crate::telemetry::AppStateSnapshot;
use crate::theme::CARD_RADIUS;
use crate::widgets::{
    glass_card, glass_ring_gauge, glass_selectable_card, glass_switch, GlassBatch,
};

pub fn render_dashboard(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    state: &mut AppStateSnapshot,
    notify: &mut impl FnMut(String),
) {
    let t = batch.theme;

    // 1. Hero Card (Untinted Crystal + Layered Emblem)
    glass_card(ui, batch, 22.0, CARD_RADIUS + 4.0, |ui, batch| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("LEGION HARDWARE CONTROL")
                        .size(11.0)
                        .strong()
                        .color(t.ink_muted),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Legion Space")
                        .size(26.0)
                        .strong()
                        .color(t.ink_primary),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&state.fmt.hero_subtitle)
                        .size(13.0)
                        .color(t.ink_secondary),
                );
                ui.add_space(14.0);

                ui.horizontal_wrapped(|ui| {
                    let cpu_t = state.telemetry.cpu_temp_c;
                    let cpu_dot = if cpu_t > 85 {
                        t.dot_err
                    } else if cpu_t > 70 {
                        t.dot_warn
                    } else {
                        t.dot_ok
                    };
                    let badges = [
                        (state.fmt.cpu_temp_badge.as_str(), Some(cpu_dot)),
                        (state.fmt.gpu_temp_badge.as_str(), None),
                        (state.fmt.fan_rpm_badge.as_str(), None),
                        (state.fmt.batt_pct_badge.as_str(), Some(t.dot_ok)),
                    ];
                    for (txt, dot) in badges {
                        crate::widgets::glass_pill_badge(ui, batch, txt, dot);
                        ui.add_space(6.0);
                    }
                });
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (emblem_rect, _) = ui.allocate_exact_size(Vec2::splat(78.0), egui::Sense::hover());
                draw_glass_emblem(ui.painter(), emblem_rect.center(), 36.0, t.is_dark_f > 0.5);
            });
        });
    });

    ui.add_space(16.0);

    // 2. Thermal Power Profile
    glass_card(ui, batch, 18.0, CARD_RADIUS, |ui, batch| {
        ui.label(RichText::new("Thermal Power Profile").size(16.0).strong().color(t.ink_primary));
        ui.label(
            RichText::new("Synced with ACPI platform profile and power button LED")
                .size(12.0)
                .color(t.ink_muted),
        );
        ui.add_space(12.0);

        let current_mode = state
            .thermal
            .as_ref()
            .map(|th| th.active_mode.as_str())
            .unwrap_or("balanced");
        let mut switch_to_profile = None;

        ui.columns(5, |cols| {
            let profiles = [
                ("quiet", "Quiet", "50W · Silent", t.dot_quiet, 1),
                ("balanced", "Balanced", "80W · Adaptive", t.dot_balanced, 2),
                ("performance", "Performance", "90W · Turbo", t.dot_perf, 3),
                ("max-power", "Extreme", "100+15W · Max", t.dot_perf, 3),
                ("custom", "Custom", "100+15W · Tune", t.dot_custom, 4),
            ];

            for (idx, (id, title, desc, dot, icon_kind)) in profiles.iter().enumerate() {
                let is_active = current_mode == *id;
                let clicked = glass_selectable_card(
                    &mut cols[idx],
                    batch,
                    format!("lg_prof_{}", id),
                    is_active,
                    12.0,
                    |ui, _batch| {
                        ui.horizontal(|ui| {
                            let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(17.0), egui::Sense::hover());
                            let p = ui.painter();
                            match icon_kind {
                                1 => draw_icon_leaf(p, icon_rect, t.glyph_primary),
                                2 => draw_icon_gauge(p, icon_rect, t.glyph_primary),
                                3 => draw_icon_flame(p, icon_rect, t.glyph_primary),
                                _ => draw_icon_sliders(p, icon_rect, t.glyph_primary),
                            }
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(*title)
                                    .size(13.0)
                                    .strong()
                                    .color(if is_active { t.ink_primary } else { t.ink_secondary }),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let (dr, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                                if is_active {
                                    ui.painter().circle_filled(dr.center(), 3.0, *dot);
                                } else {
                                    ui.painter().circle_stroke(
                                        dr.center(),
                                        2.5,
                                        egui::Stroke::new(1.0_f32, t.ink_muted),
                                    );
                                }
                            });
                        });
                        ui.add_space(5.0);
                        ui.label(RichText::new(*desc).size(11.0).color(t.ink_muted));
                    },
                );
                if clicked {
                    switch_to_profile = Some(*id);
                }
            }
        });

        if let Some(target_profile) = switch_to_profile {
            match thermal::set_thermal_profile(target_profile) {
                Ok(updated) => {
                    notify(format!("Switched thermal profile to {}", updated.active_mode));
                    state.thermal = Some(updated);
                    state.refresh_formatted();
                }
                Err(e) => notify(format!("Error: {}", e)),
            }
        }
    });

    ui.add_space(16.0);

    // 3. Live Hardware Telemetry Ring Gauges
    ui.columns(3, |cols| {
        // CPU
        glass_card(&mut cols[0], batch, 18.0, CARD_RADIUS, |ui, _batch| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
                draw_icon_thermometer(ui.painter(), ir, t.glyph_primary);
                ui.label(RichText::new("CPU").size(13.5).strong().color(t.ink_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(&state.fmt.cpu_freq_str).size(12.0).color(t.ink_secondary));
                });
            });
            ui.add_space(10.0);
            ui.vertical_centered(|ui| {
                glass_ring_gauge(
                    ui,
                    t,
                    (state.telemetry.cpu_usage_pct / 100.0).clamp(0.0, 1.0),
                    &state.fmt.cpu_usage_str,
                    "LOAD",
                    42.0,
                );
            });
            ui.add_space(8.0);
            kv_row(ui, t, "Package Temp", &state.fmt.cpu_temp_str);
            kv_row(ui, t, "Fan 1 (CPU)", &state.fmt.fan1_rpm_str);
        });

        // RAM
        glass_card(&mut cols[1], batch, 18.0, CARD_RADIUS, |ui, _batch| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
                draw_icon_ram(ui.painter(), ir, t.glyph_primary);
                ui.label(RichText::new("Memory").size(13.5).strong().color(t.ink_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new("DDR5").size(12.0).color(t.ink_secondary));
                });
            });
            ui.add_space(10.0);
            ui.vertical_centered(|ui| {
                glass_ring_gauge(
                    ui,
                    t,
                    (state.telemetry.ram_usage_pct / 100.0).clamp(0.0, 1.0),
                    &state.fmt.ram_usage_str,
                    "USED",
                    42.0,
                );
            });
            ui.add_space(8.0);
            kv_row(ui, t, "In Use", &state.fmt.ram_used_str);
            kv_row(ui, t, "Total RAM", &state.fmt.ram_total_str);
        });

        // GPU
        glass_card(&mut cols[2], batch, 18.0, CARD_RADIUS, |ui, _batch| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
                draw_icon_gpu(ui.painter(), ir, t.glyph_primary);
                ui.label(RichText::new(&state.fmt.gpu_label).size(13.5).strong().color(t.ink_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(&state.fmt.gpu_power_str).size(12.0).color(t.ink_secondary));
                });
            });
            ui.add_space(10.0);
            let temp = state.gpu.as_ref().map(|g| g.current_temp_c).unwrap_or(0);
            ui.vertical_centered(|ui| {
                glass_ring_gauge(
                    ui,
                    t,
                    (temp as f32 / 100.0).clamp(0.0, 1.0),
                    &state.fmt.gpu_temp_str,
                    "TEMP",
                    42.0,
                );
            });
            ui.add_space(8.0);
            kv_row(ui, t, "Graphics Clock", &state.fmt.gpu_clock_str);
            kv_row(ui, t, "Fan 2 (GPU)", &state.fmt.fan2_rpm_str);
        });
    });

    ui.add_space(16.0);

    // 4. GPU Working Mode Quick Selector
    glass_card(ui, batch, 18.0, CARD_RADIUS, |ui, batch| {
        ui.horizontal(|ui| {
            let (ir, _) = ui.allocate_exact_size(Vec2::splat(19.0), egui::Sense::hover());
            draw_icon_gpu(ui.painter(), ir, t.glyph_primary);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.label(RichText::new("GPU Working Mode").size(15.5).strong().color(t.ink_primary));
                ui.label(
                    RichText::new("Optimus switching, hardware MUX direct, or eco iGPU")
                        .size(11.5)
                        .color(t.ink_muted),
                );
            });
        });
        ui.add_space(12.0);

        let cur = state.gpu_mode.active_mode;
        let mut switch_gpu = None;

        ui.columns(4, |cols| {
            let g_modes = [
                (GpuWorkingMode::Hybrid, "Hybrid (Optimus)", "Dynamic switching"),
                (GpuWorkingMode::DGpuOnly, "dGPU Mode", "MUX direct"),
                (GpuWorkingMode::IGpuOnly, "Hybrid-iGPU", "Eco battery saver"),
                (GpuWorkingMode::HybridAuto, "Hybrid-Auto", "AC/DC dynamic"),
            ];
            for (idx, (m, title, desc)) in g_modes.iter().enumerate() {
                let active = cur == *m;
                if glass_selectable_card(
                    &mut cols[idx],
                    batch,
                    format!("lg_dash_gpu_{:?}", m),
                    active,
                    12.0,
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
                        ui.add_space(4.0);
                        ui.label(RichText::new(*desc).size(11.0).color(t.ink_muted));
                    },
                ) {
                    switch_gpu = Some(*m);
                }
            }
        });

        if let Some(target) = switch_gpu {
            match gpu_modes::set_gpu_working_mode(target) {
                Ok(updated) => {
                    state.gpu_mode = updated.clone();
                    state.refresh_formatted();
                    notify(format!("Switched GPU Mode to {}", updated.active_mode));
                }
                Err(e) => notify(format!("Error: {}", e)),
            }
        }
    });

    ui.add_space(16.0);

    // 5. Quick Hardware Switches
    glass_card(ui, batch, 18.0, CARD_RADIUS, |ui, batch| {
        ui.label(RichText::new("Quick Hardware Switches").size(15.5).strong().color(t.ink_primary));
        ui.label(
            RichText::new("Conservation, rapid charge, sleep USB, Fn-lock, and camera e-shutter")
                .size(11.5)
                .color(t.ink_muted),
        );
        ui.add_space(12.0);

        ui.columns(5, |cols| {
            // Conservation
            glass_card(&mut cols[0], batch, 12.0, CARD_RADIUS - 2.0, |ui, batch| {
                quick_switch_header(ui, t, "Conservation", "80% Cap", None, |p, r, c| draw_icon_battery(p, r, c, 80.0));
                ui.add_space(8.0);
                let mut cons = state.battery.as_ref().map(|b| b.conservation_mode).unwrap_or(false);
                if glass_switch(ui, batch, "dash_sw_cons", &mut cons) {
                    match battery::set_conservation_mode(cons) {
                        Ok(updated) => {
                            state.battery = Some(updated);
                            state.refresh_formatted();
                            notify(format!("Conservation: {}", if cons { "Enabled (80%)" } else { "Disabled" }));
                        }
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
            });

            // Rapid Charge
            glass_card(&mut cols[1], batch, 12.0, CARD_RADIUS - 2.0, |ui, batch| {
                quick_switch_header(ui, t, "Rapid Charge", "Fast 0-70%", None, draw_icon_power);
                ui.add_space(8.0);
                let mut rapid = state.platform.rapid_charge.unwrap_or(false);
                if glass_switch(ui, batch, "dash_sw_rapid", &mut rapid) {
                    match platform::set_rapid_charge(rapid) {
                        Ok(actual) => {
                            state.platform.rapid_charge = Some(actual);
                            state.battery = battery::get_battery_details().ok();
                            state.refresh_formatted();
                            notify(format!("Rapid Charge: {}", if actual { "Enabled (Fast)" } else { "Disabled (Standard)" }));
                        }
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
            });

            // Sleep USB
            glass_card(&mut cols[2], batch, 12.0, CARD_RADIUS - 2.0, |ui, batch| {
                quick_switch_header(ui, t, "Sleep USB", "Charge Port", None, draw_icon_power);
                ui.add_space(8.0);
                let mut usb = state.battery.as_ref().and_then(|b| b.usb_charging).unwrap_or(false);
                if glass_switch(ui, batch, "dash_sw_usb", &mut usb) {
                    match battery::set_usb_charging(usb) {
                        Ok(updated) => {
                            state.battery = Some(updated);
                            state.refresh_formatted();
                            notify(format!("Always-On USB: {}", if usb { "Enabled" } else { "Disabled" }));
                        }
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
            });

            // Fn-Lock
            glass_card(&mut cols[3], batch, 12.0, CARD_RADIUS - 2.0, |ui, batch| {
                quick_switch_header(ui, t, "Fn-Lock", "F1-F12 Keys", None, draw_icon_keyboard);
                ui.add_space(8.0);
                let mut fn_l = state.platform.fn_lock.unwrap_or(false);
                if glass_switch(ui, batch, "dash_sw_fn", &mut fn_l) {
                    match platform::set_fn_lock(fn_l) {
                        Ok(actual) => {
                            state.platform.fn_lock = Some(actual);
                            state.refresh_formatted();
                            notify(format!("Fn-Lock: {}", if actual { "Enabled" } else { "Disabled" }));
                        }
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
            });

            // E-Shutter
            let cam_on = state.platform.camera_power.unwrap_or(false);
            let cam_dot = Some(if cam_on { t.dot_ok } else { t.dot_err });
            glass_card(&mut cols[4], batch, 12.0, CARD_RADIUS - 2.0, |ui, batch| {
                quick_switch_header(
                    ui,
                    t,
                    "E-Shutter",
                    if cam_on { "Open" } else { "Killed" },
                    cam_dot,
                    |p, r, c| draw_icon_camera(p, r, c, cam_on),
                );
                ui.add_space(8.0);
                let mut cam_state = cam_on;
                if glass_switch(ui, batch, "dash_sw_cam", &mut cam_state) {
                    match platform::set_camera_power(cam_state) {
                        Ok(actual) => {
                            state.platform.camera_power = Some(actual);
                            state.refresh_formatted();
                            notify(format!("Camera power: {}", if actual { "Enabled" } else { "Killed" }));
                        }
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
            });
        });
    });
}

fn kv_row(ui: &mut egui::Ui, t: crate::theme::GlassTheme, k: &str, v: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(k).size(11.5).color(t.ink_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(v).size(12.0).strong().color(t.ink_secondary));
        });
    });
}

fn quick_switch_header(
    ui: &mut egui::Ui,
    t: crate::theme::GlassTheme,
    title: &str,
    sub: &str,
    dot: Option<egui::Color32>,
    draw_icon: impl FnOnce(&egui::Painter, egui::Rect, egui::Color32),
) {
    ui.horizontal(|ui| {
        let (ir, _) = ui.allocate_exact_size(Vec2::splat(17.0), egui::Sense::hover());
        draw_icon(ui.painter(), ir, t.glyph_primary);
        if let Some(dcol) = dot {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (dr, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                ui.painter().circle_filled(Pos2::new(dr.center().x, dr.center().y), 2.8, dcol);
            });
        }
    });
    ui.add_space(4.0);
    ui.label(RichText::new(title).size(12.5).strong().color(t.ink_primary));
    ui.label(RichText::new(sub).size(10.5).color(t.ink_muted));
}
