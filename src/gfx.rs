//! Dibujo 2D sobre OpenGL ES 2 en un lienzo virtual de 1920x1080.
use fontdue::{Font, FontSettings};
use glow::HasContext;
use khronos_egl as egl;
use std::collections::HashMap;

pub type Color = [f32; 4];
type Egl = egl::Instance<egl::Static>;

const BG_W: i32 = 240;
const BG_H: i32 = 135;

const VS: &str = r#"
attribute vec2 a;
uniform vec4 u_rect;
uniform vec2 u_half;
uniform float u_pad;
varying vec2 v_p; varying vec2 v_uv; varying vec2 v_s;
void main() {
  v_p = a * (u_half + u_pad);
  v_uv = v_p / (2.0 * u_half) + 0.5;
  vec2 pos = u_rect.xy + v_p;
  v_s = vec2(pos.x / 1920.0, 1.0 - pos.y / 1080.0);
  gl_Position = vec4(v_s * 2.0 - 1.0, 0.0, 1.0);
}"#;

const FS_HEAD: &str = r#"
precision highp float;
varying vec2 v_p; varying vec2 v_uv; varying vec2 v_s;
uniform vec2 u_half; uniform float u_radius; uniform float u_pad;
uniform vec4 u_c1; uniform vec4 u_c2; uniform float u_gloss;
uniform sampler2D u_tex;
float sd() { vec2 q = abs(v_p) - u_half + u_radius; return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - u_radius; }
float mask() { return clamp(0.5 - sd(), 0.0, 1.0); }
"#;

const FS_SOLID: &str = "void main(){ vec4 c = mix(u_c1, u_c2, v_uv.y); float a = c.a * mask(); gl_FragColor = vec4(c.rgb * a, a); }";
const FS_IMAGE: &str = "void main(){ vec4 t = texture2D(u_tex, v_uv) * u_c1.a;
  float g = u_gloss * 0.22 * smoothstep(1.0, 0.0, length((v_uv - vec2(0.5, -0.15)) * vec2(1.0, 1.25)));
  gl_FragColor = vec4(t.rgb + g * t.a, t.a) * mask(); }";
const FS_TEXT: &str = "void main(){ float a = texture2D(u_tex, v_uv).a * u_c1.a; gl_FragColor = vec4(u_c1.rgb * a, a); }";
const FS_SHADOW: &str = "void main(){ float a = 1.0 - smoothstep(-u_pad, u_pad, sd()); a = a * a * u_c1.a; gl_FragColor = vec4(u_c1.rgb * a, a); }";
const FS_GLASS: &str = "void main(){ vec3 b = texture2D(u_tex, v_s).rgb; float m = mask() * u_c1.a;
  float edge = smoothstep(-2.5, -0.5, sd()) * 0.10;
  gl_FragColor = vec4((b * 1.15 + u_c1.rgb + edge) * m, m); }";
const FS_GEAR: &str = "void main(){ float r = length(v_p); float t = cos(atan(v_p.y, v_p.x) * 8.0);
  float R = u_half.x * (0.80 + 0.14 * smoothstep(-0.35, 0.35, t));
  float m = clamp(R - r + 0.5, 0.0, 1.0) * clamp(r - u_half.x * 0.34 + 0.5, 0.0, 1.0) * u_c1.a;
  gl_FragColor = vec4(u_c1.rgb * m, m); }";
/// Ampliación del fondo con ruido leve: evita bandas en los degradados.
const FS_BLIT: &str = "void main(){ float n = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453);
  gl_FragColor = vec4(texture2D(u_tex, v_s).rgb + (n - 0.5) / 160.0, 1.0) * u_c1.a; }";
/// Fondo a pantalla completa: oscurece abajo (dock y título) y arriba a la derecha (reloj).
const FS_WALL: &str = "void main(){ vec3 c = texture2D(u_tex, v_uv).rgb;
  float k = 1.0 - 0.58 * smoothstep(0.42, 0.95, v_uv.y);
  k *= 1.0 - 0.50 * smoothstep(0.42, 0.0, length((v_uv - vec2(0.92, 0.06)) * vec2(1.0, 0.9)));
  gl_FragColor = vec4(c * k, 1.0) * u_c1.a; }";
