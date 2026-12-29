use eframe::egui::{self, Color32, Pos2, Rect, Rounding, Stroke};
use eframe::egui_glow;
use glow::HasContext;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

// ==============================================================================
// Ultra-Optimized Instanced OpenGL 3.3 Liquid Glass Engine
// ------------------------------------------------------------------------------
// Two-Regime Optical Pipeline:
// - Large Structural Areas (use_local = false):
//     Floats cleanly over OS compositor wide Apple blur (ext_background_effect_v1
//     / org_kde_kwin_blur_manager) with low veil alpha, curved squircle SDF
//     (p = 4.6), 135 deg Blinn-Phong grazing specular, Schlick Fresnel sheen,
//     upper dome meniscus, lower bounce caustic, and soft penumbra drop shadows.
// - Foreground Local-Refracting Glass (use_local = true):
//     Captures already-drawn framebuffer via glCopyTexSubImage2D, runs a REAL
//     3-level Dual-Kawase downsample -> upsample pyramid (half -> quarter ->
//     eighth res, ~24–32px silky creamy Apple Gaussian blur), then applies
//     Snell's Law refraction (refract(I, N, 1.0 / 1.48)) + convex meniscus
//     droplet magnification + variable LOD blur (wide creamy blur on large
//     bodies, sharper bent refraction along curved capsule bevel rims!) while
//     preserving premultiplied alpha via in-shader Porter-Duff Source-Over-Dest.
// - Strict zero-tint neutral crystal: dispersion defaults to 0.0 so underlying
//   real colors bend optically without any artificial color tint cast.
// - Full GL FBO/viewport/scissor/blend state save & restore inside PaintCallback.
// - Zero idle GPU spin: executes only when the UI actually renders a frame.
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
    /// (refract_gain_pt, droplet_magnify, blur_mix_base, reserved)
    pub refract: [f32; 4],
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
        refract_gain_pt: f32,
        droplet_magnify: f32,
        blur_mix_base: f32,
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
            refract: [refract_gain_pt, droplet_magnify, blur_mix_base, 0.0],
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
            refract: [0.0, 0.0, 0.0, 0.0],
        }
    }
}

const FULLSCREEN_VERT_SRC: &str = r#"#version 330 core
out vec2 v_uv;
void main() {
    vec2 p = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);
    v_uv = p * 0.5 + 0.5;
    gl_Position = vec4(p, 0.0, 1.0);
}
"#;

const KAWASE_DOWN_FRAG_SRC: &str = r#"#version 330 core
uniform sampler2D u_tex;
uniform vec2 u_half;
in vec2 v_uv;
out vec4 fragColor;
void main() {
    vec4 sum = texture(u_tex, v_uv) * 4.0;
    sum += texture(u_tex, clamp(v_uv + vec2(-u_half.x, -u_half.y), 0.0, 1.0));
    sum += texture(u_tex, clamp(v_uv + vec2( u_half.x, -u_half.y), 0.0, 1.0));
    sum += texture(u_tex, clamp(v_uv + vec2(-u_half.x,  u_half.y), 0.0, 1.0));
    sum += texture(u_tex, clamp(v_uv + vec2( u_half.x,  u_half.y), 0.0, 1.0));
    fragColor = sum * 0.125;
}
"#;

const KAWASE_UP_FRAG_SRC: &str = r#"#version 330 core
uniform sampler2D u_tex;
uniform vec2 u_half;
in vec2 v_uv;
out vec4 fragColor;
void main() {
    vec4 sum = vec4(0.0);
    sum += texture(u_tex, clamp(v_uv + vec2(-u_half.x * 2.0,  0.0), 0.0, 1.0));
    sum += texture(u_tex, clamp(v_uv + vec2( u_half.x * 2.0,  0.0), 0.0, 1.0));
    sum += texture(u_tex, clamp(v_uv + vec2( 0.0, -u_half.y * 2.0), 0.0, 1.0));
    sum += texture(u_tex, clamp(v_uv + vec2( 0.0,  u_half.y * 2.0), 0.0, 1.0));
    sum += texture(u_tex, clamp(v_uv + vec2(-u_half.x, -u_half.y), 0.0, 1.0)) * 2.0;
    sum += texture(u_tex, clamp(v_uv + vec2( u_half.x, -u_half.y), 0.0, 1.0)) * 2.0;
    sum += texture(u_tex, clamp(v_uv + vec2(-u_half.x,  u_half.y), 0.0, 1.0)) * 2.0;
    sum += texture(u_tex, clamp(v_uv + vec2( u_half.x,  u_half.y), 0.0, 1.0)) * 2.0;
    fragColor = sum / 12.0;
}
"#;

