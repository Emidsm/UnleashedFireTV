//! TV Home: launcher para Fire TV con aspecto de tvOS.
mod android;
mod gfx;

use android::{AppInfo, Job, Reply, SETTINGS};
use android_activity::input::{InputEvent, KeyAction, Keycode};
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent};
use gfx::{Align, Backdrop, Face, Gfx, Rect, Wall};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

const COLS: usize = 5;
// Muchas teles recortan los bordes (overscan): todo queda dentro del 5 % de margen seguro.
const SAFE_L: f32 = 96.0;
const SAFE_R: f32 = 1920.0 - SAFE_L;
const DOCK_PAD: f32 = 36.0;
const TW: f32 = 300.0;
const TH: f32 = TW * 9.0 / 16.0;
const PITCH_X: f32 = (SAFE_R - SAFE_L - 2.0 * DOCK_PAD - TW) / (COLS - 1) as f32;
const LEFT: f32 = SAFE_L + DOCK_PAD + TW / 2.0;
const DOCK_Y: f32 = 836.0;
const ROW1_Y: f32 = 1098.0;
const PITCH_Y: f32 = 246.0;
/// Cada cuánto cambia el fondo si la pantalla sigue en inicio.
const WALL_EVERY: Duration = Duration::from_secs(150);
const RADIUS: f32 = 22.0;
const FAVORITES: &[&str] = &[
    "com.amazon.firetv.youtube",
    "com.netflix.ninja",
    "com.disney.disneyplus",
    "com.amazon.firebat",
    "com.spotify.tv.android",
];
const DEFAULT_TINT: [f32; 3] = [0.20, 0.28, 0.55];

struct Tile {
    app: AppInfo,
    tex: Option<(glow::Texture, bool)>,
    color: [f32; 3],
    /// Color liso del borde del icono: el mosaico se pinta igual y el icono se funde con él.
    plate: Option<[f32; 3]>,
    x: f32,
    y: f32,
    focus: f32,
    fade: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Open,
    Move,
    Hide,
    Info,
    Uninstall,
    ShowHidden,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Action::Open => "Abrir",
            Action::Move => "Mover",
            Action::Hide => "Ocultar",
            Action::Info => "Información",
            Action::Uninstall => "Desinstalar",
            Action::ShowHidden => "Mostrar apps ocultas",
        }
    }
}

enum Mode {
    Browse,
    Menu { items: Vec<Action>, sel: usize },
    Move,
    Launch { t: f32, sent: bool },
}

struct Ui {
    all: Vec<AppInfo>,
    tiles: Vec<Tile>,
    order: Vec<String>,
    hidden: Vec<String>,
    sel: usize,
    scroll: f32,
    tint: [f32; 3],
    menu_a: f32,
    wall: Option<Wall>,
    wall_old: Option<Wall>,
    wall_mix: f32,
    wall_turn: usize,
    wall_at: Option<Instant>,
    mode: Mode,
    ok_down: bool,
    jobs: Sender<Job>,
    dir: Option<PathBuf>,
}

fn slot(i: usize) -> (f32, f32) {
    let (row, col) = (i / COLS, i % COLS);
    let y = if row == 0 { DOCK_Y } else { ROW1_Y + (row - 1) as f32 * PITCH_Y };
    (LEFT + col as f32 * PITCH_X, y)
}

/// Suavizado exponencial independiente de los fps. Devuelve si sigue en movimiento.
fn ease(v: &mut f32, target: f32, speed: f32, dt: f32, eps: f32) -> bool {
    *v += (target - *v) * (1.0 - (-dt * speed).exp());
    if (target - *v).abs() < eps {
        *v = target;
        return false;
    }
    true
}

