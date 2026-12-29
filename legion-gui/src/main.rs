mod glass_gl;
mod icons;
mod motion;
mod telemetry;
mod theme;
mod views;
mod wayland_blur;
mod widgets;

use eframe::egui::{self, Color32, Key, Margin, Pos2, Rect, RichText, Rounding, Stroke, Vec2, ViewportCommand};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use glass_gl::GlassRenderer;
use icons::*;
use motion::{detect_dark_appearance, detect_reduce_motion, Spring};
use telemetry::*;
use theme::*;
use views::lighting::LightingState;
use views::power::PowerSliders;
use wayland_blur::WaylandBlur;
use widgets::{AnimState, GlassBatch};

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum AppTab {
    Dashboard,
    CustomMode,
    Oled,
    Cooling,
    Battery,
    Lighting,
}

impl AppTab {
    const ALL: [(AppTab, &'static str, u8); 6] = [
        (AppTab::Dashboard, "Dashboard", 1),
        (AppTab::CustomMode, "Power & GPU", 2),
        (AppTab::Oled, "Display & OLED", 6),
        (AppTab::Cooling, "Cooling Fans", 3),
        (AppTab::Battery, "Battery & Care", 4),
        (AppTab::Lighting, "Keyboard RGB", 5),
    ];

    fn index(self) -> usize {
        match self {
            AppTab::Dashboard => 0,
            AppTab::CustomMode => 1,
            AppTab::Oled => 2,
            AppTab::Cooling => 3,
            AppTab::Battery => 4,
            AppTab::Lighting => 5,
        }
    }

    fn title(self) -> &'static str {
        Self::ALL[self.index()].1
    }
}

pub struct LegionSpaceApp {
    state: AppStateSnapshot,
    rx: Receiver<AppStateSnapshot>,
    current_tab: AppTab,
    status_msg: Option<(String, bool, Instant)>,

    // Optical glass engine, Wayland wide blur & spring animations
    glass: GlassRenderer,
    wayland_blur: Option<WaylandBlur>,
    appearance: Appearance,
    reduce_transparency: bool,
    reduce_motion: bool,
    anims: AnimState,
    nav_glider_y: Spring,
    tab_slide_x: Spring,

    // Subview persistent state
    power_sliders: PowerSliders,
    slider_fan_rpm: u32,
    lighting_state: LightingState,
}

impl LegionSpaceApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_system_fonts(&cc.egui_ctx);
        let (rx, initial) = start_telemetry_thread(cc.egui_ctx.clone());
        let wayland_blur = WaylandBlur::try_new(cc);

        let appearance = if detect_dark_appearance() {
            Appearance::Dark
        } else {
            Appearance::Light
        };
        let reduce_motion = detect_reduce_motion();

        let power_sliders = PowerSliders::from_snapshot(&initial);
        let slider_fan_rpm = initial
            .fans
            .as_ref()
            .and_then(|f| f.fans.first())
            .map(|f| if f.target_rpm > 0 { f.target_rpm } else { f.current_rpm.max(f.min_rpm) })
            .unwrap_or(2400);
        let lighting_state = LightingState::from_snapshot(&initial);

        Self {
            state: initial,
            rx,
            current_tab: AppTab::Dashboard,
            status_msg: None,
            glass: GlassRenderer::new(),
            wayland_blur,
            appearance,
            reduce_transparency: false,
            reduce_motion,
            anims: AnimState::default(),
            nav_glider_y: Spring::settled(0.0),
            tab_slide_x: Spring::settled(0.0),
            power_sliders,
            slider_fan_rpm,
            lighting_state,
        }
    }

    fn notify(&mut self, text: impl Into<String>, is_error: bool) {
        self.status_msg = Some((text.into(), is_error, Instant::now()));
    }

    fn theme(&self) -> GlassTheme {
        GlassTheme::build(self.appearance, self.reduce_transparency, self.reduce_motion)
    }

    fn configure_visuals(&self, ctx: &egui::Context, t: GlassTheme) {
        let mut visuals = if self.appearance == Appearance::Dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.override_text_color = Some(t.ink_primary);
        visuals.panel_fill = Color32::TRANSPARENT;
        visuals.window_fill = Color32::TRANSPARENT;
        visuals.faint_bg_color = Color32::TRANSPARENT;
        visuals.extreme_bg_color = if t.reduce_transparency {
            t.opaque_stage
        } else {
            Color32::from_rgba_unmultiplied(12, 13, 16, 190)
        };
        visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
        visuals.widgets.noninteractive.rounding = Rounding::same(CARD_RADIUS);
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.inactive.bg_fill = if t.reduce_transparency {
            t.opaque_capsule
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 22)
        };
        visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        visuals.widgets.hovered.bg_fill = if t.reduce_transparency {
            t.opaque_capsule_active
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 38)
        };
        visuals.widgets.active.bg_stroke = Stroke::NONE;
        visuals.selection.bg_fill = if self.appearance == Appearance::Dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 58)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 38)
        };
        visuals.selection.stroke = Stroke::new(1.0_f32, t.ink_primary);
        ctx.set_visuals(visuals);
    }
}

