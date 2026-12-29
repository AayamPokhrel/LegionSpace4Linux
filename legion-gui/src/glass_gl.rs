use eframe::egui::{self, Color32, Pos2, Rect, Rounding, Stroke};
use eframe::egui_glow;
use glow::HasContext;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

// ==============================================================================
// Ultra-Optimized Instanced OpenGL 3.3 Zero-Tint Liquid Glass Renderer
// ------------------------------------------------------------------------------
// - One shader program + one unit-quad VBO + one streaming instance VBO
// - Draws an entire layer of sheets or capsules in ONE gl.draw_arrays_instanced call
// - Exact framebuffer-space NDC mapping relative to active gl.viewport so
//   ScrollArea gl.scissor clips cleanly with zero GL state mutation
// - Authentic volumetric optics: continuous superellipse squircle SDF (p=4.6),
//   spherical bevel normals (z = sqrt(1-t^2)), directional 135 deg Blinn-Phong
//   grazing specular (zero uniform wire borders), Schlick Fresnel sheen, upper
//   dome meniscus, lower bounce caustic, cursor luster, and soft exponential
//   penumbra drop shadows (skipped for interior pixels)
// - STRICTLY UNTINTED neutral crystal (rgb = 1.0/0.0) over premultiplied alpha
//   clamped strictly to rgb <= alpha so compositor blending never halos
// ==============================================================================

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GlassInstance {
    /// (center_x_px, center_y_px_from_bottom, half_w_pt, half_h_pt)
    pub bounds: [f32; 4],
    /// (radius_pt, scale, pointer_dx_pt, pointer_dy_pt)
    pub optics: [f32; 4],
    /// (veil_alpha, spec_strength, dome_strength, caustic_strength)
    pub style: [f32; 4],
    /// (shadow_strength, shadow_y_pt, shadow_blur_pt, is_dark)
    pub shadow: [f32; 4],
    /// (bevel_pt, squircle_p, dispersion_strength, active_boost)
    pub shape: [f32; 4],
}

impl GlassInstance {
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn from_rect(
        rect: Rect,
        screen_h_px: f32,
        scale: f32,
        radius_pt: f32,
        squircle_p: f32,
        bevel_pt: f32,
        veil_alpha: f32,
        spec_strength: f32,
        dome_strength: f32,
        caustic_strength: f32,
        shadow_strength: f32,
        shadow_y_pt: f32,
        shadow_blur_pt: f32,
        is_dark: f32,
        dispersion_strength: f32,
        active_boost: f32,
        pointer: Option<Pos2>,
    ) -> Self {
        let c = rect.center();
        let hw = (rect.width() * 0.5).max(1.0);
        let hh = (rect.height() * 0.5).max(1.0);
        let r = radius_pt.clamp(0.0, hw.min(hh));
        let (pdx, pdy) = match pointer {
            Some(p) => (p.x - c.x, c.y - p.y),
            None => (1000.0, 1000.0),
        };
        Self {
            bounds: [c.x * scale, screen_h_px - c.y * scale, hw, hh],
            optics: [r, scale, pdx, pdy],
            style: [veil_alpha, spec_strength, dome_strength, caustic_strength],
            shadow: [shadow_strength, shadow_y_pt, shadow_blur_pt, is_dark],
            shape: [bevel_pt, squircle_p, dispersion_strength, active_boost],
        }
    }

    #[inline]
    pub const fn empty() -> Self {
        Self {
            bounds: [-10000.0, -10000.0, 0.0, 0.0],
            optics: [0.0, 1.0, 1000.0, 1000.0],
            style: [0.0, 0.0, 0.0, 0.0],
            shadow: [0.0, 0.0, 0.0, 1.0],
            shape: [1.0, 2.0, 0.0, 0.0],
        }
    }
}

