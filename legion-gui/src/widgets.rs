use eframe::egui::{self, epaint::PathShape, Color32, Id, Key, Pos2, Rect, RichText, Rounding, Stroke, Vec2};
use std::collections::HashMap;

use crate::glass_gl::{make_opaque_shape, GlassInstance, GlassRenderer};
use crate::icons::draw_icon_check;
use crate::motion::Spring;
use crate::theme::{GlassTheme, CARD_RADIUS, PILL_HEIGHT, SHEET_RADIUS, SQUIRCLE_CAPSULE, SQUIRCLE_SHEET};

// ==============================================================================
// Spring Animation Registry (Zero Idle Wakeups)
// ------------------------------------------------------------------------------
// Stores pixel-unit Spring instances across frames keyed by egui::Id.
// Once every spring reports settled, `any_animating` stays false and the app
// stops scheduling repaint frames completely (0% idle CPU / GPU).
// ==============================================================================

#[derive(Default)]
pub struct AnimState {
    pub dt: f32,
    pub any_animating: bool,
    springs: HashMap<Id, Spring>,
}

impl AnimState {
    #[inline]
    pub fn begin_frame(&mut self, dt: f32) {
        self.dt = dt.clamp(0.0, 0.1);
        self.any_animating = false;
    }

    #[inline]
    pub fn step_snappy(&mut self, id: Id, target: f32, reduce_motion: bool) -> f32 {
        let s = self.springs.entry(id).or_insert_with(|| Spring::settled(target));
        if s.step_snappy(target, self.dt, reduce_motion) {
            self.any_animating = true;
        }
        s.x
    }

    #[inline]
    pub fn step_bouncy(&mut self, id: Id, target: f32, reduce_motion: bool) -> f32 {
        let s = self.springs.entry(id).or_insert_with(|| Spring::settled(target));
        if s.step_bouncy(target, self.dt, reduce_motion) {
            self.any_animating = true;
        }
        s.x
    }

    #[inline]
    pub fn spring_vel(&self, id: Id) -> f32 {
        self.springs.get(&id).map(|s| s.v).unwrap_or(0.0)
    }
}

// ==============================================================================
// Single-Draw-Call Glass Batch Recorder
// ------------------------------------------------------------------------------
// Collects all GlassInstances for a layer (cards, buttons, pills, switch troughs,
// switch droplets, slider tracks/thumbs, progress bars) in exact back-to-front
// order and replaces a single reserved `Shape::Noop` slot with ONE instanced GL
// draw call (or clean opaque neutral vector shapes when Reduce Transparency is
// enabled or GL shader init fails).
// ==============================================================================

pub struct GlassBatch<'a> {
    pub theme: GlassTheme,
    pub renderer: &'a GlassRenderer,
    pub anims: &'a mut AnimState,
    pub screen_h_px: f32,
    pub scale: f32,
    pub pointer: Option<Pos2>,
    fallback: bool,
    instances: Vec<GlassInstance>,
    fallback_shapes: Vec<egui::Shape>,
}

impl<'a> GlassBatch<'a> {
    pub fn new(
        theme: GlassTheme,
        renderer: &'a GlassRenderer,
        anims: &'a mut AnimState,
        screen_h_px: f32,
        scale: f32,
        pointer: Option<Pos2>,
    ) -> Self {
        let fallback = theme.reduce_transparency || renderer.is_failed();
        Self {
            theme,
            renderer,
            anims,
            screen_h_px,
            scale,
            pointer,
            fallback,
            instances: Vec::with_capacity(64),
            fallback_shapes: Vec::new(),
        }
    }

    #[inline]
    pub fn reserve_slot(&mut self) -> usize {
        if self.fallback {
            let idx = self.fallback_shapes.len();
            self.fallback_shapes.push(egui::Shape::Noop);
            idx
        } else {
            let idx = self.instances.len();
            self.instances.push(GlassInstance::empty());
            idx
        }
    }