impl eframe::App for LegionSpaceApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.reduce_transparency || self.glass.is_failed() {
            let c = self.theme().opaque_stage;
            [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0]
        } else {
            // Transparent compositor stage (alpha = 0) for live Wayland Apple blur
            [0.0, 0.0, 0.0, 0.0]
        }
    }

    fn on_exit(&mut self, gl: Option<&glow::Context>) {
        if let Some(gl) = gl {
            self.glass.destroy(gl);
        }
        // Drop WaylandBlur cleanly before window teardown
        self.wayland_blur = None;
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(new_state) = self.rx.try_recv() {
            self.state = new_state;
        }

        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Q)) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.status_msg = None;
        }

        let dt = ctx.input(|i| i.unstable_dt).clamp(0.0, 0.05);
        let scale = ctx.pixels_per_point();
        let screen_rect = ctx.screen_rect();
        let screen_h_px = screen_rect.height() * scale;
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        let t = self.theme();

        self.anims.begin_frame(dt);
        self.configure_visuals(ctx, t);

        // Floating concentric squircle sheets
        let sidebar_sheet = Rect::from_min_max(
            Pos2::new(screen_rect.min.x + WINDOW_INSET, screen_rect.min.y + WINDOW_INSET),
            Pos2::new(screen_rect.min.x + WINDOW_INSET + SIDEBAR_WIDTH, screen_rect.max.y - WINDOW_INSET),
        );
        let main_sheet = Rect::from_min_max(
            Pos2::new(sidebar_sheet.max.x + WINDOW_INSET, screen_rect.min.y + WINDOW_INSET),
            Pos2::new(screen_rect.max.x - WINDOW_INSET, screen_rect.max.y - WINDOW_INSET),
        );

        // Sync native Wayland compositor wide Apple blur to exact squircle sheets
        // (Zero Wayland traffic when window dimensions & transparency toggle stay unchanged)
        if let Some(wb) = &mut self.wayland_blur {
            let blur_enabled = !self.reduce_transparency && !self.glass.is_failed();
            wb.sync_regions(
                &[
                    (sidebar_sheet, SHEET_RADIUS, SQUIRCLE_SHEET),
                    (main_sheet, SHEET_RADIUS, SQUIRCLE_SHEET),
                ],
                blur_enabled,
            );
        }

        // LAYER 0: Large structural squircle sheets floating above live compositor Apple blur
        let bg_painter = ctx.layer_painter(egui::LayerId::background());
        let l0_slot = bg_painter.add(egui::Shape::Noop);
        let mut l0_batch = GlassBatch::new(t, &self.glass, &mut self.anims, screen_h_px, scale, pointer);
        l0_batch.push_sheet(sidebar_sheet);
        l0_batch.push_sheet(main_sheet);
        l0_batch.flush_into(&bg_painter, l0_slot, screen_rect);

        if self.tab_slide_x.step_smooth(0.0, dt, self.reduce_motion) {
            self.anims.any_animating = true;
        }
        let slide_offset = self.tab_slide_x.x;

        // LAYER 1: Floating Sidebar with spring-gliding refractive selection capsule
        let side_inner = sidebar_sheet.shrink2(Vec2::new(12.0, 16.0));
        egui::Area::new(egui::Id::new("glass_sidebar_area"))
            .fixed_pos(side_inner.min)
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                ui.set_clip_rect(sidebar_sheet);
                ui.set_min_size(side_inner.size());
                ui.set_max_size(side_inner.size());

                let l1_slot = ui.painter().add(egui::Shape::Noop);
                let mut l1_batch = GlassBatch::new(t, &self.glass, &mut self.anims, screen_h_px, scale, pointer);

                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        let (emblem_rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), egui::Sense::hover());
                        draw_glass_emblem(ui.painter(), emblem_rect.center(), 16.0, self.appearance == Appearance::Dark);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Legion Space").size(15.5).strong().color(t.ink_primary));
                            ui.label(RichText::new("Liquid Glass").size(10.5).color(t.ink_muted));
                        });
                    });

                    ui.add_space(20.0);

                    let nav_top = ui.cursor().min.y;
                    let row_gap = 4.0;
                    let row_step = NAV_ROW_HEIGHT + row_gap;
                    let target_y = nav_top + (self.current_tab.index() as f32) * row_step;
                    if (self.nav_glider_y.x - nav_top).abs() > 800.0 || self.nav_glider_y.x == 0.0 {
                        self.nav_glider_y.snap(target_y);
                    } else if self.nav_glider_y.step_snappy(target_y, dt, self.reduce_motion) {
                        l1_batch.anims.any_animating = true;
                    }

                    let glider_rect = Rect::from_min_size(
                        Pos2::new(side_inner.min.x, self.nav_glider_y.x),
                        Vec2::new(side_inner.width(), NAV_ROW_HEIGHT),
                    );
                    l1_batch.push_capsule(glider_rect, true, false, false);

                    for (tab, title, icon_kind) in AppTab::ALL {
                        let is_active = self.current_tab == tab;
                        let (rect, resp) = ui.allocate_exact_size(
                            Vec2::new(side_inner.width(), NAV_ROW_HEIGHT),
                            egui::Sense::click(),
                        );

                        if resp.clicked() || (resp.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space))) {
                            if self.current_tab != tab {
                                let dir = if tab.index() > self.current_tab.index() { 14.0 } else { -14.0 };
                                self.current_tab = tab;
                                if !self.reduce_motion {
                                    self.tab_slide_x.snap(dir);
                                }
                            }
                        }

                        if !is_active && resp.hovered() {
                            l1_batch.push_capsule(rect, false, true, false);
                        }

                        let fg = if is_active { t.ink_primary } else { t.ink_secondary };
                        let icon_box = Rect::from_center_size(
                            Pos2::new(rect.min.x + 20.0, rect.center().y),
                            Vec2::splat(17.0),
                        );
                        match icon_kind {
                            1 => draw_icon_dashboard(ui.painter(), icon_box, fg),
                            2 => draw_icon_power(ui.painter(), icon_box, fg),
                            3 => draw_icon_fan(ui.painter(), icon_box, fg),
                            4 => draw_icon_battery(ui.painter(), icon_box, fg, 80.0),
                            5 => draw_icon_keyboard(ui.painter(), icon_box, fg),
                            _ => draw_icon_display(ui.painter(), icon_box, fg),
                        }
                        ui.painter().text(
                            Pos2::new(rect.min.x + 40.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            title,
                            egui::FontId::proportional(13.0),
                            fg,
                        );
                        if resp.has_focus() {
                            ui.painter().rect_stroke(
                                rect.expand(1.5),
                                Rounding::same(NAV_ROW_HEIGHT * 0.5),
                                Stroke::new(1.4_f32, t.focus_ring),
                            );
                        }

                        ui.add_space(row_gap);
                    }

                    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                        ui.horizontal(|ui| {
                            let is_dark = self.appearance == Appearance::Dark;
                            let (ar, aresp) = ui.allocate_exact_size(Vec2::new(36.0, 28.0), egui::Sense::click());
                            l1_batch.push_capsule(ar, false, aresp.hovered(), aresp.is_pointer_button_down_on());
                            draw_icon_appearance(ui.painter(), ar.shrink(6.0), t.glyph_primary, is_dark);
                            if aresp.on_hover_text(if is_dark { "Switch to Light Glass" } else { "Switch to Dark Glass" }).clicked() {
                                self.appearance = if is_dark { Appearance::Light } else { Appearance::Dark };
                            }

                            ui.add_space(4.0);
                            if widgets::glass_button(
                                ui,
                                &mut l1_batch,
                                "tog_rt",
                                if self.reduce_transparency { "Opaque" } else { "Glass" },
                                72.0,
                                self.reduce_transparency,
                                None,
                            ) {
                                self.reduce_transparency = !self.reduce_transparency;
                            }

                            ui.add_space(4.0);
                            if widgets::glass_button(
                                ui,
                                &mut l1_batch,
                                "tog_rm",
                                if self.reduce_motion { "Still" } else { "Motion" },
                                72.0,
                                self.reduce_motion,
                                None,
                            ) {
                                self.reduce_motion = !self.reduce_motion;
                            }
                        });

                        ui.add_space(8.0);

                        widgets::glass_card(ui, &mut l1_batch, 10.0, 14.0, |ui, _batch| {
                            ui.label(RichText::new(&self.state.dmi.product_version).size(11.0).strong().color(t.ink_primary));
                            ui.label(RichText::new(&self.state.fmt.bios_sync_str).size(10.0).color(t.ink_muted));
                            if let Some(wb) = &self.wayland_blur {
                                let blur_lbl = if self.reduce_transparency {
                                    "Backdrop: Opaque fallback".to_owned()
                                } else {
                                    format!("Blur: {}", wb.backend_name())
                                };
                                ui.label(RichText::new(blur_lbl).size(9.5).color(t.ink_muted));
                            }
                        });

                        ui.add_space(6.0);

                        if let Some(th) = &self.state.thermal {
                            let dot = match th.active_mode.as_str() {
                                "quiet" => t.dot_quiet,
                                "performance" | "max-power" => t.dot_perf,
                                "custom" => t.dot_custom,
                                _ => t.dot_balanced,
                            };
                            widgets::glass_pill_badge(ui, &mut l1_batch, &th.power_led_color, Some(dot));
                        }
                    });
                });

                l1_batch.flush_into(ui.painter(), l1_slot, sidebar_sheet);
            });

        // LAYER 2: Main Content Sheet — scrolled cards flow under the floating glass header bar!
        let main_inner = main_sheet.shrink2(Vec2::new(20.0, 14.0));
        let mut next_toast: Option<(String, bool)> = None;

        egui::Area::new(egui::Id::new("glass_main_area"))
            .fixed_pos(main_inner.min)
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                ui.set_clip_rect(main_sheet);
                ui.set_min_size(main_inner.size());
                ui.set_max_size(main_inner.size());

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let clip = ui.clip_rect();
                        // Leave breathing room beneath the floating refractive header bar at scroll=0
                        ui.add_space(56.0 + slide_offset.abs() * 0.25);

                        let l2_slot = ui.painter().add(egui::Shape::Noop);
                        let mut l2_batch = GlassBatch::new(t, &self.glass, &mut self.anims, screen_h_px, scale, pointer);
                        let mut notify_fn = |msg: String| {
                            let is_err = msg.starts_with("Error:") || msg.starts_with("Failed");
                            next_toast = Some((msg, is_err));
                        };

                        match self.current_tab {
                            AppTab::Dashboard => views::dashboard::render_dashboard(ui, &mut l2_batch, &mut self.state, &mut notify_fn),
                            AppTab::CustomMode => views::power::render_power(ui, &mut l2_batch, &mut self.state, &mut self.power_sliders, &mut notify_fn),
                            AppTab::Oled => views::oled::render_oled(ui, &mut l2_batch, &mut self.state, &mut notify_fn),
                            AppTab::Cooling => views::cooling::render_cooling(ui, &mut l2_batch, &mut self.state, &mut self.slider_fan_rpm, &mut notify_fn),
                            AppTab::Battery => views::battery::render_battery(ui, &mut l2_batch, &mut self.state, &mut notify_fn),
                            AppTab::Lighting => views::lighting::render_lighting(ui, &mut l2_batch, &mut self.state, &mut self.lighting_state, &mut notify_fn),
                        }

                        l2_batch.flush_into(ui.painter(), l2_slot, clip);
                    });
            });

        // LAYER 3: Floating Refractive Liquid Glass Top Header Bar
        // Rendered AFTER ScrollArea so cards, gauges, and numbers visibly blur (Dual-Kawase)
        // and bend optically (Snell's Law IOR 1.48) as they scroll right underneath!
        let hdr_rect = Rect::from_min_size(
            Pos2::new(main_inner.min.x, main_sheet.min.y + 12.0),
            Vec2::new(main_inner.width(), 40.0),
        );
        egui::Area::new(egui::Id::new("glass_floating_header"))
            .fixed_pos(hdr_rect.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_clip_rect(hdr_rect.expand(24.0));
                ui.set_min_size(hdr_rect.size());
                ui.set_max_size(hdr_rect.size());

                let slot = ui.painter().add(egui::Shape::Noop);
                let mut hb = GlassBatch::new(t, &self.glass, &mut self.anims, screen_h_px, scale, pointer);
                hb.push_lens_bar(hdr_rect);

                ui.horizontal_centered(|ui| {
                    ui.add_space(16.0);
                    ui.label(
                        RichText::new(self.current_tab.title())
                            .size(13.5)
                            .strong()
                            .color(t.ink_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(10.0);
                        let blur_dot = if self.wayland_blur.is_some() && !self.reduce_transparency {
                            t.dot_ok
                        } else {
                            t.ink_muted
                        };
                        let chip_txt = if self.reduce_transparency {
                            "Opaque"
                        } else if self.wayland_blur.is_some() {
                            "Apple Blur · Live"
                        } else {
                            "Local Blur · Live"
                        };
                        widgets::glass_pill_badge(ui, &mut hb, chip_txt, Some(blur_dot));
                        ui.add_space(6.0);
                        widgets::glass_pill_badge(ui, &mut hb, &self.state.fmt.gpu_power_str, None);
                        ui.add_space(6.0);
                        widgets::glass_pill_badge(ui, &mut hb, &self.state.fmt.cpu_temp_badge, None);
                    });
                });

                hb.flush_into(ui.painter(), slot, hdr_rect.expand(24.0));
            });

        if let Some((msg, is_err)) = next_toast {
            self.notify(msg, is_err);
        }

        // LAYER 4: Floating Neutral Toast Capsule (Dual-Kawase + Snell lens over page!)
        let mut toast_wait: Option<Duration> = None;
        if let Some((msg, is_err, time)) = self.status_msg.clone() {
            let timeout = if is_err { Duration::from_secs(7) } else { Duration::from_secs(4) };
            let elapsed = time.elapsed();
            if elapsed < timeout {
                toast_wait = Some(timeout - elapsed);
                let dot_col = if is_err { t.dot_err } else { t.dot_ok };
                egui::Area::new(egui::Id::new("glass_toast"))
                    .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(SIDEBAR_WIDTH * 0.5, -24.0))
                    .order(egui::Order::Tooltip)
                    .show(ctx, |ui| {
                        let slot = ui.painter().add(egui::Shape::Noop);
                        let mut tb = GlassBatch::new(t, &self.glass, &mut self.anims, screen_h_px, scale, pointer);
                        let frame = egui::Frame::none().inner_margin(Margin::symmetric(16.0, 9.0));
                        let out = frame.show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (dr, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                                ui.painter().circle_filled(dr.center(), 3.0, dot_col);
                                ui.label(RichText::new(&msg).size(12.5).strong().color(t.ink_primary));
                            });
                        });
                        let rect = out.response.rect;
                        tb.push_lens_overlay(rect, true);
                        tb.flush_into(ui.painter(), slot, rect.expand(24.0));
                        if ui.interact(rect, egui::Id::new("glass_toast_click"), egui::Sense::click()).clicked() {
                            self.status_msg = None;
                        }
                    });
            } else {
                self.status_msg = None;
            }
        }

        // Strict zero-idle repainting: schedule next frame ONLY if a spring moves or toast expires
        if self.anims.any_animating {
            ctx.request_repaint();
        } else if let Some(wait) = toast_wait {
            ctx.request_repaint_after(wait);
        }
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Legion Space")
            .with_app_id("legionspace")
            .with_transparent(true)
            .with_inner_size([1160.0, 780.0])
            .with_min_inner_size([920.0, 620.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Legion Space",
        options,
        Box::new(|cc| Ok(Box::new(LegionSpaceApp::new(cc)))),
    )
}