const VERT_SRC: &str = r#"#version 330 core
layout (location = 0) in vec2 a_quad;       // [-1..1] unit quad
layout (location = 1) in vec4 a_bounds;     // cx_px, cy_px, hw_pt, hh_pt
layout (location = 2) in vec4 a_optics;     // radius_pt, scale, pdx_pt, pdy_pt
layout (location = 3) in vec4 a_style;      // veil_a, spec, dome, caustic
layout (location = 4) in vec4 a_shadow;     // sh_str, sh_y_pt, sh_blur_pt, is_dark
layout (location = 5) in vec4 a_shape;      // bevel_pt, squircle_p, disp, active_boost

uniform vec4 u_vp; // (vp_left_px, vp_bottom_px, vp_width_px, vp_height_px)

out vec4 v_bounds;
out vec4 v_optics;
out vec4 v_style;
out vec4 v_shadow;
out vec4 v_shape;

void main() {
    if (a_bounds.z <= 0.0 || a_bounds.w <= 0.0) {
        gl_Position = vec4(-2.0, -2.0, 0.0, 1.0);
        return;
    }
    float scale = max(a_optics.y, 0.5);
    float pad_pt = (a_shadow.x > 0.001) ? (a_shadow.z * 1.65 + abs(a_shadow.y) + 2.0) : 2.5;
    vec2 half_px = (a_bounds.zw + vec2(pad_pt)) * scale;
    vec2 pos_px = a_bounds.xy + a_quad * half_px;
    vec2 ndc = ((pos_px - u_vp.xy) / max(u_vp.zw, vec2(1.0))) * 2.0 - 1.0;

    v_bounds = a_bounds;
    v_optics = a_optics;
    v_style  = a_style;
    v_shadow = a_shadow;
    v_shape  = a_shape;

    gl_Position = vec4(ndc, 0.0, 1.0);
}
"#;

const FRAG_SRC: &str = r#"#version 330 core
in vec4 v_bounds;
in vec4 v_optics;
in vec4 v_style;
in vec4 v_shadow;
in vec4 v_shape;

out vec4 fragColor;

float roundedBoxSdf(vec2 p, vec2 h, float r, out vec2 outward) {
    vec2 q = abs(p) - h + vec2(r);
    vec2 c = max(q, 0.0);
    float clen = length(c);
    vec2 dir = (clen > 1e-4) ? (c / clen) : (q.x > q.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0));
    outward = dir * vec2(p.x < 0.0 ? -1.0 : 1.0, p.y < 0.0 ? -1.0 : 1.0);
    return clen + min(max(q.x, q.y), 0.0) - r;
}

float superellipseBoxSdf(vec2 p, vec2 h, float r, float power, out vec2 outward) {
    if (power <= 2.2 || r < 2.0) {
        return roundedBoxSdf(p, h, r, outward);
    }
    vec2 inner = max(h - vec2(r), vec2(0.0));
    vec2 q = max(abs(p) - inner, vec2(0.0));
    if (q.x <= 1e-5 && q.y <= 1e-5) {
        return roundedBoxSdf(p, h, r, outward);
    }
    vec2 qp = pow(max(q / r, vec2(1e-5)), vec2(power));
    float dnorm = pow(qp.x + qp.y, 1.0 / power);
    float d = (dnorm - 1.0) * r;
    vec2 g = pow(max(q / r, vec2(1e-5)), vec2(power - 1.0)) * sign(p);
    float glen = length(g);
    outward = (glen > 1e-5) ? (g / glen) : vec2(0.0, 1.0);
    return d;
}

