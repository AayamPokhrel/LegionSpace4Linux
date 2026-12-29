use eframe::egui::{self, epaint::PathShape, Color32, Id, Key, Pos2, Rect, RichText, Rounding, Stroke, Vec2};
use std::collections::HashMap;

use crate::glass_gl::{make_opaque_shape, GlassInstance, GlassRenderer};
use crate::icons::draw_icon_check;
use crate::motion::Spring;
use crate::theme::{GlassTheme, CARD_RADIUS, PILL_HEIGHT, SHEET_RADIUS, SQUIRCLE_CAPSULE, SQUIRCLE_SHEET};

// ==============================================================================
// Spring Animation Registry (Zero Idle Wakeups)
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

#[derive(Clone, Copy)]
pub struct CardSlot {
    layer: u8,
    idx: usize,
}

// ==============================================================================
// Two-Regime Multi-Layer Glass Batch Recorder
// ------------------------------------------------------------------------------
// Separates back-to-front geometry into ordered instanced passes so EVERY
// foreground button, switch droplet, slider thumb, and floating pill genuinely
// captures, Dual-Kawase blurs, and Snell-refracts the cards/tracks underneath:
//   - sheets      (use_local = false): Large panes over OS compositor wide blur
//   - outer_cards (use_local = true):  Creamy wide blur + subtle rim bend
//   - inner_cards (use_local = true):  Refracts outer_cards + desktop light
//   - tracks      (use_local = false): Thin concave troughs & progress fills
//   - controls    (use_local = true):  Buttons, capsules, switch/slider droplets
// ==============================================================================