    #[inline]
    pub fn set_card(&mut self, idx: usize, rect: Rect, radius: f32, active: bool) {
        if self.fallback {
            let fill = if active {
                self.theme.opaque_capsule_active
            } else {
                self.theme.opaque_sheet
            };
            self.fallback_shapes[idx] = make_opaque_shape(
                rect,
                radius,
                fill,
                Stroke::new(1.0_f32, self.theme.opaque_hairline),
            );
            return;
        }
        let veil = if active {
            self.theme.capsule_active_veil_alpha
        } else {
            self.theme.capsule_veil_alpha * 0.85
        };
        self.instances[idx] = GlassInstance::from_rect(
            rect,
            self.screen_h_px,
            self.scale,
            radius,
            SQUIRCLE_SHEET,
            (radius * 0.72).clamp(6.0, 14.0),
            veil,
            self.theme.capsule_spec * if active { 1.0 } else { 0.72 },
            if active { 0.55 } else { 0.28 },
            if active { 0.42 } else { 0.20 },
            self.theme.shadow_strength * if active { 0.45 } else { 0.24 },
            3.0,
            if active { 10.0 } else { 6.0 },
            self.theme.is_dark_f,
            0.0, // Strict zero-tint
            if active { 0.55 } else { 0.0 },
            self.pointer,
        );
    }

    #[inline]
    pub fn push_sheet(&mut self, rect: Rect) {
        if self.fallback {
            self.fallback_shapes.push(make_opaque_shape(
                rect,
                SHEET_RADIUS,
                self.theme.opaque_sheet,
                Stroke::new(1.0_f32, self.theme.opaque_hairline),
            ));
            return;
        }
        self.instances.push(GlassInstance::from_rect(
            rect,
            self.screen_h_px,
            self.scale,
            SHEET_RADIUS,
            SQUIRCLE_SHEET,
            18.0,
            self.theme.sheet_veil_alpha,
            self.theme.sheet_spec,
            0.34,
            0.22,
            self.theme.shadow_strength,
            5.0,
            18.0,
            self.theme.is_dark_f,
            0.0, // Strict zero-tint
            0.0,
            self.pointer,
        ));
    }

    #[inline]
    pub fn push_capsule(&mut self, rect: Rect, active: bool, hovered: bool, pressed: bool) {
        let r = rect.height() * 0.5;
        if self.fallback {
            let fill = if active || pressed {
                self.theme.opaque_capsule_active
            } else {
                self.theme.opaque_capsule
            };
            self.fallback_shapes.push(make_opaque_shape(
                rect,
                r,
                fill,
                Stroke::new(1.0_f32, self.theme.opaque_hairline),
            ));
            return;
        }
        let veil = if active {
            self.theme.capsule_active_veil_alpha
        } else if hovered {
            self.theme.capsule_veil_alpha * 1.45
        } else {
            self.theme.capsule_veil_alpha
        };
        let boost = if active {
            0.65
        } else if pressed {
            0.48
        } else if hovered {
            0.24
        } else {
            0.0
        };
        self.instances.push(GlassInstance::from_rect(
            rect,
            self.screen_h_px,
            self.scale,
            r,
            SQUIRCLE_CAPSULE,
            (r * 0.85).clamp(4.0, 14.0),
            veil,
            self.theme.capsule_spec * if active || hovered { 1.0 } else { 0.84 },
            if active { 0.58 } else { 0.36 },
            if active { 0.44 } else { 0.24 },
            self.theme.shadow_strength * if active { 0.42 } else { 0.18 },
            2.0,
            if active { 8.0 } else { 4.5 },
            self.theme.is_dark_f,
            0.0, // Strict zero-tint
            boost,
            self.pointer,
        ));
    }

    #[inline]
    pub fn push_trough(&mut self, rect: Rect) {
        let r = rect.height() * 0.5;
        if self.fallback {
            self.fallback_shapes.push(make_opaque_shape(
                rect,
                r,
                self.theme.opaque_capsule,
                Stroke::new(1.0_f32, self.theme.opaque_hairline),
            ));
            return;
        }
        self.instances.push(GlassInstance::from_rect(
            rect,
            self.screen_h_px,
            self.scale,
            r,
            SQUIRCLE_CAPSULE,
            (r * 0.9).clamp(2.5, 8.0),
            self.theme.track_veil_alpha,
            self.theme.capsule_spec * 0.40,
            0.08,
            0.14,
            0.0,
            0.0,
            0.0,
            self.theme.is_dark_f,
            0.0,
            0.0,
            None,
        ));
    }

