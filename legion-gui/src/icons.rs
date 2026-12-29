use eframe::egui::{self, epaint::PathShape, Color32, Pos2, Rect, Rounding, Stroke, Vec2};

// ==============================================================================
// Precision Monochrome UI Symbols & Multi-Layer Crystal Emblem
// ------------------------------------------------------------------------------
// - 24pt optical grid, ~1.65pt stroke weighted to body typography
// - Zero opaque black cutouts so every glyph works cleanly in Dark & Light modes
// - Multi-layer neutral crystal Legion emblem matching desktop/legion-space.svg
// ==============================================================================

#[inline]
fn stroke_w(rect: Rect, base: f32) -> f32 {
    (base * (rect.width().min(rect.height()) / 20.0)).max(1.25)
}

/// 2x2 Squircle Dashboard Grid (Monochrome outline)
pub fn draw_icon_dashboard(painter: &egui::Painter, rect: Rect, color: Color32) {
    let sw = stroke_w(rect, 1.65);
    let pad = rect.width() * 0.16;
    let gap = rect.width() * 0.10;
    let size = (rect.width() - pad * 2.0 - gap) * 0.5;
    let r = Rounding::same(size * 0.28);
    let s = Stroke::new(sw, color);

    for row in 0..2 {
        for col in 0..2 {
            let p = rect.min + Vec2::new(pad + (col as f32) * (size + gap), pad + (row as f32) * (size + gap));
            painter.rect_stroke(Rect::from_min_size(p, Vec2::splat(size)), r, s);
        }
    }
}

/// Crisp Lightning Bolt (Power & GPU)
pub fn draw_icon_power(painter: &egui::Painter, rect: Rect, color: Color32) {
    let sw = stroke_w(rect, 1.65);
    let c = rect.center();
    let w = rect.width() * 0.36;
    let h = rect.height() * 0.42;

    let pts = vec![
        Pos2::new(c.x + w * 0.18, c.y - h),
        Pos2::new(c.x - w * 0.85, c.y + h * 0.08),
        Pos2::new(c.x - w * 0.05, c.y + h * 0.08),
        Pos2::new(c.x - w * 0.22, c.y + h),
        Pos2::new(c.x + w * 0.88, c.y - h * 0.12),
        Pos2::new(c.x + w * 0.06, c.y - h * 0.12),
    ];
    painter.add(PathShape::closed_line(pts, Stroke::new(sw, color)));
}

/// 3-Blade Optical Turbine (Cooling Fans)
pub fn draw_icon_fan(painter: &egui::Painter, rect: Rect, color: Color32) {
    let sw = stroke_w(rect, 1.60);
    let c = rect.center();
    let r = rect.width() * 0.42;
    let hub_r = r * 0.22;

    painter.circle_stroke(c, hub_r, Stroke::new(sw, color));
    for deg in [-90.0f32, 30.0f32, 150.0f32] {
        let a0 = deg.to_radians();
        let a1 = (deg + 42.0).to_radians();
        let a2 = (deg + 70.0).to_radians();
        let pts = vec![
            c + Vec2::new(a0.cos(), a0.sin()) * hub_r,
            c + Vec2::new(a0.cos(), a0.sin()) * (r * 0.78),
            c + Vec2::new(a1.cos(), a1.sin()) * r,
            c + Vec2::new(a2.cos(), a2.sin()) * (r * 0.56),
            c + Vec2::new(a2.cos(), a2.sin()) * hub_r,
        ];
        painter.add(PathShape::line(pts, Stroke::new(sw, color)));
    }
}

/// Battery Capsule with Proportional Fill Bar
pub fn draw_icon_battery(painter: &egui::Painter, rect: Rect, color: Color32, pct: f32) {
    let sw = stroke_w(rect, 1.60);
    let c = rect.center();
    let w = rect.width() * 0.72;
    let h = rect.height() * 0.48;

    let body = Rect::from_center_size(c - Vec2::new(w * 0.05, 0.0), Vec2::new(w, h));
    painter.rect_stroke(body, Rounding::same(h * 0.28), Stroke::new(sw, color));

    // Terminal nub
    let cap_h = h * 0.42;
    let cap = Rect::from_min_size(
        Pos2::new(body.max.x + 1.4, c.y - cap_h * 0.5),
        Vec2::new((w * 0.10).max(1.5), cap_h),
    );
    painter.rect_filled(cap, Rounding::same(1.0), color);

    // Proportional bar
    let pad = (sw + 1.1).min(h * 0.28);
    let inner_w = (body.width() - pad * 2.0).max(0.0);
    let fill_w = (inner_w * (pct / 100.0).clamp(0.08, 1.0)).max(1.5);
    let bar = Rect::from_min_size(
        body.min + Vec2::new(pad, pad),
        Vec2::new(fill_w, (body.height() - pad * 2.0).max(1.5)),
    );
    painter.rect_filled(bar, Rounding::same(1.2), color);
}