/// Color representativo de una imagen, dando más peso a los píxeles saturados.
fn dominant(rgba: &[u8]) -> [f32; 3] {
    let (mut sum, mut total) = ([0.0f32; 3], 0.0f32);
    for p in rgba.chunks_exact(4).step_by(23) {
        if p[3] < 128 {
            continue;
        }
        let (hi, lo) = (p[0].max(p[1]).max(p[2]) as f32, p[0].min(p[1]).min(p[2]) as f32);
        let w = 0.02 + (hi - lo) / 255.0;
        for c in 0..3 {
            sum[c] += p[c] as f32 / 255.0 * w;
        }
        total += w;
    }
    if total <= 0.0 {
        return DEFAULT_TINT;
    }
    let c = sum.map(|v| v / total);
    let hi = c[0].max(c[1]).max(c[2]).max(0.01);
    // Limita el brillo para que el texto blanco siempre se lea.
    c.map(|v| v / hi * hi.clamp(0.25, 0.62))
}

/// Si el borde de un icono es de un solo color opaco, lo devuelve.
/// Muestrea el centro de cada lado, hacia dentro, porque las esquinas suelen ser redondas.
fn plate(rgba: &[u8], w: usize, h: usize) -> Option<[f32; 3]> {
    let px = |x: usize, y: usize| <[u8; 4]>::try_from(&rgba[(y * w + x) * 4..][..4]).unwrap();
    let inset = |n: usize| (n / 25).max(2);
    let mut seen = Vec::new();
    for k in 3..=7 {
        let (x, y) = (w * k / 10, h * k / 10);
        seen.extend([px(x, inset(h)), px(x, h - 1 - inset(h)), px(inset(w), y), px(w - 1 - inset(w), y)]);
    }
    let first = seen[0];
    let same = |p: &[u8; 4]| p[3] > 250 && p.iter().zip(&first).all(|(a, b)| a.abs_diff(*b) <= 10);
    seen.iter().all(same).then(|| [0, 1, 2].map(|c| first[c] as f32 / 255.0))
}

impl Ui {
    fn new(jobs: Sender<Job>, dir: Option<PathBuf>) -> Self {
        let read = |n: &str| -> Vec<String> {
            dir.as_ref()
                .and_then(|d| std::fs::read_to_string(d.join(n)).ok())
                .map(|s| s.lines().map(str::to_string).collect())
                .unwrap_or_default()
        };
        let mut order = read("order.txt");
        if order.is_empty() {
            order = FAVORITES.iter().map(|s| s.to_string()).collect();
        }
        Ui {
            hidden: read("hidden.txt"),
            order, all: vec![], tiles: vec![], sel: 0, scroll: 0.0, tint: DEFAULT_TINT,
            menu_a: 0.0,
            wall: None, wall_old: None, wall_mix: 0.0, wall_at: None,
            // Empieza en un fondo distinto cada vez que arranca el proceso.
            wall_turn: unsafe { libc::time(std::ptr::null_mut()) } as u32 as usize / 7,
            mode: Mode::Browse, ok_down: false, jobs, dir,
        }
    }

    fn save(&self) {
        let Some(d) = &self.dir else { return };
        for (name, list) in [("order.txt", &self.order), ("hidden.txt", &self.hidden)] {
            let tmp = d.join(format!("{name}.tmp"));
            if let Err(e) = std::fs::write(&tmp, list.join("\n")).and_then(|_| std::fs::rename(&tmp, d.join(name))) {
                log::warn!("no se pudo guardar {name}: {e}");
            }
        }
    }

    fn job(&self, j: Job) {
        let _ = self.jobs.send(j);
    }

    fn next_wall(&mut self) {
        self.wall_at = Some(Instant::now());
        self.wall_turn = self.wall_turn.wrapping_add(1);
        self.job(Job::Wall(self.wall_turn));
    }

