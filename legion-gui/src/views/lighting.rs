use eframe::egui::{self, Color32, RichText};
use legion_cli::hardware::lighting::{self, LightingEffect, RgbColor};

use crate::icons::draw_icon_keyboard;
use crate::telemetry::AppStateSnapshot;
use crate::theme::CARD_RADIUS;
use crate::widgets::{
    glass_button, glass_card, glass_section_header, glass_selectable_card, glass_slider_u8,
    GlassBatch,
};

pub struct LightingState {
    pub zone_target: u8,
    pub rgb_color: [u8; 3],
    pub brightness: u8,
    pub acpi_backlight: u8,
    pub effect: LightingEffect,
    pub speed: u8,
}

impl Default for LightingState {
    fn default() -> Self {
        Self {
            zone_target: 0,
            rgb_color: [0, 211, 254], // Physical keyboard LED default swatch only
            brightness: 3,
            acpi_backlight: 0,
            effect: LightingEffect::Static,
            speed: 2,
        }
    }
}

impl LightingState {
    pub fn from_snapshot(state: &AppStateSnapshot) -> Self {
        let mut s = Self::default();
        if let Some(l) = &state.lighting {
            if let Some(lvl) = l.acpi_backlight_level {
                s.acpi_backlight = lvl.min(2) as u8;
            }
        }
        s
    }
}

pub fn render_lighting(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    app_state: &mut AppStateSnapshot,
    state: &mut LightingState,
    notify: &mut impl FnMut(String),
) {
    let t = batch.theme;

    glass_card(ui, batch, 20.0, CARD_RADIUS + 2.0, |ui, batch| {
        glass_section_header(
            ui,
            t,
            "4-Zone RGB Keyboard Lighting",
            "ITE 8258 USB HID (048d:c195) 0xCC lighting protocol via legiond",
            draw_icon_keyboard,
        );
        ui.add_space(16.0);

        // Presets (strictly untinted glass buttons; hardware LED color isolated to tiny 6px dot)
        ui.horizontal_wrapped(|ui| {
            let presets = [
                ("legion-blue", "Legion Blue", Some(Color32::from_rgb(0, 211, 254))),
                ("cyberpunk", "Cyberpunk", Some(Color32::from_rgb(255, 0, 127))),
                ("crimson", "Crimson", Some(Color32::from_rgb(255, 42, 42))),
                ("spectrum", "Spectrum Wave", None),
                ("stealth", "Stealth (Off)", Some(t.ink_muted)),
            ];
            for (id, name, swatch_dot) in presets {
                if glass_button(ui, batch, format!("rgb_pre_{}", id), name, 120.0, false, swatch_dot) {
                    match lighting::apply_preset(id) {
                        Ok(()) => notify(format!("Applied RGB preset: {}", name)),
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
                ui.add_space(6.0);
            }
        });

        ui.add_space(18.0);

        // 4-Zone Visual Layout (Selectable untinted glass cards)
        ui.label(RichText::new("Zone Layout").size(13.5).strong().color(t.ink_primary));
        ui.add_space(8.0);
        ui.columns(4, |cols| {
            let labels = [
                ("Zone 1", "WASD / Left"),
                ("Zone 2", "Center-Left"),
                ("Zone 3", "Center-Right"),
                ("Zone 4", "Numpad / Right"),
            ];
            for (i, (zn, desc)) in labels.iter().enumerate() {
                let z = i as u8 + 1;
                let selected = state.zone_target == z || state.zone_target == 0;
                if glass_selectable_card(&mut cols[i], batch, format!("rgb_zcard_{}", z), selected, 12.0, |ui, _batch| {
                    ui.label(RichText::new(*zn).size(13.0).strong().color(t.ink_primary));
                    ui.label(RichText::new(*desc).size(11.0).color(t.ink_muted));
                }) {
                    state.zone_target = z;
                }
            }
        });

        ui.add_space(16.0);

        // Target Zone Pills
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Target:").size(12.5).strong().color(t.ink_secondary));
            ui.add_space(6.0);
            for (z, label) in [(0, "All Zones"), (1, "Zone 1"), (2, "Zone 2"), (3, "Zone 3"), (4, "Zone 4")] {
                if glass_button(ui, batch, format!("rgb_zpill_{}", z), label, 80.0, state.zone_target == z, None) {
                    state.zone_target = z;
                }
                ui.add_space(5.0);
            }
        });

        ui.add_space(12.0);

        // Effect Mode Pills
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Effect:").size(12.5).strong().color(t.ink_secondary));
            ui.add_space(6.0);
            for (eff, label) in [
                (LightingEffect::Static, "Static"),
                (LightingEffect::Breath, "Breath"),
                (LightingEffect::Wave, "Wave"),
                (LightingEffect::Off, "Off"),
            ] {
                if glass_button(ui, batch, format!("rgb_eff_{}", label), label, 78.0, state.effect == eff, None) {
                    state.effect = eff;
                }
                ui.add_space(5.0);
            }
        });

        ui.add_space(16.0);

        // Hardware LED Color Swatch (isolated per liquid-glass-icons rules) + Apply
        ui.horizontal(|ui| {
            ui.label(RichText::new("LED Color:").size(12.5).strong().color(t.ink_secondary));
            ui.color_edit_button_srgb(&mut state.rgb_color);
            ui.add_space(12.0);
            if glass_button(ui, batch, "rgb_apply", "Apply RGB Lighting", 165.0, true, None) {
                let color = RgbColor::new(state.rgb_color[0], state.rgb_color[1], state.rgb_color[2]);
                let res = if state.zone_target == 0 {
                    lighting::set_all_zones(state.effect, state.speed, state.brightness, color)
                } else {
                    lighting::set_zone_color(state.zone_target, state.effect, state.speed, state.brightness, color)
                        .and_then(|()| lighting::commit_rgb_profile(1, state.brightness))
                };
                match res {
                    Ok(()) => notify("RGB lighting applied to keyboard".into()),
                    Err(e) => notify(format!("Error: {}", e)),
                }
            }
        });

        ui.add_space(16.0);
        glass_slider_u8(ui, batch, "rgb_speed", &mut state.speed, 1..=4, "/ 4", "RGB Effect Speed");
        ui.add_space(12.0);
        glass_slider_u8(ui, batch, "rgb_bright", &mut state.brightness, 0..=3, "/ 3", "4-Zone RGB Brightness");

        ui.add_space(16.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("ACPI White Backlight:").size(12.5).strong().color(t.ink_secondary));
            ui.add_space(6.0);
            let cur = app_state
                .lighting
                .as_ref()
                .and_then(|l| l.acpi_backlight_level)
                .unwrap_or(state.acpi_backlight as u32);
            for (lvl, label) in [(0u32, "Off (0)"), (1, "Low (1)"), (2, "High (2)")] {
                if glass_button(ui, batch, format!("rgb_acpi_{}", lvl), label, 78.0, cur == lvl, None) {
                    match lighting::set_acpi_backlight(lvl) {
                        Ok(()) => {
                            state.acpi_backlight = lvl as u8;
                            app_state.lighting = lighting::get_lighting_status().ok();
                            app_state.refresh_formatted();
                            notify(format!("ACPI keyboard backlight set to level {}", lvl));
                        }
                        Err(e) => notify(format!("Error: {}", e)),
                    }
                }
                ui.add_space(5.0);
            }
        });
    });
}