/// Keyboard 4-Zone Outline Symbol
pub fn draw_icon_keyboard(painter: &egui::Painter, rect: Rect, color: Color32) {
    let sw = stroke_w(rect, 1.55);
    let c = rect.center();
    let body = Rect::from_center_size(c, Vec2::new(rect.width() * 0.84, rect.height() * 0.54));
    painter.rect_stroke(body, Rounding::same(3.2), Stroke::new(sw, color));

    let y_top = body.min.y + body.height() * 0.36;
    let y_bot = body.min.y + body.height() * 0.68;
    let pad_x = body.width() * 0.18;
    let span = body.width() - pad_x * 2.0;
    for i in 0..4 {
        let x = body.min.x + pad_x + (i as f32 / 3.0) * span;
        painter.circle_filled(Pos2::new(x, y_top), (sw * 0.55).max(0.9), color);
    }
    painter.line_segment(
        [Pos2::new(body.min.x + pad_x, y_bot), Pos2::new(body.max.x - pad_x, y_bot)],
        Stroke::new(sw * 0.9, color),
    );
}

/// Display Monitor Outline Symbol (OLED & Display)
pub fn draw_icon_display(painter: &egui::Painter, rect: Rect, color: Color32) {
    let sw = stroke_w(rect, 1.60);
    let c = rect.center();
    let w = rect.width() * 0.80;
    let h = rect.height() * 0.52;
    let screen = Rect::from_center_size(c - Vec2::new(0.0, h * 0.16), Vec2::new(w, h));
    painter.rect_stroke(screen, Rounding::same(3.0), Stroke::new(sw, color));
    let y_base = screen.max.y + h * 0.34;
    painter.line_segment(
        [Pos2::new(c.x, screen.max.y), Pos2::new(c.x, y_base)],
        Stroke::new(sw, color),
    );
    painter.line_segment(
        [Pos2::new(c.x - w * 0.24, y_base), Pos2::new(c.x + w * 0.24, y_base)],
        Stroke::new(sw, color),
    );
}

/// Thermometer Outline
pub fn draw_icon_thermometer(painter: &egui::Painter, rect: Rect, color: Color32) {
    let sw = stroke_w(rect, 1.55);
    let c = rect.center();
    let r_bulb = rect.width() * 0.20;
    let bulb_c = Pos2::new(c.x, rect.max.y - rect.height() * 0.28);
    let stem_top = rect.min.y + rect.height() * 0.14;
    let stem_w = rect.width() * 0.18;
    let stem = Rect::from_min_max(
        Pos2::new(c.x - stem_w * 0.5, stem_top),
        Pos2::new(c.x + stem_w * 0.5, bulb_c.y - r_bulb * 0.45),
    );
    painter.rect_stroke(stem, Rounding::same(stem_w * 0.5), Stroke::new(sw, color));
    painter.circle_stroke(bulb_c, r_bulb, Stroke::new(sw, color));
    painter.circle_filled(bulb_c, r_bulb * 0.42, color);
}

/// RAM Memory Outline
pub fn draw_icon_ram(painter: &egui::Painter, rect: Rect, color: Color32) {
    let sw = stroke_w(rect, 1.55);
    let c = rect.center();
    let body = Rect::from_center_size(c, Vec2::new(rect.width() * 0.84, rect.height() * 0.48));
    painter.rect_stroke(body, Rounding::same(2.6), Stroke::new(sw, color));
    for i in 0..3 {
        let x = body.min.x + body.width() * (0.26 + i as f32 * 0.24);
        painter.line_segment(
            [
                Pos2::new(x, body.min.y + body.height() * 0.28),
                Pos2::new(x, body.max.y - body.height() * 0.28),
            ],
            Stroke::new(sw * 1.15, color),
        );
    }
}