const FS_BG: &str = "void main(){ vec2 p = v_s; vec3 c = mix(vec3(0.030,0.034,0.052), vec3(0.070,0.076,0.110), p.y);
  float a = smoothstep(0.95, 0.0, length((p - vec2(0.22, 0.88)) * vec2(1.1, 1.0)));
  float b = smoothstep(0.90, 0.0, length((p - vec2(0.90, 0.30)) * vec2(1.0, 1.1)));
  c += u_c1.rgb * a * 0.62 + u_c1.brg * b * 0.20 + u_c1.rgb * b * 0.16;
  gl_FragColor = vec4(c, 1.0); }";

struct Prog {
    p: glow::Program,
    rect: Option<glow::UniformLocation>,
    half: Option<glow::UniformLocation>,
    pad: Option<glow::UniformLocation>,
    radius: Option<glow::UniformLocation>,
    c1: Option<glow::UniformLocation>,
    c2: Option<glow::UniformLocation>,
    gloss: Option<glow::UniformLocation>,
}

struct Text {
    tex: glow::Texture,
    w: f32,
    h: f32,
    base: f32,
    used: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Bold,
    Body,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy)]
pub struct Rect {
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
}

/// Un fondo en la GPU: imagen completa y versión pequeña ya desenfocada para el cristal.
#[derive(Clone, Copy, PartialEq)]
pub struct Wall {
    pub full: glow::Texture,
    pub blur: glow::Texture,
}

/// Lo que se ve detrás de la interfaz.
#[derive(Clone, Copy, PartialEq)]
pub struct Backdrop {
    pub tint: [f32; 3],
    pub old: Option<Wall>,
    pub new: Option<Wall>,
    /// Fundido de `old` a `new`.
    pub mix: f32,
    /// 0 nítido, 1 desenfocado.
    pub blur: f32,
}

pub struct Gfx {
    egl: Egl,
    dpy: egl::Display,
    cfg: egl::Config,
    ctx: egl::Context,
    surf: Option<egl::Surface>,
    size: (i32, i32),
    gl: glow::Context,
    solid: Prog,
    image: Prog,
    text: Prog,
    shadow: Prog,
    glass: Prog,
    gear: Prog,
    blit: Prog,
    bg: Prog,
    wall: Prog,
    bg_tex: glow::Texture,
    bg_fbo: glow::Framebuffer,
    bg_key: Option<Backdrop>,
    fonts: [Font; 2],
    texts: HashMap<(String, u32, Face), Text>,
    frame: u64,
}

fn fail<E: std::fmt::Display>(what: &'static str) -> impl Fn(E) -> String {
    move |e| format!("{what}: {e}")
}

impl Gfx {
    pub fn new(window: *mut std::ffi::c_void) -> Result<Self, String> {
        let egl = Egl::new(egl::Static);
        let dpy = unsafe { egl.get_display(egl::DEFAULT_DISPLAY) }.ok_or("sin display EGL")?;
        egl.initialize(dpy).map_err(fail("eglInitialize"))?;
        let attrs = [
            egl::RED_SIZE, 8, egl::GREEN_SIZE, 8, egl::BLUE_SIZE, 8,
            egl::SURFACE_TYPE, egl::WINDOW_BIT, egl::RENDERABLE_TYPE, egl::OPENGL_ES2_BIT, egl::NONE,
        ];
        let cfg = egl.choose_first_config(dpy, &attrs).map_err(fail("eglChooseConfig"))?.ok_or("sin config EGL")?;
        let ctx = egl
            .create_context(dpy, cfg, None, &[egl::CONTEXT_CLIENT_VERSION, 2, egl::NONE])
            .map_err(fail("eglCreateContext"))?;
        let surf = unsafe { egl.create_window_surface(dpy, cfg, window, None) }.map_err(fail("eglCreateWindowSurface"))?;
        egl.make_current(dpy, Some(surf), Some(surf), Some(ctx)).map_err(fail("eglMakeCurrent"))?;
        let gl = unsafe {
            glow::Context::from_loader_function(|s| egl.get_proc_address(s).map_or(std::ptr::null(), |f| f as *const _))
        };
        let font = |b: &[u8]| Font::from_bytes(b, FontSettings::default());
        let fonts = [
            font(include_bytes!("../assets/InterDisplay-SemiBold.ttf"))?,
            font(include_bytes!("../assets/Inter-Medium.ttf"))?,
        ];
        let (bg_tex, bg_fbo) = unsafe {
            let vbo = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            let quad: [f32; 8] = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
            let bytes = std::slice::from_raw_parts(quad.as_ptr().cast::<u8>(), 32);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let tex = upload(&gl, BG_W, BG_H, glow::RGBA, None)?;
            let fbo = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            (tex, fbo)
        };
        let mut g = Gfx {
            solid: prog(&gl, FS_SOLID)?,
            image: prog(&gl, FS_IMAGE)?,
            text: prog(&gl, FS_TEXT)?,
            shadow: prog(&gl, FS_SHADOW)?,
            glass: prog(&gl, FS_GLASS)?,
            gear: prog(&gl, FS_GEAR)?,
            blit: prog(&gl, FS_BLIT)?,
            bg: prog(&gl, FS_BG)?,
            wall: prog(&gl, FS_WALL)?,
            egl, dpy, cfg, ctx, surf: Some(surf), size: (0, 0), gl, bg_tex, bg_fbo,
            bg_key: None, fonts, texts: HashMap::new(), frame: 0,
        };
        g.update_size();
        Ok(g)
    }