    #[inline]
    pub fn push_fill_bar(&mut self, rect: Rect) {
        if rect.width() < 2.0 {
            return;
        }
        let r = rect.height() * 0.5;
        if self.fallback {
            self.fallback_shapes.push(egui::Shape::rect_filled(
                rect,
                Rounding::same(r),
                self.theme.ink_primary,
            ));
            return;
        }
        self.instances.push(GlassInstance::from_rect(
            rect,
            self.screen_h_px,
            self.scale,
            r,
            SQUIRCLE_CAPSULE,
            (r * 0.85).clamp(2.0, 7.0),
            self.theme.droplet_veil_alpha * 1.15,
            self.theme.capsule_spec * 0.92,
            0.62,
            0.40,
            0.0,
            0.0,
            0.0,
            self.theme.is_dark_f,
            0.0,
            0.85,
            self.pointer,
        ));
    }

    #[inline]
    pub fn push_droplet(&mut self, rect: Rect, active_boost: f32) {
        let r = rect.height() * 0.5;
        if self.fallback {
            self.fallback_shapes.push(make_opaque_shape(
                rect,
                r,
                self.theme.ink_primary,
                Stroke::new(1.0_f32, self.theme.opaque_hairline),
            ));
            return;
        }
        self.instances.push(GlassInstance::from_rect(
            rect,
            self.screen_h_px,
            self.scale,
            r,
            SQUIRCLE_CAPSULE,
            r.clamp(4.0, 12.0),
            self.theme.droplet_veil_alpha,
            self.theme.capsule_spec,
            0.78,
            0.55,
            self.theme.shadow_strength * 0.44,
            2.0,
            6.5,
            self.theme.is_dark_f,
            0.0,
            active_boost,
            self.pointer,
        ));
    }

    pub fn flush_into(self, painter: &egui::Painter, slot: egui::layers::ShapeIdx, clip_rect: Rect) {
        if self.fallback {
            painter.set(slot, egui::Shape::Vec(self.fallback_shapes));
        } else if !self.instances.is_empty() {
            painter.set(slot, self.renderer.make_callback(clip_rect, self.instances));
        }
    }
}

// ==============================================================================
// High-Level Zero-Tint Liquid Glass Widgets
// ==============================================================================

#[inline]
fn draw_focus_ring(painter: &egui::Painter, rect: Rect, radius: f32, theme: GlassTheme) {
    painter.rect_stroke(
        rect.expand(2.5),
        Rounding::same(radius + 2.5),
        Stroke::new(1.6_f32, theme.focus_ring),
    );
}

#[inline]
fn check_keyboard_activate(response: &egui::Response, ui: &egui::Ui) -> bool {
    response.clicked()
        || (response.has_focus()
            && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space)))
}

