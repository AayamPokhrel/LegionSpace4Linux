// ==============================================================================
// Wayland Compositor Wide-Area Apple Blur Integration
// ------------------------------------------------------------------------------
// Uses the standardized `ext_background_effect_manager_v1` protocol (supported
// natively on GNOME Shell 51+ / Mutter, KDE Plasma / KWin, and COSMIC) with
// fallback to `org_kde_kwin_blur_manager` for older KWin compositors.
//
// - Attaches to winit's foreign wl_display via a DEDICATED wl_event_queue so
//   winit's own Wayland dispatch is never touched or stalled.
// - Slices rounded squircle sheets (p = 4.6) into horizontal wl_region strips
//   so transparent gutters and rounded corners stay razor-clear without blur halos.
// - Caches the last geometry + enabled state so Wayland traffic is ZERO on idle.
// ==============================================================================

#[cfg(target_os = "linux")]
mod imp {
    use eframe::egui::Rect;
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    use wayland_backend::client::ObjectId;
    use wayland_backend::sys::client::Backend;
    use wayland_client::protocol::{
        wl_compositor::WlCompositor,
        wl_region::WlRegion,
        wl_registry::{Event as RegistryEvent, WlRegistry},
        wl_surface::WlSurface,
    };
    use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
    use wayland_protocols::ext::background_effect::v1::client::{
        ext_background_effect_manager_v1::{Capability, Event as EffectMgrEvent, ExtBackgroundEffectManagerV1},
        ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
    };
    use wayland_protocols_plasma::blur::client::{
        org_kde_kwin_blur::OrgKdeKwinBlur,
        org_kde_kwin_blur_manager::OrgKdeKwinBlurManager,
    };

    struct BlurState {
        compositor: Option<WlCompositor>,
        ext_mgr: Option<ExtBackgroundEffectManagerV1>,
        kwin_mgr: Option<OrgKdeKwinBlurManager>,
        ext_blur_capable: bool,
    }

    impl Dispatch<WlRegistry, ()> for BlurState {
        fn event(
            state: &mut Self,
            registry: &WlRegistry,
            event: RegistryEvent,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let RegistryEvent::Global { name, interface, version } = event {
                match interface.as_str() {
                    "wl_compositor" if state.compositor.is_none() => {
                        state.compositor = Some(registry.bind(name, version.min(6), qh, ()));
                    }
                    "ext_background_effect_manager_v1" if state.ext_mgr.is_none() => {
                        state.ext_mgr = Some(registry.bind(name, version.min(1), qh, ()));
                    }
                    "org_kde_kwin_blur_manager" if state.kwin_mgr.is_none() => {
                        state.kwin_mgr = Some(registry.bind(name, version.min(1), qh, ()));
                    }
                    _ => {}
                }
            }
        }
    }

    impl Dispatch<WlCompositor, ()> for BlurState {
        fn event(_: &mut Self, _: &WlCompositor, _: <WlCompositor as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }

    impl Dispatch<WlRegion, ()> for BlurState {
        fn event(_: &mut Self, _: &WlRegion, _: <WlRegion as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }

    impl Dispatch<WlSurface, ()> for BlurState {
        fn event(_: &mut Self, _: &WlSurface, _: <WlSurface as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }

    impl Dispatch<ExtBackgroundEffectManagerV1, ()> for BlurState {
        fn event(
            state: &mut Self,
            _: &ExtBackgroundEffectManagerV1,
            event: EffectMgrEvent,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let EffectMgrEvent::Capabilities { flags } = event {
                if let wayland_client::WEnum::Value(caps) = flags {
                    state.ext_blur_capable = caps.contains(Capability::Blur);
                }
            }
        }
    }

    impl Dispatch<ExtBackgroundEffectSurfaceV1, ()> for BlurState {
        fn event(_: &mut Self, _: &ExtBackgroundEffectSurfaceV1, _: <ExtBackgroundEffectSurfaceV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }

    impl Dispatch<OrgKdeKwinBlurManager, ()> for BlurState {
        fn event(_: &mut Self, _: &OrgKdeKwinBlurManager, _: <OrgKdeKwinBlurManager as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }

    impl Dispatch<OrgKdeKwinBlur, ()> for BlurState {
        fn event(_: &mut Self, _: &OrgKdeKwinBlur, _: <OrgKdeKwinBlur as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }

    enum EffectSurface {
        Ext(ExtBackgroundEffectSurfaceV1),
        Kwin(OrgKdeKwinBlur),
    }

    pub struct WaylandBlur {
        conn: Connection,
        eq: EventQueue<BlurState>,
        state: BlurState,
        effect: EffectSurface,
        last_key: Option<(bool, Vec<[i32; 6]>)>,
        backend_name: &'static str,
    }

    impl WaylandBlur {
        pub fn try_new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
            let disp = cc.display_handle().ok()?;
            let win = cc.window_handle().ok()?;
            let (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(w)) = (disp.as_raw(), win.as_raw()) else {
                return None;
            };

            let backend = unsafe { Backend::from_foreign_display(d.display.as_ptr() as *mut _) };
            let conn = Connection::from_backend(backend);
            let mut eq = conn.new_event_queue::<BlurState>();
            let qh = eq.handle();

            let mut state = BlurState {
                compositor: None,
                ext_mgr: None,
                kwin_mgr: None,
                ext_blur_capable: false,
            };

            let _registry = conn.display().get_registry(&qh, ());
            if eq.roundtrip(&mut state).is_err() {
                return None;
            }
            // Second roundtrip delivers initial `capabilities` event from ext_background_effect_manager_v1
            if state.ext_mgr.is_some() {
                let _ = eq.roundtrip(&mut state);
            }

            let compositor = state.compositor.as_ref()?;
            let surface_id = unsafe { ObjectId::from_ptr(WlSurface::interface(), w.surface.as_ptr() as *mut _) }.ok()?;
            let wl_surface = WlSurface::from_id(&conn, surface_id).ok()?;

            let _ = compositor;
            let (effect, backend_name) = if let Some(mgr) = &state.ext_mgr {
                if state.ext_blur_capable {
                    (
                        EffectSurface::Ext(mgr.get_background_effect(&wl_surface, &qh, ())),
                        "ext-background-effect-v1",
                    )
                } else if let Some(kwin) = &state.kwin_mgr {
                    (
                        EffectSurface::Kwin(kwin.create(&wl_surface, &qh, ())),
                        "org_kde_kwin_blur",
                    )
                } else {
                    return None;
                }
            } else if let Some(kwin) = &state.kwin_mgr {
                (
                    EffectSurface::Kwin(kwin.create(&wl_surface, &qh, ())),
                    "org_kde_kwin_blur",
                )
            } else {
                return None;
            };

            let _ = conn.flush();
            Some(Self {
                conn,
                eq,
                state,
                effect,
                last_key: None,
                backend_name,
            })
        }

        #[inline]
        pub fn backend_name(&self) -> &'static str {
            self.backend_name
        }

        /// Update compositor blur region to match floating rounded squircle sheets.
        /// No-ops completely when geometry and enabled state are unchanged.
        pub fn sync_regions(&mut self, rects: &[(Rect, f32, f32)], enabled: bool) {
            let key_rects: Vec<[i32; 6]> = if enabled {
                rects
                    .iter()
                    .map(|(r, rad, p)| {
                        [
                            r.min.x.round() as i32,
                            r.min.y.round() as i32,
                            r.max.x.round() as i32,
                            r.max.y.round() as i32,
                            rad.round() as i32,
                            (*p * 10.0).round() as i32,
                        ]
                    })
                    .collect()
            } else {
                Vec::new()
            };

            let key = (enabled, key_rects);
            if self.last_key.as_ref() == Some(&key) {
                return;
            }
            self.last_key = Some(key);

            if !enabled || rects.is_empty() {
                match &self.effect {
                    EffectSurface::Ext(s) => s.set_blur_region(None),
                    EffectSurface::Kwin(s) => s.set_region(None),
                }
                let _ = self.conn.flush();
                return;
            }

            let Some(comp) = &self.state.compositor else {
                return;
            };
            let qh = self.eq.handle();
            let region = comp.create_region(&qh, ());

            for &(rect, radius, p_exp) in rects {
                add_squircle_to_region(&region, rect, radius, p_exp);
            }

            match &self.effect {
                EffectSurface::Ext(s) => {
                    s.set_blur_region(Some(&region));
                }
                EffectSurface::Kwin(s) => {
                    s.set_region(Some(&region));
                    s.commit();
                }
            }
            region.destroy();
            let _ = self.conn.flush();
        }
    }