/// GPU Die Outline
pub fn draw_icon_gpu(painter: &egui::Painter, rect: Rect, color: Color32) {
    let sw = stroke_w(rect, 1.55);
    let c = rect.center();
    let outer = Rect::from_center_size(c, Vec2::splat(rect.width() * 0.64));
    painter.rect_stroke(outer, Rounding::same(3.0), Stroke::new(sw, color));
    let inner = Rect::from_center_size(c, Vec2::splat(rect.width() * 0.28));
    painter.rect_stroke(inner, Rounding::same(1.6), Stroke::new(sw * 0.9, color));
    for off in [-0.18f32, 0.18f32] {
        let d = rect.width() * off;
        let len = rect.width() * 0.10;
        painter.line_segment([Pos2::new(c.x + d, outer.min.y - len), Pos2::new(c.x + d, outer.min.y)], Stroke::new(sw * 0.85, color));
        painter.line_segment([Pos2::new(c.x + d, outer.max.y), Pos2::new(c.x + d, outer.max.y + len)], Stroke::new(sw * 0.85, color));
        painter.line_segment([Pos2::new(outer.min.x - len, c.y + d), Pos2::new(outer.min.x, c.y + d)], Stroke::new(sw * 0.85, color));
        painter.line_segment([Pos2::new(outer.max.x, c.y + d), Pos2::new(outer.max.x + len, c.y + d)], Stroke::new(sw * 0.85, color));
    }
}

/// Camera Privacy Outline Symbol
pub fn draw_icon_camera(painter: &egui::Painter, rect: Rect, color: Color32, active: bool) {
    let sw = stroke_w(rect, 1.55);
    let c = rect.center();
    let body = Rect::from_center_size(c, Vec2::new(rect.width() * 0.78, rect.height() * 0.54));
    painter.rect_stroke(body, Rounding::same(3.2), Stroke::new(sw, color));
    painter.circle_stroke(c, body.height() * 0.27, Stroke::new(sw, color));
    if !active {
        painter.line_segment(
            [body.left_top() + Vec2::new(-1.5, -1.5), body.right_bottom() + Vec2::new(1.5, 1.5)],
            Stroke::new(sw * 1.1, color),
        );
    }
}

/// Eco Leaf Outline (Quiet Profile)
pub fn draw_icon_leaf(painter: &egui::Painter, rect: Rect, color: Color32) {
    let sw = stroke_w(rect, 1.55);
    let c = rect.center();
    let r = rect.width() * 0.36;
    let pts = vec![
        c + Vec2::new(-r * 0.8, r * 0.8),
        c + Vec2::new(-r * 0.75, -r * 0.15),
        c + Vec2::new(r * 0.8, -r * 0.85),
        c + Vec2::new(r * 0.2, r * 0.75),
    ];
    painter.add(PathShape::closed_line(pts, Stroke::new(sw, color)));
    painter.line_segment(
        [c + Vec2::new(-r * 0.8, r * 0.8), c + Vec2::new(r * 0.38, -r * 0.38)],
        Stroke::new(sw * 0.8, color),
    );
}

/// Balanced Dial Outline
pub fn draw_icon_gauge(painter: &egui::Painter, rect: Rect, color: Color32) {
    let sw = stroke_w(rect, 1.55);
    let c = rect.center();
    let r = rect.width() * 0.38;
    painter.circle_stroke(c, r, Stroke::new(sw, color));
    painter.line_segment([c, c + Vec2::new(r * 0.56, -r * 0.52)], Stroke::new(sw, color));
    painter.circle_filled(c, (sw * 0.8).max(1.2), color);
}

/// Performance Flame Outline
pub fn draw_icon_flame(painter: &egui::Painter, rect: Rect, color: Color32) {
    let sw = stroke_w(rect, 1.55);
    let c = rect.center();
    let w = rect.width() * 0.34;
    let h = rect.height() * 0.42;
    let pts = vec![
        Pos2::new(c.x, c.y - h),
        Pos2::new(c.x + w * 0.72, c.y - h * 0.08),
        Pos2::new(c.x + w * 0.82, c.y + h * 0.56),
        Pos2::new(c.x, c.y + h),
        Pos2::new(c.x - w * 0.82, c.y + h * 0.56),
        Pos2::new(c.x - w * 0.62, c.y - h * 0.14),
    ];
    painter.add(PathShape::closed_line(pts, Stroke::new(sw, color)));
}