/// Nested untinted crystal glass container card inside a floating sheet
pub fn glass_card<R>(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    pad: f32,
    radius: f32,
    add_contents: impl FnOnce(&mut egui::Ui, &mut GlassBatch<'_>) -> R,
) -> (egui::Response, R) {
    let idx = batch.reserve_slot();
    let frame = egui::Frame::none().inner_margin(egui::Margin::same(pad));
    let out = frame.show(ui, |ui| add_contents(ui, batch));
    batch.set_card(idx, out.response.rect, radius, false);
    (out.response, out.inner)
}

/// Interactive selectable glass card (single source rect + keyboard + focus ring)
pub fn glass_selectable_card(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    id_salt: impl std::hash::Hash,
    selected: bool,
    pad: f32,
    add_contents: impl FnOnce(&mut egui::Ui, &mut GlassBatch<'_>),
) -> bool {
    let idx = batch.reserve_slot();
    let frame = egui::Frame::none().inner_margin(egui::Margin::same(pad));
    let out = frame.show(ui, |ui| add_contents(ui, batch));
    let rect = out.response.rect;
    let id = ui.make_persistent_id(id_salt);
    let resp = ui.interact(rect, id, egui::Sense::click());

    let press_target = if resp.is_pointer_button_down_on() { 97.0 } else { 100.0 };
    let scale_pct = batch.anims.step_bouncy(id, press_target, batch.theme.reduce_motion);
    let draw_rect = if (scale_pct - 100.0).abs() > 0.05 {
        Rect::from_center_size(rect.center(), rect.size() * (scale_pct / 100.0))
    } else {
        rect
    };

    batch.set_card(idx, draw_rect, CARD_RADIUS, selected || resp.hovered());
    if resp.has_focus() {
        draw_focus_ring(ui.painter(), rect, CARD_RADIUS, batch.theme);
    }
    check_keyboard_activate(&resp, ui)
}

/// Pure clear untinted optical crystal capsule button
pub fn glass_button(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    id_salt: impl std::hash::Hash,
    label: &str,
    min_width: f32,
    active: bool,
    dot: Option<Color32>,
) -> bool {
    let font = egui::FontId::proportional(13.0);
    let text_galley = ui.painter().layout_no_wrap(label.to_owned(), font, batch.theme.ink_primary);
    let dot_extra = if dot.is_some() { 14.0 } else { 0.0 };
    let w = (text_galley.size().x + 28.0 + dot_extra).max(min_width);
    let h = PILL_HEIGHT;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::click());
    let id = ui.make_persistent_id(id_salt);

    let press_target = if resp.is_pointer_button_down_on() { 96.0 } else { 100.0 };
    let scale_pct = batch.anims.step_bouncy(id, press_target, batch.theme.reduce_motion);
    let draw_rect = if (scale_pct - 100.0).abs() > 0.05 {
        Rect::from_center_size(rect.center(), rect.size() * (scale_pct / 100.0))
    } else {
        rect
    };

    batch.push_capsule(draw_rect, active, resp.hovered(), resp.is_pointer_button_down_on());

    let content_w = text_galley.size().x + dot_extra;
    let mut x = draw_rect.center().x - content_w * 0.5;
    if let Some(dcol) = dot {
        ui.painter().circle_filled(Pos2::new(x + 3.0, draw_rect.center().y), 3.0, dcol);
        x += 14.0;
    }
    let text_col = if active {
        batch.theme.ink_primary
    } else {
        batch.theme.ink_secondary
    };
    ui.painter().text(
        Pos2::new(x, draw_rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        text_col,
    );

    if resp.has_focus() {
        draw_focus_ring(ui.painter(), rect, h * 0.5, batch.theme);
    }
    check_keyboard_activate(&resp, ui)
}

/// Compact untinted status capsule pill with optional tiny <= 6px status dot
pub fn glass_pill_badge(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    text: &str,
    dot: Option<Color32>,
) {
    let font = egui::FontId::proportional(11.5);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), batch.theme.ink_secondary);
    let dot_extra = if dot.is_some() { 11.0 } else { 0.0 };
    let w = galley.size().x + 20.0 + dot_extra;
    let h = 24.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
    batch.push_capsule(rect, false, false, false);

    let mut x = rect.min.x + 10.0;
    if let Some(dcol) = dot {
        ui.painter().circle_filled(Pos2::new(x + 2.5, rect.center().y), 2.75, dcol);
        x += 11.0;
    }
    ui.painter().text(
        Pos2::new(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        font,
        batch.theme.ink_secondary,
    );
}

/// Concave untinted crystal toggle switch with spring-gliding droplet & velocity stretch
pub fn glass_switch(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    id_salt: impl std::hash::Hash,
    value: &mut bool,
) -> bool {
    let size = Vec2::new(48.0, 26.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let id = ui.make_persistent_id(id_salt);

    if check_keyboard_activate(&resp, ui) {
        *value = !*value;
        resp.mark_changed();
    }

    let is_on = *value;
    let travel = 22.0; // rect.width() - thumb_w - pad*2
    let target = if is_on { travel } else { 0.0 };
    let pos_x = batch.anims.step_snappy(id, target, batch.theme.reduce_motion);
    let vel = if batch.theme.reduce_motion { 0.0 } else { batch.anims.spring_vel(id).abs() };
    let stretch = (vel * 0.015).clamp(0.0, 4.0);

    // Concave thin glass trough
    batch.push_trough(rect);

    // Gliding crystal droplet thumb
    let thumb_w = 22.0 + stretch;
    let thumb_h = (22.0 - stretch * 0.30).max(17.0);
    let thumb_cx = rect.min.x + 13.0 + pos_x;
    let thumb_rect = Rect::from_center_size(
        Pos2::new(thumb_cx.clamp(rect.min.x + thumb_w * 0.5 + 2.0, rect.max.x - thumb_w * 0.5 - 2.0), rect.center().y),
        Vec2::new(thumb_w, thumb_h),
    );
    batch.push_droplet(thumb_rect, if is_on { 0.90 } else { 0.15 });

    // Subtle crisp checkmark or ring dot inside droplet
    let fg = if batch.theme.reduce_transparency || batch.renderer.is_failed() {
        batch.theme.opaque_sheet
    } else {
        batch.theme.ink_primary
    };
    if is_on && (pos_x > travel * 0.55 || batch.theme.reduce_motion) {
        draw_icon_check(ui.painter(), thumb_rect.center(), 10.0, fg);
    } else if !is_on {
        ui.painter().circle_stroke(thumb_rect.center(), 2.8, Stroke::new(1.3_f32, batch.theme.ink_muted));
    }

    if resp.has_focus() {
        draw_focus_ring(ui.painter(), rect, rect.height() * 0.5, batch.theme);
    }
    resp.changed()
}

/// Concave crystal slider with direct drag tracking, keyboard arrows & tabular readout pill
pub fn glass_slider_f64(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    id_salt: impl std::hash::Hash,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    suffix: &str,
    label: &str,
) -> bool {
    let min_f = *range.start();
    let max_f = *range.end();
    let span = (max_f - min_f).max(1e-6);
    let ratio = ((*value - min_f) / span).clamp(0.0, 1.0) as f32;
    let mut changed = false;

    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(12.5).color(batch.theme.ink_secondary));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let badge = format!("{:.0} {}", *value, suffix);
                glass_pill_badge(ui, batch, &badge, None);
            });
        });
        ui.add_space(5.0);

        let hit_h = 22.0;
        let (hit_rect, resp) = ui.allocate_exact_size(
            Vec2::new(ui.available_width().max(60.0), hit_h),
            egui::Sense::click_and_drag(),
        );
        let id = ui.make_persistent_id(id_salt);
        let track_rect = Rect::from_center_size(hit_rect.center(), Vec2::new(hit_rect.width(), 8.0));

        if resp.clicked() || resp.dragged() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let nr = ((pos.x - track_rect.min.x) / track_rect.width()).clamp(0.0, 1.0);
                *value = min_f + (nr as f64) * span;
                changed = true;
            }
        }
        if resp.has_focus() {
            let step = (span * 0.02).max(1.0);
            if ui.input(|i| i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::ArrowUp)) {
                *value = (*value + step).clamp(min_f, max_f);
                changed = true;
            } else if ui.input(|i| i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::ArrowDown)) {
                *value = (*value - step).clamp(min_f, max_f);
                changed = true;
            }
        }

        let target_x = track_rect.width() * ((*value - min_f) / span).clamp(0.0, 1.0) as f32;
        let smooth_x = if resp.dragged() {
            batch.anims.step_snappy(id, target_x, true);
            target_x
        } else {
            batch.anims.step_snappy(id, target_x, batch.theme.reduce_motion)
        };

        batch.push_trough(track_rect);
        let fill_rect = Rect::from_min_size(track_rect.min, Vec2::new(smooth_x.max(0.0), track_rect.height()));
        batch.push_fill_bar(fill_rect);

        let thumb_cx = (track_rect.min.x + smooth_x).clamp(track_rect.min.x + 9.0, track_rect.max.x - 9.0);
        let thumb_w = if resp.is_pointer_button_down_on() { 24.0 } else { 20.0 };
        let thumb_rect = Rect::from_center_size(Pos2::new(thumb_cx, hit_rect.center().y), Vec2::new(thumb_w, 16.0));
        batch.push_droplet(thumb_rect, if resp.hovered() || resp.dragged() { 0.85 } else { 0.50 });

        if resp.has_focus() {
            draw_focus_ring(ui.painter(), hit_rect, 11.0, batch.theme);
        }
        let _ = ratio;
    });

    changed
}