    fn rebuild(&mut self, gfx: Option<&Gfx>) {
        let focused = self.tiles.get(self.sel).map(|t| t.app.pkg.clone());
        let mut old = std::mem::take(&mut self.tiles);
        let mut apps: Vec<AppInfo> = self.all.iter().filter(|a| !self.hidden.contains(&a.pkg)).cloned().collect();
        let rank = |p: &str| self.order.iter().position(|o| o == p).unwrap_or(usize::MAX);
        // Si Ajustes está al final, ahí se queda: las apps nuevas entran antes.
        let tail = self.order.last().is_some_and(|p| p == SETTINGS);
        apps.sort_by_key(|a| if tail && a.pkg == SETTINGS { usize::MAX } else { rank(&a.pkg) }); // estable: el resto queda alfabético
        for (i, app) in apps.into_iter().enumerate() {
            let tile = match old.iter().position(|t| t.app == app) {
                Some(k) => old.swap_remove(k),
                None => {
                    if app.pkg != SETTINGS {
                        self.job(Job::Art(app.clone()));
                    }
                    let (x, y) = slot(i);
                    let color = if app.pkg == SETTINGS { [0.36, 0.38, 0.43] } else { [0.22, 0.24, 0.30] };
                    Tile { app, tex: None, color, plate: None, x, y, focus: 0.0, fade: 0.0 }
                }
            };
            self.tiles.push(tile);
        }
        if let Some(g) = gfx {
            old.iter().filter_map(|t| t.tex).for_each(|(t, _)| g.delete_texture(t));
        }
        self.sel = focused
            .and_then(|p| self.tiles.iter().position(|t| t.app.pkg == p))
            .unwrap_or(self.sel)
            .min(self.tiles.len().saturating_sub(1));
    }

    fn reply(&mut self, r: Reply, gfx: Option<&Gfx>) {
        match r {
            Reply::Apps(a) => {
                if a != self.all {
                    self.all = a;
                    self.mode = Mode::Browse;
                    self.rebuild(gfx);
                }
            }
            Reply::Art(pkg, art) => {
                let (Some(g), Some(t)) = (gfx, self.tiles.iter_mut().find(|t| t.app.pkg == pkg)) else { return };
                t.color = dominant(&art.rgba);
                t.plate = if art.wide { None } else { plate(&art.rgba, art.w as usize, art.h as usize) };
                let new = g.image_texture(art.w, art.h, &art.rgba).map(|x| (x, art.wide));
                if let Some((old, _)) = std::mem::replace(&mut t.tex, new) {
                    g.delete_texture(old);
                }
                t.fade = 0.0;
            }
            Reply::Wall(Some(a)) => {
                let Some(g) = gfx else { return };
                let Some(full) = g.image_texture(a.w, a.h, &a.rgba) else { return };
                let Some(blur) = g.image_texture(a.blur.0, a.blur.1, &a.blur.2) else { return g.delete_texture(full) };
                if let Some(w) = self.wall_old.take() {
                    g.delete_wall(w);
                }
                self.wall_old = self.wall.replace(Wall { full, blur });
                self.wall_mix = 0.0;
            }
            Reply::Wall(None) => {}
            Reply::OpenFailed => self.mode = Mode::Browse,
        }
    }

    fn step(&self, key: Keycode) -> Option<usize> {
        let (i, n) = (self.sel, self.tiles.len());
        match key {
            Keycode::DpadLeft if i % COLS > 0 => Some(i - 1),
            Keycode::DpadRight if i % COLS < COLS - 1 && i + 1 < n => Some(i + 1),
            Keycode::DpadUp if i >= COLS => Some(i - COLS),
            Keycode::DpadDown if i / COLS < n.saturating_sub(1) / COLS => Some((i + COLS).min(n - 1)),
            _ => None,
        }
    }

    fn open_menu(&mut self) {
        let Some(t) = self.tiles.get(self.sel) else { return };
        let mut items = vec![Action::Open, Action::Move];
        if t.app.pkg != SETTINGS {
            items.extend([Action::Hide, Action::Info]);
            if !t.app.system {
                items.push(Action::Uninstall);
            }
        }
        if !self.hidden.is_empty() {
            items.push(Action::ShowHidden);
        }
        self.mode = Mode::Menu { items, sel: 0 };
    }