const GLASS_VERT_SRC: &str = r#"#version 330 core
layout (location = 0) in vec2 a_quad;
layout (location = 1) in vec4 a_bounds;
layout (location = 2) in vec4 a_optics;
layout (location = 3) in vec4 a_style;
layout (location = 4) in vec4 a_shadow;
layout (location = 5) in vec4 a_shape;
layout (location = 6) in vec4 a_refract;

uniform vec4 u_vp; // (vp_left_px, vp_bottom_px, vp_width_px, vp_height_px)

out vec4 v_bounds;
out vec4 v_optics;
out vec4 v_style;
out vec4 v_shadow;
out vec4 v_shape;
out vec4 v_refract;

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

    v_bounds  = a_bounds;
    v_optics  = a_optics;
    v_style   = a_style;
    v_shadow  = a_shadow;
    v_shape   = a_shape;
    v_refract = a_refract;

    gl_Position = vec4(ndc, 0.0, 1.0);
}
"#;

const GLASS_FRAG_SRC: &str = r#"#version 330 core
uniform sampler2D u_scene;
uniform sampler2D u_kawase;
uniform vec2 u_screen_px;
uniform float u_use_local;

in vec4 v_bounds;
in vec4 v_optics;
in vec4 v_style;
in vec4 v_shadow;
in vec4 v_shape;
in vec4 v_refract;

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
    bool isLocal   = (u_use_local > 0.5);

    vec2 outward;
    float sdf_pt = superellipseBoxSdf(p_pt, halfSize, radius, pExp, outward);
    float sdf_px = sdf_pt * scale;
    float shape_aa = 1.0 - smoothstep(-0.65, 0.65, sdf_px);

    // Skip shadow SDF math completely for interior opaque pixels
    float shadow_a = 0.0;
    if (v_shadow.x > 0.001 && shape_aa < 0.999) {
        vec2 dummy;
        float sdf_sh = superellipseBoxSdf(p_pt + vec2(0.0, v_shadow.y), halfSize, radius, pExp, dummy);
        float b = max(v_shadow.z, 1.5);
        float penumbra = exp(-pow(max(sdf_sh, 0.0), 2.0) / (b * b * 0.44)) * smoothstep(b * 1.55, -0.5, sdf_sh);
        float contact  = exp(-max(sdf_pt, 0.0) / max(b * 0.22, 1.1)) * 0.34;
        shadow_a = clamp((penumbra * 0.68 + contact) * v_shadow.x, 0.0, 0.78);
    }

    if (!isLocal && shape_aa <= 0.001 && shadow_a <= 0.001) discard;

    vec2 screen = max(u_screen_px, vec2(1.0));
    vec2 minUv  = vec2(0.5) / screen;
    vec2 maxUv  = vec2(1.0) - minUv;

    vec4 srcGlass = vec4(0.0);
    if (shape_aa > 0.001) {
        float depth_pt = max(-sdf_pt, 0.0);
        float bevel = clamp(v_shape.x, 1.5, min(halfSize.x, halfSize.y) * 0.96);

        // Curved spherical dome normal across bevel depth (zero wire-border loops!)
        float t = clamp(1.0 - depth_pt / bevel, 0.0, 1.0);
        float z = sqrt(max(1.0 - t * t, 0.025));
        vec3 N  = normalize(vec3(outward * pow(t, 0.88) * 0.94, z));
        vec3 V  = vec3(0.0, 0.0, 1.0);
        vec3 L  = normalize(vec3(-0.48, 0.72, 0.50)); // 135 deg overhead key light
        vec3 H  = normalize(L + V);
        vec3 Lb = normalize(vec3(0.42, -0.78, 0.46)); // opposing bounce light

        float fresnel = pow(1.0 - max(dot(N, V), 0.0), 3.2);
        float blinn   = pow(max(dot(N, H), 0.0), 26.0);
        float bounce  = pow(max(dot(N, Lb), 0.0), 18.0);
        float sunDot  = max(dot(N.xy, L.xy), 0.0);
        float ptr     = smoothstep(72.0, 0.0, length(p_pt - v_optics.zw));

        // Grazing meniscus specular catch fading naturally along shadowed flanks
        float rimCatch = smoothstep(0.0, 0.45, depth_pt * scale)
                       * (1.0 - smoothstep(0.85, 2.7, depth_pt * scale));
        float keyArc = clamp(
            blinn * 0.78
            + fresnel * (0.10 + 0.48 * sunDot)
            + bounce * v_style.w * 0.36
            + rimCatch * (0.10 + 0.54 * sunDot + 0.16 * ptr),
            0.0, 0.92
        ) * v_style.y;

        // Convex upper dome meniscus sheen (pure neutral light)
        float topFrac = clamp((p_pt.y / halfSize.y + 0.25) / 1.25, 0.0, 1.0);
        float domeSheen = pow(topFrac, 2.3) * (0.45 + 0.55 * t) * v_style.z * (0.65 + 0.35 * v_shape.w);

        // Lower internal bounce caustic (pure neutral light)
        float lowCaustic = pow(t, 2.4) * clamp(-outward.y * 0.78 - outward.x * 0.22 + 0.22, 0.0, 1.0) * v_style.w;

        // Strictly zero-tint neutral crystal base
        float baseNeutral = (isDark > 0.5) ? 0.055 : 0.985;
        float baseAlpha   = v_style.x * mix(1.0, isLocal ? 0.46 : 0.62, pow(t, 1.3));
        float innerWhite  = domeSheen * (isDark > 0.5 ? 0.14 : 0.24)
                          + lowCaustic * (isDark > 0.5 ? 0.12 : 0.16)
                          + ptr * (isDark > 0.5 ? 0.07 : 0.05)
                          + v_shape.w * (isDark > 0.5 ? 0.10 : 0.04);

        float lightA     = clamp(keyArc + innerWhite * 0.70, 0.0, 0.96);
        float crystalA   = clamp(baseAlpha + lightA * (1.0 - baseAlpha), 0.0, 1.0);
        vec3 crystalCol  = clamp(vec3(baseNeutral * baseAlpha + innerWhite + keyArc), vec3(0.0), vec3(crystalA));

        if (isLocal) {
            // REAL Snell's Law refraction (IOR 1.48) + convex droplet pull + Dual-Kawase LOD blur
            vec3 I = vec3(0.0, 0.0, -1.0);
            vec2 refrDir = refract(I, N, 1.0 / 1.48).xy;
            vec2 bendPx  = refrDir * (v_refract.x * scale);
            vec2 pullPx  = -p_pt * (v_refract.y * scale * (1.0 - pow(t, 2.0)));

            // Center reads creamy Dual-Kawase blur (Apple wide blur on large areas);
            // Curved bevel rim shifts smoothly toward sharper Snell-bent refraction so
            // edges visibly warp & magnify content underneath!
            vec2 blurUv  = clamp((gl_FragCoord.xy + bendPx * 0.75 + pullPx) / screen, minUv, maxUv);
            vec2 sharpUv = clamp((gl_FragCoord.xy + bendPx * 1.45 + pullPx) / screen, minUv, maxUv);

            vec4 blurBg  = texture(u_kawase, blurUv);
            vec4 sharpBg;
            if (v_shape.z > 0.001) {
                vec2 dispPx = outward * (v_shape.z * scale * pow(t, 1.7));
                float rC = texture(u_scene, clamp(sharpUv - dispPx / screen, minUv, maxUv)).r;
                vec4  gC = texture(u_scene, sharpUv);
                float bC = texture(u_scene, clamp(sharpUv + dispPx / screen, minUv, maxUv)).b;
                sharpBg = vec4(rC, gC.g, bC, gC.a);
            } else {
                sharpBg = texture(u_scene, sharpUv);
            }

            float isLarge = smoothstep(38.0, 120.0, min(halfSize.x, halfSize.y) * 2.0);
            float blurMix = clamp(
                mix(v_refract.z, max(v_refract.z, 0.84), isLarge) * mix(1.0, 0.34, pow(t, 2.0)),
                0.0, 0.96
            );
            vec4 bentBg = mix(sharpBg, blurBg, blurMix);

            // Mild neutral luminance vibrancy lift for clear frosted legibility (no color tint!)
            float lum = dot(bentBg.rgb, vec3(0.2126, 0.7152, 0.0722));
            bentBg.rgb = clamp(mix(vec3(lum), bentBg.rgb, 1.12), vec3(0.0), vec3(bentBg.a));

            // Porter-Duff Source-Over-Dest inside shader (preserves desktop transparency!)
            srcGlass = vec4(
                crystalCol + bentBg.rgb * (1.0 - crystalA),
                crystalA + bentBg.a * (1.0 - crystalA)
            );
        } else {
            srcGlass = vec4(crystalCol, crystalA);
        }
    }

    if (isLocal) {
        vec4 underPx = texture(u_scene, clamp(gl_FragCoord.xy / screen, minUv, maxUv));
        vec4 shadowedUnder = vec4(
            underPx.rgb * (1.0 - shadow_a),
            shadow_a + underPx.a * (1.0 - shadow_a)
        );
        fragColor = mix(shadowedUnder, srcGlass, shape_aa);
    } else {
        vec4 sh = vec4(0.0, 0.0, 0.0, shadow_a);
        fragColor = mix(sh, srcGlass, shape_aa);
    }
}
"#;