pub fn glass_slider_i64(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    id_salt: impl std::hash::Hash,
    value: &mut i64,
    range: std::ops::RangeInclusive<i64>,
    suffix: &str,
    label: &str,
) -> bool {
    let mut f = *value as f64;
    let changed = glass_slider_f64(ui, batch, id_salt, &mut f, (*range.start() as f64)..=(*range.end() as f64), suffix, label);
    if changed {
        *value = f.round() as i64;
    }
    changed
}

pub fn glass_slider_f32(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    id_salt: impl std::hash::Hash,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
    label: &str,
) -> bool {
    let mut f = *value as f64;
    let changed = glass_slider_f64(ui, batch, id_salt, &mut f, (*range.start() as f64)..=(*range.end() as f64), suffix, label);
    if changed {
        *value = f as f32;
    }
    changed
}

pub fn glass_slider_u32(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    id_salt: impl std::hash::Hash,
    value: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    suffix: &str,
    label: &str,
) -> bool {
    let mut f = *value as f64;
    let changed = glass_slider_f64(ui, batch, id_salt, &mut f, (*range.start() as f64)..=(*range.end() as f64), suffix, label);
    if changed {
        *value = f.round() as u32;
    }
    changed
}

pub fn glass_slider_u8(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    id_salt: impl std::hash::Hash,
    value: &mut u8,
    range: std::ops::RangeInclusive<u8>,
    suffix: &str,
    label: &str,
) -> bool {
    let mut f = *value as f64;
    let changed = glass_slider_f64(ui, batch, id_salt, &mut f, (*range.start() as f64)..=(*range.end() as f64), suffix, label);
    if changed {
        *value = f.round() as u8;
    }
    changed
}