    fn act(&mut self, a: Action, gfx: Option<&Gfx>) {
        self.mode = Mode::Browse;
        let Some(pkg) = self.tiles.get(self.sel).map(|t| t.app.pkg.clone()) else { return };
        match a {
            Action::Open => self.mode = Mode::Launch { t: 0.0, sent: false },
            Action::Move => self.mode = Mode::Move,
            Action::Info => self.job(Job::Info(pkg)),
            Action::Uninstall => self.job(Job::Uninstall(pkg)),
            Action::Hide => {
                self.hidden.push(pkg);
                self.save();
                self.rebuild(gfx);
            }
            Action::ShowHidden => {
                self.hidden.clear();
                self.save();
                self.rebuild(gfx);
            }
        }
    }

    /// Devuelve true si la tecla es nuestra.
    fn key(&mut self, key: Keycode, down: bool, repeat: i32, gfx: Option<&Gfx>) -> bool {
        let ok = matches!(key, Keycode::DpadCenter | Keycode::Enter | Keycode::ButtonA | Keycode::NumpadEnter);
        let arrow = matches!(key, Keycode::DpadLeft | Keycode::DpadRight | Keycode::DpadUp | Keycode::DpadDown);
        if !ok && !arrow && !matches!(key, Keycode::Back | Keycode::Menu) {
            return false;
        }
        let next = self.step(key);
        match &mut self.mode {
            Mode::Launch { .. } => {}
            Mode::Browse => {
                if ok && down && repeat == 0 {
                    self.ok_down = true;
                } else if ok && down && self.ok_down {
                    self.ok_down = false; // mantener pulsado
                    self.open_menu();
                } else if ok && !down && self.ok_down {
                    self.ok_down = false;
                    self.act(Action::Open, gfx);
                } else if down && arrow {
                    self.ok_down = false;
                    self.sel = next.unwrap_or(self.sel);
                } else if down && repeat == 0 && key == Keycode::Menu {
                    self.open_menu();
                } else if down && key == Keycode::Back {
                    self.sel = 0;
                }
            }
            Mode::Menu { items, sel } => {
                if !down {
                } else if key == Keycode::DpadUp {
                    *sel = sel.saturating_sub(1);
                } else if key == Keycode::DpadDown {
                    *sel = (*sel + 1).min(items.len() - 1);
                } else if ok && repeat == 0 {
                    let a = items[*sel];
                    self.act(a, gfx);
                } else if repeat == 0 && matches!(key, Keycode::Back | Keycode::Menu) {
                    self.mode = Mode::Browse;
                }
            }
            Mode::Move => {
                if let (true, Some(n)) = (down && arrow, next) {
                    let t = self.tiles.remove(self.sel);
                    self.tiles.insert(n, t);
                    self.sel = n;
                } else if down && repeat == 0 && !arrow {
                    self.order = self.tiles.iter().map(|t| t.app.pkg.clone()).collect();
                    self.save();
                    self.mode = Mode::Browse;
                }
            }
        }
        true
    }