    fn update_size(&mut self) {
        if let Some(s) = self.surf {
            let q = |a| self.egl.query_surface(self.dpy, s, a).unwrap_or(0);
            self.size = (q(egl::WIDTH), q(egl::HEIGHT));
        }
    }

    pub fn attach(&mut self, window: *mut std::ffi::c_void) -> Result<(), String> {
        self.detach();
        let s = unsafe { self.egl.create_window_surface(self.dpy, self.cfg, window, None) }.map_err(fail("eglCreateWindowSurface"))?;
        self.surf = Some(s);
        self.egl.make_current(self.dpy, Some(s), Some(s), Some(self.ctx)).map_err(fail("eglMakeCurrent"))?;
        self.update_size();
        Ok(())
    }

    /// Android destruye la ventana al salir; el contexto y las texturas se conservan.
    pub fn detach(&mut self) {
        if let Some(s) = self.surf.take() {
            let _ = self.egl.make_current(self.dpy, None, None, None);
            let _ = self.egl.destroy_surface(self.dpy, s);
        }
    }

    pub fn ready(&self) -> bool {
        self.surf.is_some()
    }

    pub fn image_texture(&self, w: i32, h: i32, rgba: &[u8]) -> Option<glow::Texture> {
        upload(&self.gl, w, h, glow::RGBA, Some(rgba)).ok()
    }

    pub fn delete_texture(&self, t: glow::Texture) {
        unsafe { self.gl.delete_texture(t) }
    }

    pub fn delete_wall(&self, w: Wall) {
        self.delete_texture(w.full);
        self.delete_texture(w.blur);
    }