struct PyramidLevel {
    fbo: glow::Framebuffer,
    tex: glow::Texture,
    w: i32,
    h: i32,
}

struct GlState {
    glass_prog: glow::Program,
    down_prog: glow::Program,
    up_prog: glow::Program,
    vao: glow::VertexArray,
    quad_vbo: glow::Buffer,
    inst_vbo: glow::Buffer,
    fs_vao: glow::VertexArray,
    inst_cap: usize,

    // Uniform locations
    u_vp: Option<glow::UniformLocation>,
    u_scene: Option<glow::UniformLocation>,
    u_kawase: Option<glow::UniformLocation>,
    u_screen_px: Option<glow::UniformLocation>,
    u_use_local: Option<glow::UniformLocation>,
    u_down_tex: Option<glow::UniformLocation>,
    u_down_half: Option<glow::UniformLocation>,
    u_up_tex: Option<glow::UniformLocation>,
    u_up_half: Option<glow::UniformLocation>,

    // Reusable capture + 3-level Dual-Kawase pyramid (allocated once, resized on viewport change)
    fb_w: i32,
    fb_h: i32,
    scene_tex: Option<glow::Texture>,
    down: [Option<PyramidLevel>; 3],
    up: [Option<PyramidLevel>; 2], // up[1] = 1/4 res, up[0] = 1/2 res (final creamy wide blur)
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