    /// Avanza animaciones; true si hay que seguir dibujando.
    fn update(&mut self, dt: f32) -> bool {
        let mut busy = false;
        let moving = matches!(self.mode, Mode::Move);
        for (i, t) in self.tiles.iter_mut().enumerate() {
            let (x, y) = slot(i);
            let f = if i != self.sel { 0.0 } else if moving { 1.35 } else { 1.0 };
            busy |= ease(&mut t.x, x, 14.0, dt, 0.3);
            busy |= ease(&mut t.y, y, 14.0, dt, 0.3);
            busy |= ease(&mut t.focus, f, 15.0, dt, 0.003);
            if t.tex.is_some() {
                busy |= ease(&mut t.fade, 1.0, 9.0, dt, 0.004);
            }
        }
        let row = self.sel / COLS;
        let target = if row == 0 { 0.0 } else { slot(row * COLS).1 - 560.0 };
        busy |= ease(&mut self.scroll, target, 11.0, dt, 0.3);
        let tint = self.tiles.get(self.sel).map_or(DEFAULT_TINT, |t| t.color);
        for c in 0..3 {
            busy |= ease(&mut self.tint[c], tint[c], 5.0, dt, 0.002);
        }
        if self.wall.is_some() && self.wall_mix < 1.0 {
            self.wall_mix = (self.wall_mix + dt / 0.9).min(1.0);
            busy = true; // un cuadro más para soltar el fondo anterior
        }
        let menu = matches!(self.mode, Mode::Menu { .. }) as u8 as f32;
        busy |= ease(&mut self.menu_a, menu, 16.0, dt, 0.004);
        if let Mode::Launch { t, sent } = &mut self.mode {
            *t = (*t + dt / 0.26).min(1.0);
            if *t >= 1.0 && !*sent {
                *sent = true;
                if let Some(tile) = self.tiles.get(self.sel) {
                    if let (true, Some(d)) = (tile.app.pkg == SETTINGS, &self.dir) {
                        let _ = std::fs::write(d.join("open_settings"), ""); // ver HomeService
                    }
                    let _ = self.jobs.send(Job::Open(tile.app.clone()));
                }
            }
            busy |= *t < 1.0;
        }
        busy
    }

    fn draw(&self, g: &mut Gfx) {
        let m = self.wall_mix;
        g.begin(Backdrop {
            tint: self.tint,
            old: self.wall_old,
            new: self.wall,
            mix: m * m * (3.0 - 2.0 * m),
            blur: (self.scroll / 300.0).clamp(0.0, 1.0),
        });
        let white = |a: f32| [1.0, 1.0, 1.0, a];
        let sy = self.scroll;

        // Zona superior: app enfocada.
        let shelf = (1.0 - sy / 260.0).clamp(0.0, 1.0);
        if let Some(t) = self.tiles.get(self.sel) {
            let x = SAFE_L + 8.0;
            g.text(&t.app.label, Face::Bold, 54.0, x, 636.0 - sy, Align::Left, 1200.0, white(shelf));
            let hint = if matches!(self.mode, Mode::Move) {
                "Usa las flechas para mover y OK para terminar"
            } else {
                "Mantén OK para opciones"
            };
            g.text(hint, Face::Body, 25.0, x, 676.0 - sy, Align::Left, 1200.0, white(0.70 * shelf));
        }

        let rows0 = self.tiles.len().min(COLS);
        if rows0 > 0 {
            g.glass(Rect { cx: 960.0, cy: DOCK_Y - sy, w: SAFE_R - SAFE_L, h: TH + 2.0 * DOCK_PAD }, 44.0, 0.085, 0.92);
        }

        for (i, t) in self.tiles.iter().enumerate() {
            if i != self.sel {
                self.tile(g, i, t);
            }
        }
        // El reloj queda bajo el mosaico enfocado pero sobre el resto.
        let (clock, date) = now();
        g.text(&clock, Face::Bold, 40.0, SAFE_R, 100.0, Align::Right, 400.0, white(0.95 * shelf));
        g.text(&date, Face::Body, 26.0, SAFE_R, 138.0, Align::Right, 600.0, white(0.75 * shelf));
        if let Some(t) = self.tiles.get(self.sel) {
            self.tile(g, self.sel, t);
        }

        if self.menu_a > 0.0 {
            self.menu(g);
        }
        if let (Mode::Launch { t, .. }, Some(tile)) = (&self.mode, self.tiles.get(self.sel)) {
            let e = 1.0 - (1.0 - t).powi(3);
            let mix = |a: f32, b: f32| a + (b - a) * e;
            let r = Rect { cx: mix(tile.x, 960.0), cy: mix(tile.y - sy, 540.0), w: mix(TW * 1.14, 1920.0), h: mix(TH * 1.14, 1080.0) };
            let c = tile.color;
            let k = 0.35;
            g.fill(r, RADIUS * (1.0 - e), [c[0] * k, c[1] * k, c[2] * k, e], [0.0, 0.0, 0.0, e]);
        }
        g.end();
    }