pub struct GlassBatch<'a> {
    pub theme: GlassTheme,
    pub renderer: &'a GlassRenderer,
    pub anims: &'a mut AnimState,
    pub screen_h_px: f32,
    pub scale: f32,
    pub pointer: Option<Pos2>,
    fallback: bool,
    card_depth: u32,
    sheets: Vec<GlassInstance>,
    outer_cards: Vec<GlassInstance>,
    inner_cards: Vec<GlassInstance>,
    tracks: Vec<GlassInstance>,
    controls: Vec<GlassInstance>,
    fb_sheets: Vec<egui::Shape>,
    fb_outer: Vec<egui::Shape>,
    fb_inner: Vec<egui::Shape>,
    fb_tracks: Vec<egui::Shape>,
    fb_controls: Vec<egui::Shape>,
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
            card_depth: 0,
            sheets: Vec::new(),
            outer_cards: Vec::with_capacity(8),
            inner_cards: Vec::with_capacity(16),
            tracks: Vec::with_capacity(16),
            controls: Vec::with_capacity(32),
            fb_sheets: Vec::new(),
            fb_outer: Vec::new(),
            fb_inner: Vec::new(),
            fb_tracks: Vec::new(),
            fb_controls: Vec::new(),
        }
    }

    #[inline]
    pub fn begin_card(&mut self) -> CardSlot {
        let layer = if self.card_depth == 0 { 0 } else { 1 };
        self.card_depth += 1;
        let idx = if self.fallback {
            let v = if layer == 0 { &mut self.fb_outer } else { &mut self.fb_inner };
            let i = v.len();
            v.push(egui::Shape::Noop);
            i
        } else {
            let v = if layer == 0 { &mut self.outer_cards } else { &mut self.inner_cards };
            let i = v.len();
            v.push(GlassInstance::empty());
            i
        };
        CardSlot { layer, idx }
    }

    #[inline]
    pub fn end_card(&mut self, slot: CardSlot, rect: Rect, radius: f32, active: bool) {
        self.card_depth = self.card_depth.saturating_sub(1);
        if self.fallback {
            let fill = if active { self.theme.opaque_capsule_active } else { self.theme.opaque_sheet };
            let s = make_opaque_shape(rect, radius, fill, Stroke::new(1.0_f32, self.theme.opaque_hairline));
            if slot.layer == 0 {
                self.fb_outer[slot.idx] = s;
            } else {
                self.fb_inner[slot.idx] = s;
            }
            return;
        }
        let veil = if active {
            self.theme.capsule_active_veil_alpha
        } else {
            self.theme.capsule_veil_alpha * 0.85
        };
        // Large areas lean heavily toward creamy Apple Dual-Kawase blur with smooth bevel bend
        let inst = GlassInstance::from_rect(
            rect,
            self.screen_h_px,
            self.scale,
            radius,
            SQUIRCLE_SHEET,
            (radius * 0.85).clamp(8.0, 18.0),
            veil,
            self.theme.capsule_spec * if active { 1.0 } else { 0.72 },
            if active { 0.56 } else { 0.28 },
            if active { 0.44 } else { 0.20 },
            self.theme.shadow_strength * if active { 0.45 } else { 0.24 },
            3.0,
            if active { 11.0 } else { 7.0 },
            self.theme.is_dark_f,
            0.0, // Strict zero-tint
            if active { 0.52 } else { 0.0 },
            10.0,  // gentle Snell bevel bend on cards
            0.0,   // calm center (no zoom distortion over reading surfaces!)
            0.84,  // creamy Apple wide blur
            self.pointer,
        );
        if slot.layer == 0 {
            self.outer_cards[slot.idx] = inst;
        } else {
            self.inner_cards[slot.idx] = inst;
        }
    }

    #[inline]
    pub fn push_sheet(&mut self, rect: Rect) {
        if self.fallback {
            self.fb_sheets.push(make_opaque_shape(
                rect,
                SHEET_RADIUS,
                self.theme.opaque_sheet,
                Stroke::new(1.0_f32, self.theme.opaque_hairline),
            ));
            return;
        }
        self.sheets.push(GlassInstance::from_rect(
            rect,
            self.screen_h_px,
            self.scale,
            SHEET_RADIUS,
            SQUIRCLE_SHEET,
            22.0,
            self.theme.sheet_veil_alpha,
            self.theme.sheet_spec,
            0.34,
            0.22,
            self.theme.shadow_strength,
            5.0,
            20.0,
            self.theme.is_dark_f,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            self.pointer,
        ));
    }

    #[inline]
    pub fn push_capsule(&mut self, rect: Rect, active: bool, hovered: bool, pressed: bool) {
        self.push_capsule_optics(rect, active, hovered, pressed, 16.0, 0.045, 0.68);
    }

    /// Floating glass overlay bar (sticky header): pushes into `outer_cards` so nested
    /// pill badges drawn in `controls` cleanly refract on top without shadow erase!
    #[inline]
    pub fn push_lens_bar(&mut self, rect: Rect) {
        let r = rect.height() * 0.5;
        if self.fallback {
            self.fb_outer.push(make_opaque_shape(
                rect,
                r,
                self.theme.opaque_sheet,
                Stroke::new(1.0_f32, self.theme.opaque_hairline),
            ));
            return;
        }
        self.outer_cards.push(GlassInstance::from_rect(
            rect,
            self.screen_h_px,
            self.scale,
            r,
            SQUIRCLE_CAPSULE,
            (r * 0.92).clamp(10.0, 20.0),
            self.theme.capsule_veil_alpha * 1.15,
            self.theme.capsule_spec * 0.98,
            0.52,
            0.38,
            self.theme.shadow_strength * 0.36,
            3.0,
            10.0,
            self.theme.is_dark_f,
            0.0,
            0.25,
            24.0,  // real Snell bevel bend across scrolled cards
            0.03,  // subtle lens pull
            0.78,  // creamy Apple Dual-Kawase blur
            self.pointer,
        ));
    }

    /// Floating glass overlay capsule (toast): stronger Snell bevel bending
    /// and silky Apple Dual-Kawase blur so scrolled cards visibly warp right underneath!
    #[inline]
    pub fn push_lens_overlay(&mut self, rect: Rect, active: bool) {
        self.push_capsule_optics(rect, active, false, false, 24.0, 0.03, 0.78);
    }

    #[inline]
    fn push_capsule_optics(
        &mut self,
        rect: Rect,
        active: bool,
        hovered: bool,
        pressed: bool,
        refract_gain_pt: f32,
        droplet_magnify: f32,
        blur_mix_base: f32,
    ) {
        let r = rect.height() * 0.5;
        if self.fallback {
            let fill = if active || pressed { self.theme.opaque_capsule_active } else { self.theme.opaque_capsule };
            self.fb_controls.push(make_opaque_shape(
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
        self.controls.push(GlassInstance::from_rect(
            rect,
            self.screen_h_px,
            self.scale,
            r,
            SQUIRCLE_CAPSULE,
            (r * 0.92).clamp(6.0, 18.0),
            veil,
            self.theme.capsule_spec * if active || hovered { 1.0 } else { 0.86 },
            if active { 0.62 } else { 0.38 },
            if active { 0.48 } else { 0.26 },
            self.theme.shadow_strength * if active { 0.44 } else { 0.22 },
            2.5,
            if active { 9.0 } else { 5.5 },
            self.theme.is_dark_f,
            0.0, // Strict zero-tint: underlying real colors bend optically
            boost,
            refract_gain_pt,
            droplet_magnify,
            blur_mix_base,
            self.pointer,
        ));
    }

    #[inline]
    pub fn push_trough(&mut self, rect: Rect) {
        let r = rect.height() * 0.5;
        if self.fallback {
            self.fb_tracks.push(make_opaque_shape(
                rect,
                r,
                self.theme.opaque_capsule,
                Stroke::new(1.0_f32, self.theme.opaque_hairline),
            ));
            return;
        }
        self.tracks.push(GlassInstance::from_rect(
            rect,
            self.screen_h_px,
            self.scale,
            r,
            SQUIRCLE_CAPSULE,
            (r * 0.9).clamp(2.5, 8.0),
            self.theme.track_veil_alpha,
            self.theme.capsule_spec * 0.42,
            0.08,
            0.14,
            0.0,
            0.0,
            0.0,
            self.theme.is_dark_f,
            0.0,
            0.0,
            0.0,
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
            self.fb_tracks.push(egui::Shape::rect_filled(rect, Rounding::same(r), self.theme.ink_primary));
            return;
        }
        self.tracks.push(GlassInstance::from_rect(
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
            0.0,
            0.0,
            0.0,
            self.pointer,
        ));
    }

    #[inline]
    pub fn push_droplet(&mut self, rect: Rect, active_boost: f32) {
        let r = rect.height() * 0.5;
        if self.fallback {
            self.fb_controls.push(make_opaque_shape(
                rect,
                r,
                self.theme.ink_primary,
                Stroke::new(1.0_f32, self.theme.opaque_hairline),
            ));
            return;
        }
        // Real refractive droplet: Snell bend + convex magnification pull warping tracks behind!
        self.controls.push(GlassInstance::from_rect(
            rect,
            self.screen_h_px,
            self.scale,
            r,
            SQUIRCLE_CAPSULE,
            r.clamp(5.0, 14.0),
            self.theme.droplet_veil_alpha,
            self.theme.capsule_spec,
            0.82,
            0.58,
            self.theme.shadow_strength * 0.44,
            2.0,
            6.5,
            self.theme.is_dark_f,
            0.0,
            active_boost,
            18.0,  // visible Snell rim bend
            0.12,  // convex water-droplet magnification
            0.42,  // crisp liquid clarity
            self.pointer,
        ));
    }

    pub fn flush_into(self, painter: &egui::Painter, slot: egui::layers::ShapeIdx, clip_rect: Rect) {
        if self.fallback {
            let mut out = Vec::new();
            out.extend(self.fb_sheets);
            out.extend(self.fb_outer);
            out.extend(self.fb_inner);
            out.extend(self.fb_tracks);
            out.extend(self.fb_controls);
            if !out.is_empty() {
                painter.set(slot, egui::Shape::Vec(out));
            }
            return;
        }

        let mut shapes = Vec::with_capacity(5);
        if !self.sheets.is_empty() {
            shapes.push(self.renderer.make_callback(clip_rect, self.sheets, false));
        }
        if !self.outer_cards.is_empty() {
            shapes.push(self.renderer.make_callback(clip_rect, self.outer_cards, true));
        }
        if !self.inner_cards.is_empty() {
            shapes.push(self.renderer.make_callback(clip_rect, self.inner_cards, true));
        }
        if !self.tracks.is_empty() {
            shapes.push(self.renderer.make_callback(clip_rect, self.tracks, false));
        }
        if !self.controls.is_empty() {
            shapes.push(self.renderer.make_callback(clip_rect, self.controls, true));
        }

        match shapes.len() {
            0 => {}
            1 => painter.set(slot, shapes.pop().unwrap()),
            _ => painter.set(slot, egui::Shape::Vec(shapes)),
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

pub fn glass_card<R>(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    pad: f32,
    radius: f32,
    add_contents: impl FnOnce(&mut egui::Ui, &mut GlassBatch<'_>) -> R,
) -> (egui::Response, R) {
    let slot = batch.begin_card();
    let frame = egui::Frame::none().inner_margin(egui::Margin::same(pad));
    let out = frame.show(ui, |ui| add_contents(ui, batch));
    batch.end_card(slot, out.response.rect, radius, false);
    (out.response, out.inner)
}

pub fn glass_selectable_card(
    ui: &mut egui::Ui,
    batch: &mut GlassBatch<'_>,
    id_salt: impl std::hash::Hash,
    selected: bool,
    pad: f32,
    add_contents: impl FnOnce(&mut egui::Ui, &mut GlassBatch<'_>),
) -> bool {
    let slot = batch.begin_card();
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

    batch.end_card(slot, draw_rect, CARD_RADIUS, selected || resp.hovered());
    if resp.has_focus() {
        draw_focus_ring(ui.painter(), rect, CARD_RADIUS, batch.theme);
    }
    check_keyboard_activate(&resp, ui)
}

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
    let text_col = if active { batch.theme.ink_primary } else { batch.theme.ink_secondary };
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
    let travel = 22.0;
    let target = if is_on { travel } else { 0.0 };
    let pos_x = batch.anims.step_snappy(id, target, batch.theme.reduce_motion);
    let vel = if batch.theme.reduce_motion { 0.0 } else { batch.anims.spring_vel(id).abs() };
    let stretch = (vel * 0.015).clamp(0.0, 4.0);

    batch.push_trough(rect);

    let thumb_w = 22.0 + stretch;
    let thumb_h = (22.0 - stretch * 0.30).max(17.0);
    let thumb_cx = rect.min.x + 13.0 + pos_x;
    let thumb_rect = Rect::from_center_size(
        Pos2::new(
            thumb_cx.clamp(rect.min.x + thumb_w * 0.5 + 2.0, rect.max.x - thumb_w * 0.5 - 2.0),
            rect.center().y,
        ),
        Vec2::new(thumb_w, thumb_h),
    );
    batch.push_droplet(thumb_rect, if is_on { 0.90 } else { 0.15 });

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

pub fn glass_progress_bar(ui: &mut egui::Ui, batch: &mut GlassBatch<'_>, ratio: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(40.0), height), egui::Sense::hover());
    batch.push_trough(rect);
    let w = rect.width() * ratio.clamp(0.0, 1.0);
    if w >= height * 0.6 {
        batch.push_fill_bar(Rect::from_min_size(rect.min, Vec2::new(w, height)));
    }
}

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