    pub fn make_callback(
        &self,
        clip_rect: Rect,
        instances: Vec<GlassInstance>,
        use_local_refract: bool,
    ) -> egui::Shape {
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
                let screen_w = info.screen_size_px[0] as i32;
                let screen_h = info.screen_size_px[1] as i32;
                unsafe {
                    draw_layer(
                        gl,
                        state,
                        [screen_w, screen_h],
                        [
                            vp.left_px as f32,
                            vp.from_bottom_px as f32,
                            vp.width_px as f32,
                            vp.height_px as f32,
                        ],
                        &instances,
                        use_local_refract,
                    );
                }
            })),
        })
    }

    pub fn destroy(&self, gl: &glow::Context) {
        if let Ok(mut guard) = self.gl_state.lock() {
            if let Some(mut s) = guard.take() {
                unsafe {
                    destroy_pyramid(gl, &mut s);
                    gl.delete_program(s.glass_prog);
                    gl.delete_program(s.down_prog);
                    gl.delete_program(s.up_prog);
                    gl.delete_buffer(s.quad_vbo);
                    gl.delete_buffer(s.inst_vbo);
                    gl.delete_vertex_array(s.vao);
                    gl.delete_vertex_array(s.fs_vao);
                }
            }
        }
    }
}

unsafe fn compile_shader(gl: &glow::Context, shader_type: u32, src: &str) -> Result<glow::Shader, String> {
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

unsafe fn link_program(gl: &glow::Context, vs_src: &str, fs_src: &str) -> Result<glow::Program, String> {
    let vs = compile_shader(gl, glow::VERTEX_SHADER, vs_src)?;
    let fs = match compile_shader(gl, glow::FRAGMENT_SHADER, fs_src) {
        Ok(s) => s,
        Err(e) => {
            gl.delete_shader(vs);
            return Err(e);
        }
    };
    let prog = gl.create_program()?;
    gl.attach_shader(prog, vs);
    gl.attach_shader(prog, fs);
    gl.link_program(prog);
    gl.delete_shader(vs);
    gl.delete_shader(fs);
    if !gl.get_program_link_status(prog) {
        let log = gl.get_program_info_log(prog);
        gl.delete_program(prog);
        return Err(log);
    }
    Ok(prog)
}

unsafe fn create_rgba_tex(gl: &glow::Context, w: i32, h: i32) -> Result<glow::Texture, String> {
    let tex = gl.create_texture()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.tex_image_2d(
        glow::TEXTURE_2D,
        0,
        glow::RGBA8 as i32,
        w,
        h,
        0,
        glow::RGBA,
        glow::UNSIGNED_BYTE,
        None,
    );
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
    gl.bind_texture(glow::TEXTURE_2D, None);
    Ok(tex)
}

unsafe fn create_level(gl: &glow::Context, w: i32, h: i32) -> Result<PyramidLevel, String> {
    let w = w.max(2);
    let h = h.max(2);
    let tex = create_rgba_tex(gl, w, h)?;
    let fbo = gl.create_framebuffer()?;
    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
    gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
    gl.bind_framebuffer(glow::FRAMEBUFFER, None);
    Ok(PyramidLevel { fbo, tex, w, h })
}

unsafe fn destroy_pyramid(gl: &glow::Context, s: &mut GlState) {
    if let Some(t) = s.scene_tex.take() {
        gl.delete_texture(t);
    }
    for lvl in s.down.iter_mut().chain(s.up.iter_mut()) {
        if let Some(l) = lvl.take() {
            gl.delete_framebuffer(l.fbo);
            gl.delete_texture(l.tex);
        }
    }
    s.fb_w = 0;
    s.fb_h = 0;
}

unsafe fn ensure_pyramid(gl: &glow::Context, s: &mut GlState, w: i32, h: i32) -> bool {
    if w < 8 || h < 8 {
        return false;
    }
    if s.fb_w == w && s.fb_h == h && s.scene_tex.is_some() {
        return true;
    }
    destroy_pyramid(gl, s);
    let Ok(scene) = create_rgba_tex(gl, w, h) else { return false };
    let Ok(d0) = create_level(gl, w / 2, h / 2) else { gl.delete_texture(scene); return false };
    let Ok(d1) = create_level(gl, w / 4, h / 4) else { gl.delete_texture(scene); gl.delete_framebuffer(d0.fbo); gl.delete_texture(d0.tex); return false };
    let Ok(d2) = create_level(gl, w / 8, h / 8) else { gl.delete_texture(scene); gl.delete_framebuffer(d0.fbo); gl.delete_texture(d0.tex); gl.delete_framebuffer(d1.fbo); gl.delete_texture(d1.tex); return false };
    let Ok(u1) = create_level(gl, w / 4, h / 4) else { gl.delete_texture(scene); gl.delete_framebuffer(d0.fbo); gl.delete_texture(d0.tex); gl.delete_framebuffer(d1.fbo); gl.delete_texture(d1.tex); gl.delete_framebuffer(d2.fbo); gl.delete_texture(d2.tex); return false };
    let Ok(u0) = create_level(gl, w / 2, h / 2) else { gl.delete_texture(scene); gl.delete_framebuffer(d0.fbo); gl.delete_texture(d0.tex); gl.delete_framebuffer(d1.fbo); gl.delete_texture(d1.tex); gl.delete_framebuffer(d2.fbo); gl.delete_texture(d2.tex); gl.delete_framebuffer(u1.fbo); gl.delete_texture(u1.tex); return false };
    s.scene_tex = Some(scene);
    s.down = [Some(d0), Some(d1), Some(d2)];
    s.up = [Some(u0), Some(u1)];
    s.fb_w = w;
    s.fb_h = h;
    true
}

unsafe fn init_gl(gl: &glow::Context) -> Result<GlState, String> {
    let glass_prog = link_program(gl, GLASS_VERT_SRC, GLASS_FRAG_SRC)?;
    let down_prog = link_program(gl, FULLSCREEN_VERT_SRC, KAWASE_DOWN_FRAG_SRC)?;
    let up_prog = link_program(gl, FULLSCREEN_VERT_SRC, KAWASE_UP_FRAG_SRC)?;

    let vao = gl.create_vertex_array()?;
    gl.bind_vertex_array(Some(vao));

    let quad_verts: [f32; 8] = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
    let quad_bytes = std::slice::from_raw_parts(quad_verts.as_ptr() as *const u8, std::mem::size_of_val(&quad_verts));
    let quad_vbo = gl.create_buffer()?;
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(quad_vbo));
    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, quad_bytes, glow::STATIC_DRAW);
    gl.enable_vertex_attrib_array(0);
    gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);

    let init_cap = 128usize;
    let inst_vbo = gl.create_buffer()?;
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(inst_vbo));
    let stride = std::mem::size_of::<GlassInstance>() as i32;
    gl.buffer_data_size(glow::ARRAY_BUFFER, (init_cap * stride as usize) as i32, glow::STREAM_DRAW);

    for i in 0..6u32 {
        let loc = i + 1;
        gl.enable_vertex_attrib_array(loc);
        gl.vertex_attrib_pointer_f32(loc, 4, glow::FLOAT, false, stride, (i as i32) * 16);
        gl.vertex_attrib_divisor(loc, 1);
    }

    gl.bind_vertex_array(None);
    gl.bind_buffer(glow::ARRAY_BUFFER, None);

    let fs_vao = gl.create_vertex_array()?;

    Ok(GlState {
        u_vp: gl.get_uniform_location(glass_prog, "u_vp"),
        u_scene: gl.get_uniform_location(glass_prog, "u_scene"),
        u_kawase: gl.get_uniform_location(glass_prog, "u_kawase"),
        u_screen_px: gl.get_uniform_location(glass_prog, "u_screen_px"),
        u_use_local: gl.get_uniform_location(glass_prog, "u_use_local"),
        u_down_tex: gl.get_uniform_location(down_prog, "u_tex"),
        u_down_half: gl.get_uniform_location(down_prog, "u_half"),
        u_up_tex: gl.get_uniform_location(up_prog, "u_tex"),
        u_up_half: gl.get_uniform_location(up_prog, "u_half"),
        glass_prog,
        down_prog,
        up_prog,
        vao,
        quad_vbo,
        inst_vbo,
        fs_vao,
        inst_cap: init_cap,
        fb_w: 0,
        fb_h: 0,
        scene_tex: None,
        down: [None, None, None],
        up: [None, None],
    })
}