    impl Drop for WaylandBlur {
        fn drop(&mut self) {
            match &self.effect {
                EffectSurface::Ext(s) => s.destroy(),
                EffectSurface::Kwin(s) => s.release(),
            }
            if let Some(m) = self.state.ext_mgr.take() {
                m.destroy();
            }
            if let Some(m) = self.state.kwin_mgr.take() {
                m.unset_or_drop();
            }
            let _ = self.conn.flush();
        }
    }

    trait KwinMgrDropExt {
        fn unset_or_drop(self);
    }
    impl KwinMgrDropExt for OrgKdeKwinBlurManager {
        fn unset_or_drop(self) {
            drop(self);
        }
    }

    /// Approximate a superellipse squircle rect using horizontal 2pt corner strips
    /// so OS compositor blur hugs rounded corners cleanly without rectangular halos.
    fn add_squircle_to_region(region: &WlRegion, rect: Rect, radius: f32, p_exp: f32) {
        let x0 = rect.min.x.ceil() as i32;
        let y0 = rect.min.y.ceil() as i32;
        let x1 = rect.max.x.floor() as i32;
        let y1 = rect.max.y.floor() as i32;
        let w = x1 - x0;
        let h = y1 - y0;
        if w <= 2 || h <= 2 {
            return;
        }
        let r = radius.clamp(0.0, (w.min(h) as f32) * 0.5).floor() as i32;
        if r <= 2 {
            region.add(x0, y0, w, h);
            return;
        }
        // Center non-corner body
        let body_h = h - r * 2;
        if body_h > 0 {
            region.add(x0, y0 + r, w, body_h);
        }

        // Top and bottom rounded corner strips (2pt step matches squircle smoothly)
        let rf = r as f32;
        let p = p_exp.max(2.0);
        let step = 2i32;
        let mut dy = 0i32;
        while dy < r {
            let strip_h = (r - dy).min(step);
            // Sample midpoint height of strip from the inner corner arc center
            let y_mid = (rf - (dy as f32 + strip_h as f32 * 0.5)).clamp(0.0, rf);
            let ny = (y_mid / rf).clamp(0.0, 1.0);
            let nx = (1.0 - ny.powf(p)).max(0.0).powf(1.0 / p);
            let inset = (rf * (1.0 - nx)).ceil() as i32;
            let sw = w - inset * 2;
            if sw > 0 {
                // Top corner strip
                region.add(x0 + inset, y0 + dy, sw, strip_h);
                // Bottom mirrored corner strip
                let by = y1 - dy - strip_h;
                region.add(x0 + inset, by, sw, strip_h);
            }
            dy += strip_h;
        }
    }
}

#[cfg(target_os = "linux")]
pub use imp::WaylandBlur;

#[cfg(not(target_os = "linux"))]
pub struct WaylandBlur;

#[cfg(not(target_os = "linux"))]
impl WaylandBlur {
    pub fn try_new(_cc: &eframe::CreationContext<'_>) -> Option<Self> {
        None
    }
    pub fn backend_name(&self) -> &'static str {
        "none"
    }
    pub fn sync_regions(&mut self, _rects: &[(eframe::egui::Rect, f32, f32)], _enabled: bool) {}
}