/// Equalizer Sliders Outline (Custom Profile)
pub fn draw_icon_sliders(painter: &egui::Painter, rect: Rect, color: Color32) {
    let sw = stroke_w(rect, 1.55);
    let c = rect.center();
    let hw = rect.width() * 0.38;
    let y1 = c.y - rect.height() * 0.20;
    let y2 = c.y + rect.height() * 0.20;
    painter.line_segment([Pos2::new(c.x - hw, y1), Pos2::new(c.x + hw, y1)], Stroke::new(sw, color));
    painter.circle_filled(Pos2::new(c.x - hw * 0.35, y1), sw * 1.35, color);
    painter.line_segment([Pos2::new(c.x - hw, y2), Pos2::new(c.x + hw, y2)], Stroke::new(sw, color));
    painter.circle_filled(Pos2::new(c.x + hw * 0.35, y2), sw * 1.35, color);
}

/// Precision Checkmark
pub fn draw_icon_check(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let p1 = center + Vec2::new(-size * 0.36, size * 0.02);
    let p2 = center + Vec2::new(-size * 0.08, size * 0.30);
    let p3 = center + Vec2::new(size * 0.38, -size * 0.28);
    let sw = (size * 0.16).max(1.5);
    painter.add(PathShape::line(vec![p1, p2, p3], Stroke::new(sw, color)));
}

/// Sun / Moon glyph for Light/Dark appearance switch
pub fn draw_icon_appearance(painter: &egui::Painter, rect: Rect, color: Color32, is_dark: bool) {
    let sw = stroke_w(rect, 1.45);
    let c = rect.center();
    let r = rect.width() * 0.26;
    if is_dark {
        // Minimal crescent moon
        let pts: Vec<Pos2> = (0..=14)
            .map(|i| {
                let a = (40.0 + i as f32 * 18.0).to_radians();
                c + Vec2::new(a.cos(), a.sin()) * (r * 1.25)
            })
            .collect();
        painter.add(PathShape::line(pts, Stroke::new(sw, color)));
    } else {
        painter.circle_stroke(c, r * 0.85, Stroke::new(sw, color));
        for i in 0..8 {
            let a = (i as f32 * 45.0).to_radians();
            let dir = Vec2::new(a.cos(), a.sin());
            painter.line_segment([c + dir * (r * 1.35), c + dir * (r * 1.72)], Stroke::new(sw * 0.85, color));
        }
    }
}

/// Layered Neutral Crystal Legion Emblem (mirrors desktop/legion-space.svg)
pub fn draw_glass_emblem(painter: &egui::Painter, center: Pos2, radius: f32, is_dark: bool) {
    let ring_col = if is_dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 58)
    } else {
        Color32::from_rgba_unmultiplied(0, 0, 0, 42)
    };
    let star_col = if is_dark {
        Color32::from_rgba_unmultiplied(248, 250, 252, 238)
    } else {
        Color32::from_rgba_unmultiplied(18, 20, 24, 228)
    };
    let rim_col = if is_dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 92)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 210)
    };

    // Subtle concentric optical rings (no saturated tints)
    painter.circle_stroke(center, radius * 0.94, Stroke::new(1.0_f32, ring_col));
    painter.circle_stroke(center, radius * 0.72, Stroke::new(1.0_f32, rim_col));

    // Bold 3-spoke Legion crystal star
    let spoke_w = (radius * 0.14).max(2.0);
    for deg in [-90.0f32, 30.0f32, 150.0f32] {
        let a = deg.to_radians();
        let start = center + Vec2::new(a.cos(), a.sin()) * (radius * 0.24);
        let end = center + Vec2::new(a.cos(), a.sin()) * (radius * 0.80);
        painter.line_segment([start, end], Stroke::new(spoke_w, star_col));
        painter.circle_filled(end, spoke_w * 0.45, star_col);
    }

    // Hollow central crystal hub
    painter.circle_stroke(center, radius * 0.21, Stroke::new((radius * 0.08).max(1.3), star_col));
}