    fn tile(&self, g: &mut Gfx, i: usize, t: &Tile) {
        let cy = t.y - self.scroll;
        if !(-200.0..=1280.0).contains(&cy) {
            return;
        }
        let f = t.focus;
        let s = 1.0 + 0.14 * f;
        let r = Rect { cx: t.x, cy: cy - 4.0 * f, w: TW * s, h: TH * s };
        let rad = RADIUS * s;
        if f > 0.01 {
            g.shadow(Rect { cy: r.cy + 22.0 * f, ..r }, rad, 34.0, 0.62 * f.min(1.0));
        }
        let c = t.color;
        let up = |k: f32| [(c[0] * k).min(1.0), (c[1] * k).min(1.0), (c[2] * k).min(1.0), 1.0];
        if !matches!(t.tex, Some((_, true)) if t.fade >= 1.0) {
            match t.plate {
                Some([a, b, c]) => g.fill(r, rad, [a, b, c, 1.0], [a, b, c, 1.0]),
                None => g.fill(r, rad, up(1.18), up(0.62)),
            }
        }
        match t.tex {
            Some((tex, true)) => g.image(r, rad, tex, t.fade, f.min(1.0)),
            Some((tex, false)) => {
                // Con fondo propio llena el alto del mosaico; si no, flota sobre el degradado.
                let k = if t.plate.is_some() { TH } else { 130.0 } * s;
                let cut = if t.plate.is_some() { 0.0 } else { 26.0 * s };
                g.image(Rect { w: k, h: k, ..r }, cut, tex, t.fade, 0.0);
            }
            None if t.app.pkg == SETTINGS => g.gear(r.cx, r.cy, 104.0 * s, 0.95),
            None => {}
        }
        if i >= COLS && f > 0.02 {
            g.text(&t.app.label, Face::Body, 27.0, t.x, cy + TH * 0.57 + 46.0, Align::Center, 350.0, [1.0, 1.0, 1.0, f.min(1.0)]);
        }
    }

    fn menu(&self, g: &mut Gfx) {
        let a = self.menu_a;
        g.fill(Rect { cx: 960.0, cy: 540.0, w: 1920.0, h: 1080.0 }, 0.0, [0.0, 0.0, 0.0, 0.55 * a], [0.0, 0.0, 0.0, 0.55 * a]);
        let Mode::Menu { items, sel } = &self.mode else { return };
        let Some(t) = self.tiles.get(self.sel) else { return };
        let (w, row) = (560.0, 78.0);
        let h = 128.0 + items.len() as f32 * row + 24.0;
        let top = 540.0 - h / 2.0 + (1.0 - a) * 30.0;
        let panel = Rect { cx: 960.0, cy: top + h / 2.0, w, h };
        g.shadow(Rect { cy: panel.cy + 20.0, ..panel }, 40.0, 50.0, 0.6 * a);
        g.glass(panel, 40.0, 0.11, a);
        g.text(&t.app.label, Face::Bold, 38.0, 960.0, top + 78.0, Align::Center, w - 80.0, [1.0, 1.0, 1.0, a]);
        for (i, it) in items.iter().enumerate() {
            let cy = top + 128.0 + (i as f32 + 0.5) * row;
            let on = i == *sel;
            if on {
                let c = [0.96, 0.96, 0.98, a];
                g.fill(Rect { cx: 960.0, cy, w: w - 48.0, h: row - 8.0 }, 20.0, c, c);
            }
            let col = match (on, *it == Action::Uninstall) {
                (true, true) => [0.80, 0.08, 0.10, a],
                (true, false) => [0.06, 0.06, 0.08, a],
                (false, true) => [1.0, 0.52, 0.50, a],
                (false, false) => [1.0, 1.0, 1.0, 0.92 * a],
            };
            g.text(it.label(), Face::Body, 30.0, 960.0, cy + 11.0, Align::Center, w - 90.0, col);
        }
    }
}

fn local() -> libc::tm {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm
    }
}