unsafe fn run_kawase_pass(
    gl: &glow::Context,
    prog: glow::Program,
    u_tex: Option<&glow::UniformLocation>,
    u_half: Option<&glow::UniformLocation>,
    src_tex: glow::Texture,
    src_w: i32,
    src_h: i32,
    dst: &PyramidLevel,
) {
    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(dst.fbo));
    gl.viewport(0, 0, dst.w, dst.h);
    gl.use_program(Some(prog));
    gl.active_texture(glow::TEXTURE0);
    gl.bind_texture(glow::TEXTURE_2D, Some(src_tex));
    gl.uniform_1_i32(u_tex, 0);
    // Wider half-pixel offset creates creamy ~24–32px effective Apple Liquid Glass blur
    gl.uniform_2_f32(u_half, 1.35 / src_w.max(1) as f32, 1.35 / src_h.max(1) as f32);
    gl.draw_arrays(glow::TRIANGLES, 0, 3);
}

unsafe fn draw_layer(
    gl: &glow::Context,
    state: &mut GlState,
    screen_px: [i32; 2],
    vp: [f32; 4],
    instances: &[GlassInstance],
    use_local_refract: bool,
) {
    if instances.is_empty() {
        return;
    }

    // Save egui_glow's active FBO, viewport, and scissor state cleanly
    let prev_fbo = gl.get_parameter_i32(glow::DRAW_FRAMEBUFFER_BINDING);
    let mut prev_vp = [0i32; 4];
    gl.get_parameter_i32_slice(glow::VIEWPORT, &mut prev_vp);
    let prev_scissor_on = gl.is_enabled(glow::SCISSOR_TEST);
    let mut prev_scissor = [0i32; 4];
    gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut prev_scissor);

    gl.disable(glow::DEPTH_TEST);
    gl.disable(glow::CULL_FACE);

    let local_ready = if use_local_refract && ensure_pyramid(gl, state, screen_px[0], screen_px[1]) {
        let scene_tex = state.scene_tex.unwrap();
        // Copy the entire current framebuffer (preserving alpha!) into scene_tex
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(scene_tex));
        gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, 0, 0, screen_px[0], screen_px[1]);

        // Run 3-level Dual-Kawase downsample -> upsample pyramid without blending/scissor
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::BLEND);
        gl.bind_vertex_array(Some(state.fs_vao));

        let d0 = state.down[0].as_ref().unwrap();
        let d1 = state.down[1].as_ref().unwrap();
        let d2 = state.down[2].as_ref().unwrap();
        let u1 = state.up[1].as_ref().unwrap();
        let u0 = state.up[0].as_ref().unwrap();

        run_kawase_pass(gl, state.down_prog, state.u_down_tex.as_ref(), state.u_down_half.as_ref(), scene_tex, screen_px[0], screen_px[1], d0);
        run_kawase_pass(gl, state.down_prog, state.u_down_tex.as_ref(), state.u_down_half.as_ref(), d0.tex, d0.w, d0.h, d1);
        run_kawase_pass(gl, state.down_prog, state.u_down_tex.as_ref(), state.u_down_half.as_ref(), d1.tex, d1.w, d1.h, d2);
        run_kawase_pass(gl, state.up_prog, state.u_up_tex.as_ref(), state.u_up_half.as_ref(), d2.tex, d2.w, d2.h, u1);
        run_kawase_pass(gl, state.up_prog, state.u_up_tex.as_ref(), state.u_up_half.as_ref(), u1.tex, u1.w, u1.h, u0);

        // Restore egui_glow's bound FBO, viewport, and scissor!
        let fbo_opt = if prev_fbo > 0 {
            let nz = std::num::NonZeroU32::new(prev_fbo as u32).unwrap();
            Some(glow::NativeFramebuffer(nz))
        } else {
            None
        };
        gl.bind_framebuffer(glow::FRAMEBUFFER, fbo_opt);
        gl.viewport(prev_vp[0], prev_vp[1], prev_vp[2], prev_vp[3]);
        if prev_scissor_on {
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(prev_scissor[0], prev_scissor[1], prev_scissor[2], prev_scissor[3]);
        }
        true
    } else {
        false
    };

    gl.use_program(Some(state.glass_prog));
    gl.uniform_4_f32(state.u_vp.as_ref(), vp[0], vp[1], vp[2], vp[3]);
    gl.uniform_2_f32(state.u_screen_px.as_ref(), screen_px[0] as f32, screen_px[1] as f32);

    if local_ready {
        // In-shader Porter-Duff Source-Over-Dest preserves premultiplied desktop transparency!
        gl.disable(glow::BLEND);
        gl.uniform_1_f32(state.u_use_local.as_ref(), 1.0);
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, state.scene_tex);
        gl.uniform_1_i32(state.u_scene.as_ref(), 0);
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, state.up[0].as_ref().map(|l| l.tex));
        gl.uniform_1_i32(state.u_kawase.as_ref(), 1);
    } else {
        gl.enable(glow::BLEND);
        gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
        gl.uniform_1_f32(state.u_use_local.as_ref(), 0.0);
    }

    gl.bind_vertex_array(Some(state.vao));
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(state.inst_vbo));

    let stride = std::mem::size_of::<GlassInstance>();
    let bytes = std::slice::from_raw_parts(instances.as_ptr() as *const u8, instances.len() * stride);
    if instances.len() > state.inst_cap {
        let new_cap = instances.len().next_power_of_two();
        gl.buffer_data_size(glow::ARRAY_BUFFER, (new_cap * stride) as i32, glow::STREAM_DRAW);
        state.inst_cap = new_cap;
    }
    gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, bytes);

    gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, instances.len() as i32);

    // Cleanly restore texture unit 0 and blending for egui_glow
    gl.active_texture(glow::TEXTURE1);
    gl.bind_texture(glow::TEXTURE_2D, None);
    gl.active_texture(glow::TEXTURE0);
    gl.bind_texture(glow::TEXTURE_2D, None);
    gl.enable(glow::BLEND);
    gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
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
