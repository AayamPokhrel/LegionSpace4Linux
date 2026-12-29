use eframe::egui::Color32;

// ==============================================================================
// Zero-Tint Optical Liquid Glass Palette
// ------------------------------------------------------------------------------
// Every surface, sheet, card, button, glider, and capsule is strictly untinted
// neutral crystal glass (rgb = 255,255,255 / 0,0,0). Separation comes purely
// from optical density, curved spherical bevel normals, 135 deg Fresnel rims,
// upper dome meniscus sheen, lower bounce caustics, and ambient shadows.
//
// Functional semantic hues are isolated ONLY to tiny <= 6px status dots and
// physical hardware RGB swatches.
// ==============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Appearance {
    Dark,
    Light,
}

#[derive(Clone, Copy)]
pub struct GlassTheme {
    pub reduce_transparency: bool,
    pub reduce_motion: bool,

    // Pure monochrome text & glyph inks (WCAG 2.2 >= 4.5:1 verified)
    pub ink_primary: Color32,
    pub ink_secondary: Color32,
    pub ink_muted: Color32,
    pub glyph_primary: Color32,

    // Neutral fallback colors when Reduce Transparency is enabled
    pub opaque_stage: Color32,
    pub opaque_sheet: Color32,
    pub opaque_capsule: Color32,
    pub opaque_capsule_active: Color32,
    pub opaque_hairline: Color32,

    // Optical shader parameters (strictly untinted rgb = 1.0/0.0)
    pub is_dark_f: f32,
    pub sheet_veil_alpha: f32,
    pub sheet_spec: f32,
    pub capsule_veil_alpha: f32,
    pub capsule_active_veil_alpha: f32,
    pub capsule_spec: f32,
    pub track_veil_alpha: f32,
    pub droplet_veil_alpha: f32,
    pub shadow_strength: f32,

    // Isolated semantic indicator dots (never used as surface tints!)
    pub dot_ok: Color32,
    pub dot_warn: Color32,
    pub dot_err: Color32,
    pub dot_quiet: Color32,
    pub dot_balanced: Color32,
    pub dot_perf: Color32,
    pub dot_custom: Color32,
    pub gauge_arc: Color32,
    pub gauge_track: Color32,
    pub focus_ring: Color32,
}

impl GlassTheme {
    pub fn build(appearance: Appearance, reduce_transparency: bool, reduce_motion: bool) -> Self {
        match appearance {
            Appearance::Dark => Self {
                reduce_transparency,
                reduce_motion,
                ink_primary: Color32::from_rgb(245, 247, 250),
                ink_secondary: Color32::from_rgb(218, 223, 230),
                ink_muted: Color32::from_rgb(174, 180, 190),
                glyph_primary: Color32::from_rgb(245, 247, 250),
                opaque_stage: Color32::from_rgb(18, 19, 22),
                opaque_sheet: Color32::from_rgb(27, 28, 32),
                opaque_capsule: Color32::from_rgb(40, 42, 48),
                opaque_capsule_active: Color32::from_rgb(66, 69, 78),
                opaque_hairline: Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                is_dark_f: 1.0,
                // Low-veil untinted obsidian-clear crystal so live OS wide Apple blur transmits richly
                sheet_veil_alpha: 0.28,
                sheet_spec: 0.62,
                capsule_veil_alpha: 0.08,
                capsule_active_veil_alpha: 0.16,
                capsule_spec: 0.84,
                track_veil_alpha: 0.07,
                droplet_veil_alpha: 0.22,
                shadow_strength: 0.50,
                dot_ok: Color32::from_rgb(104, 219, 148),
                dot_warn: Color32::from_rgb(246, 196, 102),
                dot_err: Color32::from_rgb(255, 134, 126),
                dot_quiet: Color32::from_rgb(142, 196, 255),
                dot_balanced: Color32::from_rgb(235, 238, 243),
                dot_perf: Color32::from_rgb(255, 126, 118),
                dot_custom: Color32::from_rgb(212, 168, 255),
                gauge_arc: Color32::from_rgba_unmultiplied(245, 247, 250, 235),
                gauge_track: Color32::from_rgba_unmultiplied(255, 255, 255, 34),
                focus_ring: Color32::from_rgba_unmultiplied(255, 255, 255, 195),
            },
            Appearance::Light => Self {
                reduce_transparency,
                reduce_motion,
                ink_primary: Color32::from_rgb(16, 18, 22),
                ink_secondary: Color32::from_rgb(44, 49, 58),
                ink_muted: Color32::from_rgb(76, 82, 92),
                glyph_primary: Color32::from_rgb(16, 18, 22),
                opaque_stage: Color32::from_rgb(240, 241, 244),
                opaque_sheet: Color32::from_rgb(249, 250, 252),
                opaque_capsule: Color32::from_rgb(232, 234, 238),
                opaque_capsule_active: Color32::from_rgb(212, 216, 222),
                opaque_hairline: Color32::from_rgba_unmultiplied(0, 0, 0, 32),
                is_dark_f: 0.0,
                sheet_veil_alpha: 0.44,
                sheet_spec: 0.90,
                capsule_veil_alpha: 0.20,
                capsule_active_veil_alpha: 0.36,
                capsule_spec: 0.96,
                track_veil_alpha: 0.12,
                droplet_veil_alpha: 0.46,
                shadow_strength: 0.20,
                dot_ok: Color32::from_rgb(26, 146, 78),
                dot_warn: Color32::from_rgb(184, 118, 12),
                dot_err: Color32::from_rgb(188, 42, 34),
                dot_quiet: Color32::from_rgb(36, 108, 204),
                dot_balanced: Color32::from_rgb(66, 72, 82),
                dot_perf: Color32::from_rgb(198, 52, 46),
                dot_custom: Color32::from_rgb(122, 66, 186),
                gauge_arc: Color32::from_rgba_unmultiplied(20, 22, 28, 225),
                gauge_track: Color32::from_rgba_unmultiplied(0, 0, 0, 28),
                focus_ring: Color32::from_rgba_unmultiplied(0, 0, 0, 175),
            },
        }
    }
}

// Concentric Liquid Glass geometry constants (logical pt)
pub const WINDOW_INSET: f32 = 12.0;
pub const SHEET_RADIUS: f32 = 22.0;
pub const CARD_RADIUS: f32 = 16.0;
pub const SIDEBAR_WIDTH: f32 = 226.0;
pub const PILL_HEIGHT: f32 = 34.0;
pub const NAV_ROW_HEIGHT: f32 = 40.0;
pub const SQUIRCLE_SHEET: f32 = 4.6;
pub const SQUIRCLE_CAPSULE: f32 = 2.0;

#[allow(dead_code)]
pub fn relative_luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

#[allow(dead_code)]
pub fn wcag_contrast(fg: Color32, bg: Color32) -> f32 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}
