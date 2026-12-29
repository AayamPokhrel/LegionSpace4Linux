use eframe::egui::{self, RichText};
use legion_cli::hardware::fan;

use crate::icons::draw_icon_fan;
use crate::telemetry::AppStateSnapshot;
use crate::theme::CARD_RADIUS;
use crate::widgets::{
    glass_button, glass_card, glass_progress_bar, glass_ring_gauge, glass_section_header,
    glass_slider_u32, GlassBatch,
};

pub fn render_cooling(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    state: &mut AppStateSnapshot,
    slider_fan_rpm: &mut u32,
    notify: &mut impl FnMut(String),
) {
    let t = batch.theme;
    let min_rpm = state.fans.as_ref().and_then(|f| f.fans.first()).map(|f| f.min_rpm).unwrap_or(1700);
    let max_rpm = state.fans.as_ref().and_then(|f| f.fans.first()).map(|f| f.max_rpm).unwrap_or(5100);
    let span = (max_rpm.saturating_sub(min_rpm)).max(1) as f32;
    *slider_fan_rpm = (*slider_fan_rpm).clamp(min_rpm, max_rpm);

    glass_card(ui, batch, 20.0, CARD_RADIUS + 2.0, |ui, batch| {
        glass_section_header(
            ui,
            t,
            "Cooling Fans & Thermal Curves",
            "Dual independent blower telemetry and explicit target RPM control",
            draw_icon_fan,
        );
        ui.add_space(16.0);

        ui.horizontal_wrapped(|ui| {
            if glass_button(ui, batch, "fan_auto", "Auto Curve", 125.0, false, None) {
                match fan::set_auto() {
                    Ok(updated) => {
                        state.fans = Some(updated);
                        state.refresh_formatted();
                        notify("Restored automatic firmware fan curve".into());
                    }
                    Err(e) => notify(format!("Error: {}", e)),
                }
            }
            ui.add_space(8.0);
            if glass_button(
                ui,
                batch,
                "fan_full",
                &format!("Full Turbo ({} RPM)", max_rpm),
                175.0,
                false,
                Some(t.dot_perf),
            ) {
                match fan::set_full_speed() {
                    Ok(updated) => {
                        state.fans = Some(updated);
                        *slider_fan_rpm = max_rpm;
                        state.refresh_formatted();
                        notify(format!("Fans set to maximum turbo speed ({} RPM)", max_rpm));
                    }
                    Err(e) => notify(format!("Error: {}", e)),
                }
            }
            ui.add_space(8.0);
            if glass_button(
                ui,
                batch,
                "fan_min",
                &format!("Silent Baseline ({} RPM)", min_rpm),
                185.0,
                false,
                Some(t.dot_quiet),
            ) {
                match fan::set_both_fans(min_rpm, min_rpm) {
                    Ok(updated) => {
                        state.fans = Some(updated);
                        *slider_fan_rpm = min_rpm;
                        state.refresh_formatted();
                        notify(format!("Fans set to silent baseline ({} RPM)", min_rpm));
                    }
                    Err(e) => notify(format!("Error: {}", e)),
                }
            }
        });

        ui.add_space(18.0);

        glass_slider_u32(
            ui,
            batch,
            "fan_rpm_sl",
            slider_fan_rpm,
            min_rpm..=max_rpm,
            "RPM",
            "Manual Target Fan Speed",
        );
        ui.add_space(10.0);
        if glass_button(
            ui,
            batch,
            "fan_apply",
            &format!("Apply {} RPM to Both Fans", *slider_fan_rpm),
            215.0,
            true,
            None,
        ) {
            match fan::set_both_fans(*slider_fan_rpm, *slider_fan_rpm) {
                Ok(updated) => {
                    state.fans = Some(updated);
                    state.refresh_formatted();
                    notify(format!("Set both fans to {} RPM", *slider_fan_rpm));
                }
                Err(e) => notify(format!("Error: {}", e)),
            }
        }

        ui.add_space(20.0);

        let fan1_rpm = state.fans.as_ref().and_then(|f| f.fans.first()).map(|f| f.current_rpm).unwrap_or(0);
        let fan2_rpm = state.fans.as_ref().and_then(|f| f.fans.get(1)).map(|f| f.current_rpm).unwrap_or(0);

        ui.columns(2, |cols| {
            glass_card(&mut cols[0], batch, 18.0, CARD_RADIUS, |ui, batch| {
                ui.label(RichText::new("Fan 1 (CPU Cooler)").size(14.0).strong().color(t.ink_primary));
                ui.add_space(12.0);
                let ratio = ((fan1_rpm.saturating_sub(min_rpm)) as f32 / span).clamp(0.0, 1.0);
                ui.vertical_centered(|ui| {
                    glass_ring_gauge(ui, t, ratio, &state.fmt.fan1_rpm_str, "SPEED", 46.0);
                });
                ui.add_space(12.0);
                glass_progress_bar(ui, batch, ratio, 7.0);
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("Bounds: {} – {} RPM", min_rpm, max_rpm))
                        .size(11.0)
                        .color(t.ink_muted),
                );
            });

            glass_card(&mut cols[1], batch, 18.0, CARD_RADIUS, |ui, batch| {
                ui.label(RichText::new("Fan 2 (GPU Cooler)").size(14.0).strong().color(t.ink_primary));
                ui.add_space(12.0);
                let ratio = ((fan2_rpm.saturating_sub(min_rpm)) as f32 / span).clamp(0.0, 1.0);
                ui.vertical_centered(|ui| {
                    glass_ring_gauge(ui, t, ratio, &state.fmt.fan2_rpm_str, "SPEED", 46.0);
                });
                ui.add_space(12.0);
                glass_progress_bar(ui, batch, ratio, 7.0);
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("Bounds: {} – {} RPM", min_rpm, max_rpm))
                        .size(11.0)
                        .color(t.ink_muted),
                );
            });
        });
    });
}
