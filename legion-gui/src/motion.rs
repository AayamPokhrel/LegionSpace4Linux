use std::process::Command;

// ==============================================================================
// Closed-form Damped Spring Solver (ui-motion skill)
// - .smooth: w = 24 rad/s, zeta = 1.0  (tab cross-slides, reveals)
// - .snappy: w = 30 rad/s, zeta = 0.86 (selection capsule, switches, gliders)
// - .bouncy: w = 28 rad/s, zeta = 0.72 (button press cushion)
// Returns `false` once settled so the UI stops requesting repaints (0% idle CPU).
// ==============================================================================

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
}

impl Spring {
    pub const fn settled(x: f32) -> Self {
        Self { x, v: 0.0 }
    }

    pub fn snap(&mut self, target: f32) {
        self.x = target;
        self.v = 0.0;
    }

    pub fn step_critical(&mut self, target: f32, w: f32, dt: f32, reduce_motion: bool) -> bool {
        if reduce_motion {
            self.snap(target);
            return false;
        }
        let dt = dt.clamp(0.0, 0.1);
        let offset = self.x - target;
        let c = self.v + w * offset;
        let decay = (-w * dt).exp();
        self.x = target + (offset + c * dt) * decay;
        self.v = (self.v - w * c * dt) * decay;
        if (self.x - target).abs() < 0.05 && self.v.abs() < 0.5 {
            self.snap(target);
            return false;
        }
        true
    }

    pub fn step_damped(
        &mut self,
        target: f32,
        w: f32,
        zeta: f32,
        dt: f32,
        reduce_motion: bool,
    ) -> bool {
        if reduce_motion {
            self.snap(target);
            return false;
        }
        let dt = dt.clamp(0.0, 0.1);
        let offset = self.x - target;
        let wd = w * (1.0 - zeta * zeta).max(1e-4).sqrt();
        let decay = (-zeta * w * dt).exp();
        let a = offset;
        let b = (self.v + zeta * w * offset) / wd;
        let (sin_t, cos_t) = (wd * dt).sin_cos();
        self.x = target + decay * (a * cos_t + b * sin_t);
        self.v = decay * ((b * wd - zeta * w * a) * cos_t - (a * wd + zeta * w * b) * sin_t);
        if (self.x - target).abs() < 0.05 && self.v.abs() < 0.5 {
            self.snap(target);
            return false;
        }
        true
    }

    #[inline]
    pub fn step_smooth(&mut self, target: f32, dt: f32, reduce_motion: bool) -> bool {
        self.step_critical(target, 24.0, dt, reduce_motion)
    }

    #[inline]
    pub fn step_snappy(&mut self, target: f32, dt: f32, reduce_motion: bool) -> bool {
        self.step_damped(target, 30.0, 0.86, dt, reduce_motion)
    }

    #[inline]
    pub fn step_bouncy(&mut self, target: f32, dt: f32, reduce_motion: bool) -> bool {
        self.step_damped(target, 28.0, 0.72, dt, reduce_motion)
    }
}

/// Detect desktop Reduce Motion preference via GNOME gsettings (non-fatal if absent).
pub fn detect_reduce_motion() -> bool {
    let bin = legion_cli::state::resolve_trusted_bin("gsettings");
    if let Ok(out) = Command::new(bin)
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .output()
    {
        if out.status.success() {
            return String::from_utf8_lossy(&out.stdout).trim() == "false";
        }
    }
    false
}

/// Detect system dark/light color-scheme via GNOME gsettings (defaults to Dark).
pub fn detect_dark_appearance() -> bool {
    let bin = legion_cli::state::resolve_trusted_bin("gsettings");
    if let Ok(out) = Command::new(bin)
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout);
            if s.contains("prefer-light") || s.contains("default") {
                return false;
            }
            return true;
        }
    }
    true
}
