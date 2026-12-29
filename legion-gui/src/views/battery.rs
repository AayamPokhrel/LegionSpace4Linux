use eframe::egui::{self, RichText};
use legion_cli::hardware::{battery, platform};

use crate::icons::draw_icon_battery;
use crate::telemetry::AppStateSnapshot;
use crate::theme::CARD_RADIUS;
use crate::widgets::{
    glass_card, glass_progress_bar, glass_ring_gauge, glass_section_header, glass_switch,
    GlassBatch,
};

pub fn render_battery(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    state: &mut AppStateSnapshot,
    notify: &mut impl FnMut(String),
) {
    let t = batch.theme;

    glass_card(ui, batch, 20.0, CARD_RADIUS + 2.0, |ui, batch| {
        glass_section_header(
            ui,
            t,
            "Battery Care & Hardware Privacy",
            "Conservation threshold, rapid charge, USB charging, Fn-lock, and camera e-shutter",
            |p, r, c| draw_icon_battery(p, r, c, 85.0),
        );
        ui.add_space(16.0);

        if let Some(b) = state.battery.clone() {
            ui.columns(2, |cols| {
                glass_card(&mut cols[0], batch, 18.0, CARD_RADIUS, |ui, batch| {
                    ui.label(RichText::new("Battery Health & Delivery").size(14.0).strong().color(t.ink_primary));
                    ui.add_space(12.0);

                    let cap_ratio = (b.capacity_percent as f32 / 100.0).clamp(0.0, 1.0);
                    ui.vertical_centered(|ui| {
                        glass_ring_gauge(ui, t, cap_ratio, &state.fmt.batt_pct_str, &b.status, 48.0);
                    });

                    ui.add_space(12.0);
                    glass_progress_bar(ui, batch, cap_ratio, 7.0);
                    ui.add_space(14.0);

                    ui.label(RichText::new(&state.fmt.batt_health_str).size(13.0).strong().color(t.ink_primary));
                    ui.label(RichText::new(&state.fmt.batt_wh_str).size(11.5).color(t.ink_muted));
                    ui.add_space(6.0);
                    ui.label(RichText::new(&state.fmt.batt_cycle_str).size(12.0).color(t.ink_secondary));
                    ui.label(RichText::new(&state.fmt.batt_power_str).size(12.0).color(t.ink_secondary));
                });

                glass_card(&mut cols[1], batch, 18.0, CARD_RADIUS, |ui, batch| {
                    ui.label(RichText::new("Hardware Switches").size(14.0).strong().color(t.ink_primary));
                    ui.add_space(14.0);

                    // Conservation
                    let mut cons = b.conservation_mode;
                    if switch_row(ui, batch, "batt_sw_cons", "Battery Conservation (80%)", "Prolongs longevity while plugged in", &mut cons) {
                        match battery::set_conservation_mode(cons) {
                            Ok(updated) => {
                                state.battery = Some(updated);
                                state.refresh_formatted();
                                notify(format!("Conservation: {}", if cons { "Enabled (80%)" } else { "Disabled" }));
                            }
                            Err(e) => notify(format!("Error: {}", e)),
                        }
                    }

                    ui.add_space(14.0);

                    // Rapid Charge
                    let mut rapid = state.platform.rapid_charge.unwrap_or(false);
                    if switch_row(ui, batch, "batt_sw_rapid", "Rapid Charge Mode", "Fast 0–70% charge (clears Conservation)", &mut rapid) {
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

                    ui.add_space(14.0);

                    // Always-On USB
                    let mut usb = b.usb_charging.unwrap_or(false);
                    if switch_row(ui, batch, "batt_sw_usb", "Always-On USB Charging", "Charge peripherals while suspended", &mut usb) {
                        match battery::set_usb_charging(usb) {
                            Ok(updated) => {
                                state.battery = Some(updated);
                                state.refresh_formatted();
                                notify(format!("Always-On USB: {}", if usb { "Enabled" } else { "Disabled" }));
                            }
                            Err(e) => notify(format!("Error: {}", e)),
                        }
                    }

                    ui.add_space(14.0);

                    // Fn-Lock
                    let mut fn_l = state.platform.fn_lock.unwrap_or(false);
                    if switch_row(ui, batch, "batt_sw_fn", "Fn-Lock Key Mode", "F1–F12 direct vs Lenovo hotkeys", &mut fn_l) {
                        match platform::set_fn_lock(fn_l) {
                            Ok(actual) => {
                                state.platform.fn_lock = Some(actual);
                                state.refresh_formatted();
                                notify(format!("Fn-Lock: {}", if actual { "Enabled (F1-F12 direct)" } else { "Disabled (Hotkeys direct)" }));
                            }
                            Err(e) => notify(format!("Error: {}", e)),
                        }
                    }

                    ui.add_space(14.0);

                    // Camera E-Shutter
                    let cam_on = state.platform.camera_power.unwrap_or(false);
                    let mut cam = cam_on;
                    let cam_sub = if cam_on { "Camera Active (Open)" } else { "Hardware Shutter Killed" };
                    if switch_row(ui, batch, "batt_sw_cam", "Camera Hardware E-Shutter", cam_sub, &mut cam) {
                        match platform::set_camera_power(cam) {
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
        } else {
            ui.label(RichText::new("Battery telemetry unavailable.").size(13.0).color(t.ink_muted));
        }
    });
}

fn switch_row(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    id_salt: &str,
    title: &str,
    subtitle: &str,
    value: &mut bool,
) -> bool {
    let t = batch.theme;
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title).size(13.0).strong().color(t.ink_primary));
            ui.label(RichText::new(subtitle).size(11.0).color(t.ink_muted));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            changed = glass_switch(ui, batch, id_salt, value);
        });
    });
    changed
}
