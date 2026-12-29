use eframe::egui::{self, RichText};
use legion_cli::hardware::oled;

use crate::icons::draw_icon_display;
use crate::telemetry::AppStateSnapshot;
use crate::theme::CARD_RADIUS;
use crate::widgets::{
    glass_button, glass_card, glass_pill_badge, glass_progress_bar, glass_section_header,
    glass_switch, GlassBatch,
};

pub fn render_oled(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    state: &mut AppStateSnapshot,
    notify: &mut impl FnMut(String),
) {
    let t = batch.theme;
    let oled_cfg = state.oled.clone();
    let mut updated_oled = None;

    glass_card(ui, batch, 20.0, CARD_RADIUS + 2.0, |ui, batch| {
        glass_section_header(
            ui,
            t,
            "Display & OLED Care",
            "Anti-burn preferences, GNOME dark theme sync, overdrive, and clean-cycle timer",
            draw_icon_display,
        );
        ui.add_space(16.0);

        ui.columns(2, |cols| {
            // Left: OLED Anti-Burn
            glass_card(&mut cols[0], batch, 18.0, CARD_RADIUS, |ui, batch| {
                ui.label(RichText::new("OLED Burn-in Prevention").size(14.0).strong().color(t.ink_primary));
                ui.add_space(14.0);

                let mut master = oled_cfg.master_oled_protection;
                if switch_row(ui, batch, "oled_master", "Master OLED Protection", "Tracks global anti-burn profile preference", &mut master) {
                    match oled::update_oled_settings(Some(master), None, None, None, None, None) {
                        Ok(cfg) => {
                            updated_oled = Some(cfg);
                            notify(format!("Master OLED Protection: {}", if master { "Enabled" } else { "Disabled" }));
                        }
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
                ui.add_space(14.0);

                let mut shift = oled_cfg.pixel_shift_enabled;
                if switch_row(ui, batch, "oled_shift", "Pixel Shift (Auto Shift)", "Saved preference for sub-pixel wear mitigation", &mut shift) {
                    match oled::update_oled_settings(None, Some(shift), None, None, None, None) {
                        Ok(cfg) => {
                            updated_oled = Some(cfg);
                            notify(format!("Pixel Shift: {}", if shift { "Enabled" } else { "Disabled" }));
                        }
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
                ui.add_space(14.0);

                let mut dim = oled_cfg.taskbar_dimming_enabled;
                if switch_row(ui, batch, "oled_dim", "Static Taskbar Dimming", "Saved preference for persistent UI bars", &mut dim) {
                    match oled::update_oled_settings(None, None, Some(dim), None, None, None) {
                        Ok(cfg) => {
                            updated_oled = Some(cfg);
                            notify(format!("Taskbar Dimming: {}", if dim { "Enabled" } else { "Disabled" }));
                        }
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
                ui.add_space(14.0);

                let mut dark = oled_cfg.default_dark_mode;
                if switch_row(ui, batch, "oled_dark", "Default Dark Mode (GNOME)", "Applies desktop color-scheme via gsettings", &mut dark) {
                    match oled::update_oled_settings(None, None, None, Some(dark), None, None) {
                        Ok(cfg) => {
                            updated_oled = Some(cfg);
                            notify(format!("Default Dark Mode: {}", if dark { "Enabled" } else { "Disabled" }));
                        }
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
            });

            // Right: Display Dynamics
            glass_card(&mut cols[1], batch, 18.0, CARD_RADIUS, |ui, batch| {
                ui.label(RichText::new("Panel Response & Dynamics").size(14.0).strong().color(t.ink_primary));
                ui.add_space(14.0);

                let mut od = oled_cfg.lcd_overdrive_enabled;
                if switch_row(ui, batch, "oled_od", "LCD Panel OverDrive (OD)", "Saved overdrive profile preference", &mut od) {
                    match oled::update_oled_settings(None, None, None, None, Some(od), None) {
                        Ok(cfg) => {
                            updated_oled = Some(cfg);
                            notify(format!("LCD OverDrive: {}", if od { "Enabled" } else { "Disabled" }));
                        }
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
                ui.add_space(14.0);

                let mut arr = oled_cfg.adaptive_refresh_rate;
                if switch_row(ui, batch, "oled_arr", "Adaptive Refresh Rate (Fn+R)", "Saved 60 Hz battery <-> high-Hz AC preference", &mut arr) {
                    match oled::update_oled_settings(None, None, None, None, None, Some(arr)) {
                        Ok(cfg) => {
                            updated_oled = Some(cfg);
                            notify(format!("Adaptive Refresh Rate: {}", if arr { "Enabled" } else { "Disabled" }));
                        }
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
                ui.add_space(16.0);

                glass_card(ui, batch, 12.0, CARD_RADIUS - 4.0, |ui, _batch| {
                    ui.label(
                        RichText::new("Note: GNOME Dark Mode updates the live desktop immediately. Other OLED/panel toggles store local Legion Space preferences until a vendor kernel node is exposed.")
                            .size(11.0)
                            .color(t.ink_muted),
                    );
                });
            });
        });

        ui.add_space(16.0);

        // 4-Hour Panel Clean Cycle Tracker
        glass_card(ui, batch, 18.0, CARD_RADIUS, |ui, batch| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("4-Hour Clean Cycle Tracker").size(15.0).strong().color(t.ink_primary));
                    ui.label(
                        RichText::new("Reminder timer tracking active display on-time between manual cleans")
                            .size(12.0)
                            .color(t.ink_muted),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let due = oled_cfg.clean_reminder_due;
                    glass_pill_badge(
                        ui,
                        batch,
                        if due { "REMINDER DUE" } else { "OPTIMAL" },
                        Some(if due { t.dot_err } else { t.dot_ok }),
                    );
                });
            });

            ui.add_space(12.0);
            let hours_elapsed = oled_cfg.screen_on_seconds as f32 / 3600.0;
            let progress = (oled_cfg.screen_on_seconds as f32 / 14400.0).clamp(0.0, 1.0);
            ui.label(
                RichText::new(format!("Tracked On-Time: {:.1} hrs / 4.0 hrs", hours_elapsed))
                    .size(12.5)
                    .strong()
                    .color(t.ink_primary),
            );
            ui.add_space(6.0);
            glass_progress_bar(ui, batch, progress, 8.0);
            ui.add_space(14.0);

            if glass_button(ui, batch, "oled_reset_timer", "Reset 4-Hour Clean Timer", 200.0, true, None) {
                match oled::reset_pixel_clean_timer() {
                    Ok(cfg) => {
                        updated_oled = Some(cfg);
                        notify("Clean-cycle reminder timer reset.".into());
                    }
                    Err(e) => notify(format!("Error: {}", e)),
                }
            }
        });
    });

    if let Some(new_cfg) = updated_oled {
        state.oled = new_cfg;
        state.refresh_formatted();
    }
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