fn now() -> (String, String) {
    const D: [&str; 7] = ["Domingo", "Lunes", "Martes", "Miércoles", "Jueves", "Viernes", "Sábado"];
    const M: [&str; 12] = [
        "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre",
    ];
    let t = local();
    (
        format!("{}:{:02}", t.tm_hour, t.tm_min),
        format!("{}, {} de {}", D[t.tm_wday as usize % 7], t.tm_mday, M[t.tm_mon as usize % 12]),
    )
}

#[no_mangle]
fn android_main(app: AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_tag("tvhome").with_max_level(log::LevelFilter::Info));
    let (jobs, replies) = android::spawn(&app);
    let mut ui = Ui::new(jobs, app.internal_data_path());
    ui.job(Job::Query);
    let mut gfx: Option<Gfx> = None;
    let mut dirty = true;
    let mut last = Instant::now();

    loop {
        let visible = gfx.as_ref().is_some_and(Gfx::ready);
        // Sin animación no se dibuja: solo despierta para cambiar el minuto.
        let wait = match (visible, dirty) {
            (true, true) => Some(Duration::ZERO),
            (true, false) => Some(Duration::from_secs(61 - (local().tm_sec as u64).min(60))),
            (false, _) => None,
        };
        let mut quit = false;
        app.poll_events(wait, |ev| match ev {
            PollEvent::Timeout => dirty = true,
            PollEvent::Main(m) => match m {
                MainEvent::InitWindow { .. } => {
                    if let Some(w) = app.native_window() {
                        let ptr = w.ptr().as_ptr().cast();
                        let r = match gfx.as_mut() {
                            Some(g) => g.attach(ptr),
                            None => Gfx::new(ptr).map(|g| gfx = Some(g)),
                        };
                        if let Err(e) = r {
                            log::error!("graficos: {e}");
                        }
                    }
                    dirty = true;
                }
                MainEvent::TerminateWindow { .. } => {
                    if let Some(g) = gfx.as_mut() {
                        g.detach();
                    }
                }
                MainEvent::Resume { .. } => {
                    ui.mode = Mode::Browse;
                    ui.ok_down = false;
                    ui.next_wall();
                    ui.job(Job::Query); // detecta apps instaladas o quitadas
                    dirty = true;
                }
                MainEvent::WindowResized { .. } | MainEvent::RedrawNeeded { .. } | MainEvent::GainedFocus => dirty = true,
                MainEvent::Destroy => quit = true,
                _ => {}
            },
            _ => {}
        });
        if quit {
            return;
        }
        if gfx.is_some() {
            while let Ok(r) = replies.try_recv() {
                ui.reply(r, gfx.as_ref());
                dirty = true;
            }
        }
        if let Ok(mut it) = app.input_events_iter() {
            while it.next(|ev| match ev {
                InputEvent::KeyEvent(k) => {
                    let down = k.action() == KeyAction::Down;
                    if ui.key(k.key_code(), down, k.repeat_count(), gfx.as_ref()) {
                        dirty = true;
                        InputStatus::Handled
                    } else {
                        InputStatus::Unhandled
                    }
                }
                _ => InputStatus::Unhandled,
            }) {}
        }
        if let Some(g) = gfx.as_mut().filter(|g| g.ready()) {
            if dirty {
                // Tras una pausa larga el primer paso se acota para no saltar la animación.
                let dt = last.elapsed().as_secs_f32().min(1.0 / 30.0);
                last = Instant::now();
                dirty = ui.update(dt);
                ui.draw(g);
                if ui.wall_mix >= 1.0 {
                    if let Some(w) = ui.wall_old.take() {
                        g.delete_wall(w); // en reposo solo queda un fondo en memoria
                    }
                }
                // Solo en reposo, para que la carga nunca coincida con una animación.
                if !dirty && ui.wall_at.is_some_and(|t| t.elapsed() >= WALL_EVERY) {
                    ui.next_wall();
                }
            }
        }
    }
}