void main() {
    float scale    = max(v_optics.y, 0.5);
    vec2 p_pt      = (gl_FragCoord.xy - v_bounds.xy) / scale;
    vec2 halfSize  = max(v_bounds.zw, vec2(1.0));
    float radius   = clamp(v_optics.x, 0.0, min(halfSize.x, halfSize.y));
    float isDark   = v_shadow.w;
    float pExp     = v_shape.y;

    vec2 outward;
    float sdf_pt = superellipseBoxSdf(p_pt, halfSize, radius, pExp, outward);
    float sdf_px = sdf_pt * scale;

    float shape_aa = 1.0 - smoothstep(-0.65, 0.65, sdf_px);

    // Skip shadow SDF evaluation completely for opaque/interior pixels
    float shadow_a = 0.0;
    if (v_shadow.x > 0.001 && shape_aa < 0.999) {
        vec2 dummy;
        float sdf_sh = superellipseBoxSdf(p_pt + vec2(0.0, v_shadow.y), halfSize, radius, pExp, dummy);
        float b = max(v_shadow.z, 1.5);
        float penumbra = exp(-pow(max(sdf_sh, 0.0), 2.0) / (b * b * 0.44)) * smoothstep(b * 1.55, -0.5, sdf_sh);
        float contact  = exp(-max(sdf_pt, 0.0) / max(b * 0.22, 1.1)) * 0.34;
        shadow_a = clamp((penumbra * 0.68 + contact) * v_shadow.x, 0.0, 0.78);
    }

    if (shape_aa <= 0.001 && shadow_a <= 0.001) discard;

    vec4 srcGlass = vec4(0.0);
    if (shape_aa > 0.001) {
        float depth_pt = max(-sdf_pt, 0.0);
        float bevel = clamp(v_shape.x, 1.5, min(halfSize.x, halfSize.y) * 0.96);

        // Curved spherical dome normal across bevel depth (no chalky uniform wire border!)
        float t = clamp(1.0 - depth_pt / bevel, 0.0, 1.0);
        float z = sqrt(max(1.0 - t * t, 0.025));
        vec3 N  = normalize(vec3(outward * t * 0.92, z));
        vec3 V  = vec3(0.0, 0.0, 1.0);
        vec3 L  = normalize(vec3(-0.48, 0.72, 0.50)); // 135 deg overhead key light
        vec3 H  = normalize(L + V);
        vec3 Lb = normalize(vec3(0.42, -0.78, 0.46)); // opposing bounce light

        float fresnel = pow(1.0 - max(dot(N, V), 0.0), 3.2);
        float blinn   = pow(max(dot(N, H), 0.0), 26.0);
        float bounce  = pow(max(dot(N, Lb), 0.0), 18.0);
        float sunDot  = max(dot(N.xy, L.xy), 0.0);
        float ptr     = smoothstep(68.0, 0.0, length(p_pt - v_optics.zw));

        // Smooth grazing edge specular shoulder fading along shadowed flanks
        float rimCatch = smoothstep(0.0, 0.45, depth_pt * scale)
                       * (1.0 - smoothstep(0.85, 2.6, depth_pt * scale));
        float keyArc = clamp(
            blinn * 0.78
            + fresnel * (0.10 + 0.46 * sunDot)
            + bounce * v_style.w * 0.36
            + rimCatch * (0.10 + 0.54 * sunDot + 0.16 * ptr),
            0.0, 0.92
        ) * v_style.y;

        // Convex upper dome meniscus sheen (pure neutral white light)
        float topFrac = clamp((p_pt.y / halfSize.y + 0.25) / 1.25, 0.0, 1.0);
        float domeSheen = pow(topFrac, 2.3) * (0.45 + 0.55 * t) * v_style.z * (0.65 + 0.35 * v_shape.w);

        // Lower internal bounce caustic (pure neutral crystal light)
        float lowCaustic = pow(t, 2.4) * clamp(-outward.y * 0.78 - outward.x * 0.22 + 0.22, 0.0, 1.0) * v_style.w;

        // Optional pure-optical dispersion glint (disabled when v_shape.z == 0.0 for strict zero-tint)
        vec3 dispShift = vec3(0.0);
        if (v_shape.z > 0.001) {
            float dispMask = pow(t, 3.0) * v_shape.z * rimCatch;
            dispShift = vec3(
                max(-outward.x + outward.y, 0.0) * 0.08,
                0.0,
                max(outward.x - outward.y, 0.0) * 0.08
            ) * dispMask;
        }

        // STRICTLY UNTINTED neutral crystal veil (zero blue/purple/lavender/amber tints!)
        float baseNeutral = (isDark > 0.5) ? 0.055 : 0.985;
        float baseAlpha   = v_style.x * mix(1.0, 0.58, pow(t, 1.35));

        float innerWhite = domeSheen * (isDark > 0.5 ? 0.14 : 0.24)
                         + lowCaustic * (isDark > 0.5 ? 0.12 : 0.16)
                         + ptr * (isDark > 0.5 ? 0.07 : 0.05)
                         + v_shape.w * (isDark > 0.5 ? 0.10 : 0.04);

        float lightA = clamp(keyArc + innerWhite * 0.72, 0.0, 0.96);
        float crystalA = clamp(baseAlpha + lightA * (1.0 - baseAlpha), 0.0, 1.0);
        vec3 crystalCol = clamp(vec3(baseNeutral * baseAlpha + innerWhite + keyArc) + dispShift, vec3(0.0), vec3(crystalA));

        srcGlass = vec4(crystalCol, crystalA);
    }

    // Premultiplied Source-Over shadow
    vec4 sh = vec4(0.0, 0.0, 0.0, shadow_a);
    fragColor = mix(sh, srcGlass, shape_aa);
}
"#;