/// Pure monochrome concave glass progress bar
pub fn glass_progress_bar(ui: &mut egui::Ui, batch: &mut GlassBatch<'_>, ratio: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(40.0), height), egui::Sense::hover());
    batch.push_trough(rect);
    let w = rect.width() * ratio.clamp(0.0, 1.0);
    if w >= height * 0.6 {
        batch.push_fill_bar(Rect::from_min_size(rect.min, Vec2::new(w, height)));
    }
}

/// Low-allocation monochrome circular arc gauge
pub fn glass_ring_gauge(
    ui: &mut egui::Ui,
    theme: GlassTheme,
    ratio: f32,
    center_text: &str,
    sub_text: &str,
    radius: f32,
) {
    let diameter = radius * 2.0 + 14.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(diameter), egui::Sense::hover());
    let center = rect.center();
    let painter = ui.painter();

    let start_angle = 138.0f32.to_radians();
    let total_sweep = 264.0f32.to_radians();
    let stroke_w = 5.5_f32;
    const STEPS: usize = 32;

    let mut bg = Vec::with_capacity(STEPS + 1);
    for i in 0..=STEPS {
        let a = start_angle + (i as f32 / STEPS as f32) * total_sweep;
        bg.push(center + Vec2::new(a.cos(), a.sin()) * radius);
    }
    painter.add(PathShape::line(bg, Stroke::new(stroke_w, theme.gauge_track)));

    let clamped = ratio.clamp(0.0, 1.0);
    if clamped > 0.015 {
        let n = ((STEPS as f32 * clamped).ceil() as usize).max(2);
        let sweep = total_sweep * clamped;
        let mut fg = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let a = start_angle + (i as f32 / n as f32) * sweep;
            fg.push(center + Vec2::new(a.cos(), a.sin()) * radius);
        }
        painter.add(PathShape::line(fg, Stroke::new(stroke_w, theme.gauge_arc)));
    }

    painter.text(
        center - Vec2::new(0.0, 5.0),
        egui::Align2::CENTER_CENTER,
        center_text,
        egui::FontId::proportional(20.0),
        theme.ink_primary,
    );
    painter.text(
        center + Vec2::new(0.0, 13.0),
        egui::Align2::CENTER_CENTER,
        sub_text,
        egui::FontId::proportional(10.0),
        theme.ink_muted,
    );
}

/// Small section header row with monochrome icon + title + subtitle
pub fn glass_section_header(
    ui: &mut egui::Ui,
    theme: GlassTheme,
    title: &str,
    subtitle: &str,
    draw_icon: impl FnOnce(&egui::Painter, Rect, Color32),
) {
    ui.horizontal(|ui| {
        let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::hover());
        draw_icon(ui.painter(), icon_rect, theme.glyph_primary);
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.label(RichText::new(title).size(18.0).strong().color(theme.ink_primary));
            ui.label(RichText::new(subtitle).size(12.0).color(theme.ink_muted));
        });
    });
}