    pub fn begin(&mut self, b: Backdrop) {
        self.frame += 1;
        let full = Rect { cx: 960.0, cy: 540.0, w: 1920.0, h: 1080.0 };
        let c = [b.tint[0], b.tint[1], b.tint[2], 1.0];
        let a = |v: f32| [1.0, 1.0, 1.0, v];
        // La versión desenfocada no depende de `blur`: solo se rehace al cambiar de color o de fondo.
        let key = Backdrop { blur: 0.0, ..b };
        unsafe {
            if self.bg_key != Some(key) {
                self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.bg_fbo));
                self.gl.viewport(0, 0, BG_W, BG_H);
                self.gl.disable(glow::BLEND);
                self.quad(&self.bg, full, 0.0, 0.0, c, c, 0.0, None);
                self.gl.enable(glow::BLEND);
                if let Some(w) = b.old {
                    self.quad(&self.wall, full, 0.0, 0.0, a(1.0), c, 0.0, Some(w.blur));
                }
                if let Some(w) = b.new {
                    self.quad(&self.wall, full, 0.0, 0.0, a(b.mix), c, 0.0, Some(w.blur));
                }
                self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                self.bg_key = Some(key);
            }
            self.gl.viewport(0, 0, self.size.0, self.size.1);
            // Solo se pintan las capas que se ven: en reposo es una única pasada.
            let solid = b.new.is_some() && b.mix >= 1.0;
            let base = if solid { b.new } else { b.old };
            self.gl.disable(glow::BLEND);
            match base {
                Some(w) if b.blur < 1.0 => self.quad(&self.wall, full, 0.0, 0.0, a(1.0), c, 0.0, Some(w.full)),
                _ => self.quad(&self.blit, full, 0.0, 0.0, a(1.0), c, 0.0, Some(self.bg_tex)),
            }
            self.gl.enable(glow::BLEND);
            if b.blur < 1.0 {
                if let (false, Some(w)) = (solid, b.new) {
                    self.quad(&self.wall, full, 0.0, 0.0, a(b.mix), c, 0.0, Some(w.full));
                }
                if b.blur > 0.0 && (b.new.is_some() || b.old.is_some()) {
                    self.quad(&self.blit, full, 0.0, 0.0, a(b.blur), c, 0.0, Some(self.bg_tex));
                }
            }
        }
    }

    pub fn end(&mut self) {
        // Libera textos que llevan rato sin verse (reloj, títulos antiguos).
        let (frame, gl) = (self.frame, &self.gl);
        self.texts.retain(|_, t| {
            let keep = frame - t.used < 240;
            if !keep {
                unsafe { gl.delete_texture(t.tex) }
            }
            keep
        });
        if let Some(s) = self.surf {
            if let Err(e) = self.egl.swap_buffers(self.dpy, s) {
                log::warn!("eglSwapBuffers: {e}");
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn quad(&self, p: &Prog, r: Rect, radius: f32, pad: f32, c1: Color, c2: Color, gloss: f32, tex: Option<glow::Texture>) {
        let gl = &self.gl;
        unsafe {
            gl.use_program(Some(p.p));
            if tex.is_some() {
                gl.bind_texture(glow::TEXTURE_2D, tex);
            }
            gl.uniform_4_f32(p.rect.as_ref(), r.cx, r.cy, r.w, r.h);
            gl.uniform_2_f32(p.half.as_ref(), r.w / 2.0, r.h / 2.0);
            gl.uniform_1_f32(p.pad.as_ref(), pad);
            gl.uniform_1_f32(p.radius.as_ref(), radius);
            gl.uniform_4_f32(p.c1.as_ref(), c1[0], c1[1], c1[2], c1[3]);
            gl.uniform_4_f32(p.c2.as_ref(), c2[0], c2[1], c2[2], c2[3]);
            gl.uniform_1_f32(p.gloss.as_ref(), gloss);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        }
    }

    pub fn fill(&self, r: Rect, radius: f32, top: Color, bottom: Color) {
        self.quad(&self.solid, r, radius, 1.0, top, bottom, 0.0, None);
    }

    pub fn image(&self, r: Rect, radius: f32, tex: glow::Texture, alpha: f32, gloss: f32) {
        self.quad(&self.image, r, radius, 0.0, [1.0, 1.0, 1.0, alpha], [0.0; 4], gloss, Some(tex));
    }

    pub fn shadow(&self, r: Rect, radius: f32, blur: f32, alpha: f32) {
        self.quad(&self.shadow, r, radius, blur, [0.0, 0.0, 0.0, alpha], [0.0; 4], 0.0, None);
    }

    pub fn glass(&self, r: Rect, radius: f32, lift: f32, alpha: f32) {
        self.quad(&self.glass, r, radius, 1.0, [lift, lift, lift, alpha], [0.0; 4], 0.0, Some(self.bg_tex));
    }

    pub fn gear(&self, cx: f32, cy: f32, size: f32, alpha: f32) {
        self.quad(&self.gear, Rect { cx, cy, w: size, h: size }, 0.0, 1.0, [1.0, 1.0, 1.0, alpha], [0.0; 4], 0.0, None);
    }

    /// `y` es la línea base. Recorta con puntos suspensivos si supera `max`.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, s: &str, face: Face, px: f32, x: f32, y: f32, align: Align, max: f32, color: Color) {
        if s.trim().is_empty() || color[3] < 0.004 {
            return;
        }
        let font = &self.fonts[face as usize];
        let mut s = s.to_string();
        if width(font, &s, px) > max {
            while !s.is_empty() && width(font, &format!("{s}…"), px) > max {
                s.pop();
            }
            s = format!("{}…", s.trim_end());
        }
        let key = (s, px as u32, face);
        if !self.texts.contains_key(&key) {
            let (w, h, base, data) = raster(font, &key.0, px);
            let Ok(tex) = upload(&self.gl, w as i32, h as i32, glow::ALPHA, Some(&data)) else { return };
            self.texts.insert(key.clone(), Text { tex, w: w as f32, h: h as f32, base, used: 0 });
        }
        let frame = self.frame;
        let Some(t) = self.texts.get_mut(&key) else { return };
        t.used = frame;
        let (tex, w, h, base) = (t.tex, t.w, t.h, t.base);
        let left = match align {
            Align::Left => x,
            Align::Center => x - w / 2.0,
            Align::Right => x - w,
        };
        let r = Rect { cx: left.round() + w / 2.0, cy: (y - base).round() + h / 2.0, w, h };
        self.quad(&self.text, r, 0.0, 0.0, color, [0.0; 4], 0.0, Some(tex));
    }
}

impl Drop for Gfx {
    fn drop(&mut self) {
        self.detach();
        let _ = self.egl.destroy_context(self.dpy, self.ctx);
    }
}

fn advance(font: &Font, prev: Option<char>, c: char, px: f32) -> f32 {
    prev.and_then(|p| font.horizontal_kern(p, c, px)).unwrap_or(0.0)
}

fn width(font: &Font, s: &str, px: f32) -> f32 {
    let mut prev = None;
    s.chars()
        .map(|c| {
            let k = advance(font, prev, c, px);
            prev = Some(c);
            k + font.metrics(c, px).advance_width
        })
        .sum()
}

fn raster(font: &Font, s: &str, px: f32) -> (usize, usize, f32, Vec<u8>) {
    let m = font.horizontal_line_metrics(px);
    let (asc, desc) = m.map_or((px, px * 0.3), |m| (m.ascent, -m.descent));
    let w = width(font, s, px).ceil() as usize + 4;
    let h = (asc + desc).ceil() as usize + 4;
    let base = asc.ceil() + 1.0;
    let mut out = vec![0u8; w * h];
    let (mut x, mut prev) = (2.0f32, None);
    for c in s.chars() {
        x += advance(font, prev, c, px);
        prev = Some(c);
        let (g, bits) = font.rasterize(c, px);
        let gx = x.round() as i32 + g.xmin;
        let gy = base as i32 - g.height as i32 - g.ymin;
        for row in 0..g.height as i32 {
            for col in 0..g.width as i32 {
                let (px_, py_) = (gx + col, gy + row);
                if px_ >= 0 && py_ >= 0 && (px_ as usize) < w && (py_ as usize) < h {
                    let o = &mut out[py_ as usize * w + px_ as usize];
                    *o = (*o).max(bits[row as usize * g.width + col as usize]);
                }
            }
        }
        x += g.advance_width;
    }
    (w, h, base, out)
}

fn upload(gl: &glow::Context, w: i32, h: i32, fmt: u32, data: Option<&[u8]>) -> Result<glow::Texture, String> {
    unsafe {
        let t = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(t));
        for (k, v) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
        }
        gl.tex_image_2d(glow::TEXTURE_2D, 0, fmt as i32, w, h, 0, fmt, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(data));
        Ok(t)
    }
}

fn prog(gl: &glow::Context, body: &str) -> Result<Prog, String> {
    unsafe {
        let p = gl.create_program()?;
        for (kind, src) in [(glow::VERTEX_SHADER, VS.to_string()), (glow::FRAGMENT_SHADER, format!("{FS_HEAD}{body}"))] {
            let s = gl.create_shader(kind)?;
            gl.shader_source(s, &src);
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) {
                return Err(format!("shader: {}\n{body}", gl.get_shader_info_log(s)));
            }
            gl.attach_shader(p, s);
        }
        gl.bind_attrib_location(p, 0, "a");
        gl.link_program(p);
        if !gl.get_program_link_status(p) {
            return Err(format!("link: {}", gl.get_program_info_log(p)));
        }
        let u = |n| gl.get_uniform_location(p, n);
        Ok(Prog {
            p, rect: u("u_rect"), half: u("u_half"), pad: u("u_pad"), radius: u("u_radius"),
            c1: u("u_c1"), c2: u("u_c2"), gloss: u("u_gloss"),
        })
    }
}