struct GlState {
    program: glow::Program,
    vao: glow::VertexArray,
    quad_vbo: glow::Buffer,
    inst_vbo: glow::Buffer,
    inst_cap: usize,
    u_vp: Option<glow::UniformLocation>,
}

#[derive(Clone, Default)]
pub struct GlassRenderer {
    gl_state: Arc<Mutex<Option<GlState>>>,
    failed: Arc<AtomicBool>,
}

impl GlassRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn is_failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    pub fn make_callback(&self, clip_rect: Rect, instances: Vec<GlassInstance>) -> egui::Shape {
        let state_arc = Arc::clone(&self.gl_state);
        let failed_arc = Arc::clone(&self.failed);

        egui::Shape::Callback(egui::PaintCallback {
            rect: clip_rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                let gl = painter.gl();
                let mut guard = match state_arc.lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                if guard.is_none() {
                    match unsafe { init_gl(gl) } {
                        Ok(s) => *guard = Some(s),
                        Err(e) => {
                            eprintln!("legionspace: Liquid Glass GL shader disabled: {}", e);
                            failed_arc.store(true, Ordering::Relaxed);
                            return;
                        }
                    }
                }
                let Some(state) = guard.as_mut() else {
                    return;
                };
                let vp = info.viewport_in_pixels();
                unsafe {
                    draw_instances(
                        gl,
                        state,
                        [
                            vp.left_px as f32,
                            vp.from_bottom_px as f32,
                            vp.width_px as f32,
                            vp.height_px as f32,
                        ],
                        &instances,
                    );
                }
            })),
        })
    }

    pub fn destroy(&self, gl: &glow::Context) {
        if let Ok(mut guard) = self.gl_state.lock() {
            if let Some(s) = guard.take() {
                unsafe {
                    gl.delete_program(s.program);
                    gl.delete_buffer(s.quad_vbo);
                    gl.delete_buffer(s.inst_vbo);
                    gl.delete_vertex_array(s.vao);
                }
            }
        }
    }
}

unsafe fn compile_shader(
    gl: &glow::Context,
    shader_type: u32,
    src: &str,
) -> Result<glow::Shader, String> {
    let sh = gl.create_shader(shader_type)?;
    gl.shader_source(sh, src);
    gl.compile_shader(sh);
    if !gl.get_shader_compile_status(sh) {
        let log = gl.get_shader_info_log(sh);
        gl.delete_shader(sh);
        return Err(log);
    }
    Ok(sh)
}

unsafe fn init_gl(gl: &glow::Context) -> Result<GlState, String> {
    let vs = compile_shader(gl, glow::VERTEX_SHADER, VERT_SRC)?;
    let fs = match compile_shader(gl, glow::FRAGMENT_SHADER, FRAG_SRC) {
        Ok(s) => s,
        Err(e) => {
            gl.delete_shader(vs);
            return Err(e);
        }
    };
    let program = gl.create_program()?;
    gl.attach_shader(program, vs);
    gl.attach_shader(program, fs);
    gl.link_program(program);
    gl.delete_shader(vs);
    gl.delete_shader(fs);
    if !gl.get_program_link_status(program) {
        let log = gl.get_program_info_log(program);
        gl.delete_program(program);
        return Err(log);
    }

    let vao = gl.create_vertex_array()?;
    gl.bind_vertex_array(Some(vao));

    let quad_verts: [f32; 8] = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
    let quad_bytes = std::slice::from_raw_parts(
        quad_verts.as_ptr() as *const u8,
        std::mem::size_of_val(&quad_verts),
    );
    let quad_vbo = gl.create_buffer()?;
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(quad_vbo));
    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, quad_bytes, glow::STATIC_DRAW);
    gl.enable_vertex_attrib_array(0);
    gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);

    let init_cap = 128usize;
    let inst_vbo = gl.create_buffer()?;
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(inst_vbo));
    let stride = std::mem::size_of::<GlassInstance>() as i32;
    gl.buffer_data_size(
        glow::ARRAY_BUFFER,
        (init_cap * stride as usize) as i32,
        glow::STREAM_DRAW,
    );

    for i in 0..5u32 {
        let loc = i + 1;
        gl.enable_vertex_attrib_array(loc);
        gl.vertex_attrib_pointer_f32(loc, 4, glow::FLOAT, false, stride, (i as i32) * 16);
        gl.vertex_attrib_divisor(loc, 1);
    }

    gl.bind_vertex_array(None);
    gl.bind_buffer(glow::ARRAY_BUFFER, None);

    let u_vp = gl.get_uniform_location(program, "u_vp");
    Ok(GlState {
        program,
        vao,
        quad_vbo,
        inst_vbo,
        inst_cap: init_cap,
        u_vp,
    })
}

unsafe fn draw_instances(
    gl: &glow::Context,
    state: &mut GlState,
    vp: [f32; 4],
    instances: &[GlassInstance],
) {
    if instances.is_empty() {
        return;
    }

    gl.use_program(Some(state.program));
    gl.uniform_4_f32(state.u_vp.as_ref(), vp[0], vp[1], vp[2], vp[3]);

    gl.enable(glow::BLEND);
    gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
    gl.disable(glow::DEPTH_TEST);
    gl.disable(glow::CULL_FACE);

    gl.bind_vertex_array(Some(state.vao));
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(state.inst_vbo));

    let stride = std::mem::size_of::<GlassInstance>();
    let bytes = std::slice::from_raw_parts(
        instances.as_ptr() as *const u8,
        instances.len() * stride,
    );
    if instances.len() > state.inst_cap {
        let new_cap = instances.len().next_power_of_two();
        gl.buffer_data_size(
            glow::ARRAY_BUFFER,
            (new_cap * stride) as i32,
            glow::STREAM_DRAW,
        );
        state.inst_cap = new_cap;
    }
    gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, bytes);

    gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, instances.len() as i32);

    gl.bind_buffer(glow::ARRAY_BUFFER, None);
    gl.bind_vertex_array(None);
    gl.use_program(None);
}

#[inline]
pub fn make_opaque_shape(rect: Rect, radius: f32, fill: Color32, stroke: Stroke) -> egui::Shape {
    egui::Shape::rect_filled(rect, Rounding::same(radius), fill).tap_stroke(rect, radius, stroke)
}

trait ShapeStrokeExt {
    fn tap_stroke(self, rect: Rect, radius: f32, stroke: Stroke) -> egui::Shape;
}

impl ShapeStrokeExt for egui::Shape {
    fn tap_stroke(self, rect: Rect, radius: f32, stroke: Stroke) -> egui::Shape {
        if stroke.width <= 0.0 || stroke.color == Color32::TRANSPARENT {
            return self;
        }
        egui::Shape::Vec(vec![
            self,
            egui::Shape::rect_stroke(rect, Rounding::same(radius), stroke),
        ])
    }
}
