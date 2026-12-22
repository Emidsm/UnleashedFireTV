//! Puente JNI: listar apps, leer sus banners y abrirlas.
use android_activity::{AndroidApp, AndroidAppWaker};
use jni::objects::{GlobalRef, JObject, JObjectArray, JString, JValue};
use jni::{JNIEnv, JavaVM};
use std::sync::mpsc::{channel, Receiver, Sender};

type Res<T> = Result<T, jni::errors::Error>;

pub const SETTINGS: &str = "@settings";
const LAUNCHER: &str = "com.amazon.tv.launcher";
/// Apps de sistema que sí merecen mosaico; el resto son componentes internos.
const SYSTEM_OK: &[&str] = &["com.amazon.firebat", "com.amazon.venezia"];
/// Variantes duplicadas de Prime Video y nosotros mismos.
const SKIP: &[&str] = &["dev.emi.tvhome", "com.amazon.avod", "com.amazon.amazonvideo.livingroom"];

#[derive(Clone, Debug, PartialEq)]
pub struct AppInfo {
    pub pkg: String,
    pub cls: String,
    pub label: String,
    pub system: bool,
}

pub struct Art {
    pub w: i32,
    pub h: i32,
    pub rgba: Vec<u8>,
    pub wide: bool,
}

/// Fondo decodificado: imagen completa y miniatura desenfocada.
pub struct WallArt {
    pub w: i32,
    pub h: i32,
    pub rgba: Vec<u8>,
    pub blur: (i32, i32, Vec<u8>),
}

pub enum Job {
    /// Turno del fondo; se reduce al número de fondos disponibles.
    Wall(usize),
    Query,
    Art(AppInfo),
    Open(AppInfo),
    Info(String),
    Uninstall(String),
}

pub enum Reply {
    Apps(Vec<AppInfo>),
    Art(String, Art),
    Wall(Option<WallArt>),
    OpenFailed,
}

/// Un único hilo hace todo el trabajo JNI para no frenar el dibujo.
pub fn spawn(app: &AndroidApp) -> (Sender<Job>, Receiver<Reply>) {
    let (jtx, jrx) = channel();
    let (rtx, rrx) = channel();
    let waker = app.create_waker();
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }.expect("vm");
    let act = {
        let env = vm.attach_current_thread_permanently().expect("attach");
        let raw = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
        env.new_global_ref(&raw).expect("global ref")
    };
    std::thread::spawn(move || worker(vm, act, jrx, rtx, waker));
    (jtx, rrx)
}

fn worker(vm: JavaVM, act: GlobalRef, jobs: Receiver<Job>, out: Sender<Reply>, waker: AndroidAppWaker) {
    let mut env = vm.attach_current_thread().expect("attach worker");
    while let Ok(job) = jobs.recv() {
        let r: Res<Option<Reply>> = env.with_local_frame(64, |env| {
            let act = act.as_obj();
            Ok(match &job {
                Job::Wall(i) => Some(Reply::Wall(load_wall(env, act, *i)?)),
                Job::Query => Some(Reply::Apps(query(env, act)?)),
                Job::Art(a) => Some(Reply::Art(a.pkg.clone(), load_art(env, act, a)?)),
                Job::Open(a) => {
                    open(env, act, a)?;
                    None
                }
                Job::Info(p) => {
                    package_intent(env, act, "android.settings.APPLICATION_DETAILS_SETTINGS", p)?;
                    None
                }
                Job::Uninstall(p) => {
                    package_intent(env, act, "android.intent.action.DELETE", p)?;
                    None
                }
            })
        });
        let reply = match r {
            Ok(r) => r,
            Err(e) => {
                if env.exception_check().unwrap_or(false) {
                    let _ = env.exception_describe();
                    let _ = env.exception_clear();
                }
                log::warn!("jni: {e}");
                match job {
                    Job::Open(_) => Some(Reply::OpenFailed),
                    Job::Wall(_) => Some(Reply::Wall(None)),
                    _ => None,
                }
            }
        };
        if let Some(r) = reply {
            if out.send(r).is_err() {
                return;
            }
            waker.wake();
        }
    }
}

fn string(env: &mut JNIEnv, o: JObject) -> Res<String> {
    if o.is_null() {
        return Ok(String::new());
    }
    let s = env.call_method(&o, "toString", "()Ljava/lang/String;", &[])?.l()?;
    let s = JString::from(s);
    let out = env.get_string(&s)?.into();
    Ok(out)
}

fn package_manager<'a>(env: &mut JNIEnv<'a>, act: &JObject) -> Res<JObject<'a>> {
    env.call_method(act, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()
}

fn query(env: &mut JNIEnv, act: &JObject) -> Res<Vec<AppInfo>> {
    let pm = package_manager(env, act)?;
    let mut out: Vec<AppInfo> = Vec::new();
    for cat in ["android.intent.category.LEANBACK_LAUNCHER", "android.intent.category.LAUNCHER"] {
        let action = env.new_string("android.intent.action.MAIN")?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[(&action).into()])?;
        let cat = env.new_string(cat)?;
        env.call_method(&intent, "addCategory", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&cat).into()])?;
        let list = env
            .call_method(&pm, "queryIntentActivities", "(Landroid/content/Intent;I)Ljava/util/List;", &[(&intent).into(), JValue::Int(0)])?
            .l()?;
        let n = env.call_method(&list, "size", "()I", &[])?.i()?;
        for i in 0..n {
            let app: AppInfo = env.with_local_frame(24, |env| -> Res<AppInfo> {
                let ri = env.call_method(&list, "get", "(I)Ljava/lang/Object;", &[JValue::Int(i)])?.l()?;
                let ai = env.get_field(&ri, "activityInfo", "Landroid/content/pm/ActivityInfo;")?.l()?;
                let pkg = env.get_field(&ai, "packageName", "Ljava/lang/String;")?.l()?;
                let cls = env.get_field(&ai, "name", "Ljava/lang/String;")?.l()?;
                let info = env.get_field(&ai, "applicationInfo", "Landroid/content/pm/ApplicationInfo;")?.l()?;
                let flags = env.get_field(&info, "flags", "I")?.i()?;
                let label = env
                    .call_method(&ri, "loadLabel", "(Landroid/content/pm/PackageManager;)Ljava/lang/CharSequence;", &[(&pm).into()])?
                    .l()?;
                Ok(AppInfo {
                    pkg: string(env, pkg)?,
                    cls: string(env, cls)?,
                    label: string(env, label)?,
                    system: flags & 1 != 0,
                })
            })?;
            let wanted = !SKIP.contains(&app.pkg.as_str()) && (!app.system || SYSTEM_OK.contains(&app.pkg.as_str()));
            if wanted && !out.iter().any(|a| a.pkg == app.pkg) {
                out.push(app);
            }
        }
    }
    out.sort_by_key(|a| a.label.to_lowercase());
    out.push(AppInfo { pkg: SETTINGS.into(), cls: String::new(), label: "Ajustes".into(), system: true });
    Ok(out)
}

fn component<'a>(env: &mut JNIEnv<'a>, pkg: &str, cls: &str) -> Res<JObject<'a>> {
    let p = env.new_string(pkg)?;
    let c = env.new_string(cls)?;
    env.new_object("android/content/ComponentName", "(Ljava/lang/String;Ljava/lang/String;)V", &[(&p).into(), (&c).into()])
}

/// Copia los píxeles de un Bitmap ARGB_8888 y lo recicla.
fn pixels(env: &mut JNIEnv, bmp: &JObject, w: i32, h: i32) -> Res<Vec<u8>> {
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    // SAFETY: `rgba` vive más que el ByteBuffer, que solo se usa en esta copia.
    let buf = unsafe { env.new_direct_byte_buffer(rgba.as_mut_ptr(), rgba.len())? };
    env.call_method(bmp, "copyPixelsToBuffer", "(Ljava/nio/Buffer;)V", &[(&buf).into()])?;
    env.call_method(bmp, "recycle", "()V", &[])?;
    Ok(rgba)
}

/// Lee el fondo que toca de assets/wall; None si el APK se compiló sin fondos.
fn load_wall(env: &mut JNIEnv, act: &JObject, turn: usize) -> Res<Option<WallArt>> {
    let am = env.call_method(act, "getAssets", "()Landroid/content/res/AssetManager;", &[])?.l()?;
    let dir = env.new_string("wall")?;
    let list: JObjectArray = env.call_method(&am, "list", "(Ljava/lang/String;)[Ljava/lang/String;", &[(&dir).into()])?.l()?.into();
    let n = env.get_array_length(&list)? as usize;
    if n == 0 {
        return Ok(None);
    }
    let name = env.get_object_array_element(&list, (turn % n) as i32)?;
    let name = string(env, name)?;
    let path = env.new_string(format!("wall/{name}"))?;
    let input = env.call_method(&am, "open", "(Ljava/lang/String;)Ljava/io/InputStream;", &[(&path).into()])?.l()?;
    let bmp = env
        .call_static_method(
            "android/graphics/BitmapFactory",
            "decodeStream",
            "(Ljava/io/InputStream;)Landroid/graphics/Bitmap;",
            &[(&input).into()],
        )?
        .l()?;
    env.call_method(&input, "close", "()V", &[])?;
    if bmp.is_null() {
        log::warn!("fondo ilegible: {name}");
        return Ok(None);
    }
    let w = env.call_method(&bmp, "getWidth", "()I", &[])?.i()?;
    let h = env.call_method(&bmp, "getHeight", "()I", &[])?.i()?;
    let rgba = pixels(env, &bmp, w, h)?;
    let blur = blurred(&rgba, w as usize, h as usize);
    Ok(Some(WallArt { w, h, rgba, blur }))
}

/// Reduce 8 veces y desenfoca (tres pasadas de caja, casi gaussiano).
fn blurred(src: &[u8], w: usize, h: usize) -> (i32, i32, Vec<u8>) {
    const K: usize = 8;
    const R: usize = 5;
    let (bw, bh) = ((w / K).max(1), (h / K).max(1));
    let mut a = vec![0u8; bw * bh * 4];
    for y in 0..bh {
        for x in 0..bw {
            let mut sum = [0u32; 3];
            let mut n = 0;
            // Una de cada dos muestras basta: después se desenfoca.
            for sy in (y * K..((y + 1) * K).min(h)).step_by(2) {
                for sx in (x * K..((x + 1) * K).min(w)).step_by(2) {
                    let i = (sy * w + sx) * 4;
                    (0..3).for_each(|c| sum[c] += src[i + c] as u32);
                    n += 1;
                }
            }
            let o = (y * bw + x) * 4;
            (0..3).for_each(|c| a[o + c] = (sum[c] / n) as u8);
            a[o + 3] = 255;
        }
    }
    let mut b = a.clone();
    for _ in 0..3 {
        // Cada llamada desenfoca un eje; `step` recorre la línea y `next` cambia de línea.
        for (len, step, lines, next) in [(bw, 4, bh, bw * 4), (bh, bw * 4, bw, 4)] {
            for l in 0..lines {
                for c in 0..3 {
                    let at = |i: isize| l * next + c + i.clamp(0, len as isize - 1) as usize * step;
                    let r = R as isize;
                    let mut sum: u32 = (-r..=r).map(|i| a[at(i)] as u32).sum();
                    for i in 0..len as isize {
                        b[at(i)] = (sum / (2 * R as u32 + 1)) as u8;
                        sum = sum + a[at(i + r + 1)] as u32 - a[at(i - r)] as u32;
                    }
                }
            }
            std::mem::swap(&mut a, &mut b);
        }
    }
    (bw as i32, bh as i32, a)
}

fn load_art(env: &mut JNIEnv, act: &JObject, app: &AppInfo) -> Res<Art> {
    let pm = package_manager(env, act)?;
    let comp = component(env, &app.pkg, &app.cls)?;
    let ai = env
        .call_method(&pm, "getActivityInfo", "(Landroid/content/ComponentName;I)Landroid/content/pm/ActivityInfo;", &[(&comp).into(), JValue::Int(0)])?
        .l()?;
    const LOAD: &str = "(Landroid/content/pm/PackageManager;)Landroid/graphics/drawable/Drawable;";
    let mut d = env.call_method(&ai, "loadBanner", LOAD, &[(&pm).into()])?.l()?;
    if d.is_null() {
        d = env.call_method(&ai, "loadIcon", LOAD, &[(&pm).into()])?.l()?;
    }
    let iw = env.call_method(&d, "getIntrinsicWidth", "()I", &[])?.i()?;
    let ih = env.call_method(&d, "getIntrinsicHeight", "()I", &[])?.i()?;
    // Muchas apps de Fire TV publican el banner como icono: decide la proporción, no el campo.
    let wide = iw > 0 && ih > 0 && iw as f32 / ih as f32 > 1.4;
    let (w, h) = if wide { (480, 270) } else { (256, 256) };

    let cfg = env
        .get_static_field("android/graphics/Bitmap$Config", "ARGB_8888", "Landroid/graphics/Bitmap$Config;")?
        .l()?;
    let bmp = env
        .call_static_method(
            "android/graphics/Bitmap",
            "createBitmap",
            "(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;",
            &[JValue::Int(w), JValue::Int(h), (&cfg).into()],
        )?
        .l()?;
    let canvas = env.new_object("android/graphics/Canvas", "(Landroid/graphics/Bitmap;)V", &[(&bmp).into()])?;
    env.call_method(&d, "setBounds", "(IIII)V", &[JValue::Int(0), JValue::Int(0), JValue::Int(w), JValue::Int(h)])?;
    env.call_method(&d, "draw", "(Landroid/graphics/Canvas;)V", &[(&canvas).into()])?;

    let rgba = pixels(env, &bmp, w, h)?;
    Ok(Art { w, h, rgba, wide })
}

const NEW_TASK: i32 = 0x1000_0000;
const RESET_TASK: i32 = 0x0020_0000;

fn start(env: &mut JNIEnv, act: &JObject, intent: &JObject) -> Res<()> {
    env.call_method(intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(NEW_TASK | RESET_TASK)])?;
    env.call_method(act, "startActivity", "(Landroid/content/Intent;)V", &[intent.into()])?;
    Ok(())
}

fn open(env: &mut JNIEnv, act: &JObject, app: &AppInfo) -> Res<()> {
    let settings = app.pkg == SETTINGS;
    let comp = if settings {
        component(env, LAUNCHER, "com.amazon.tv.launcher.ui.SettingsActivity")?
    } else {
        component(env, &app.pkg, &app.cls)?
    };
    let action = env.new_string(if settings { "android.settings.SETTINGS" } else { "android.intent.action.MAIN" })?;
    let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[(&action).into()])?;
    if !settings {
        let cat = env.new_string("android.intent.category.LEANBACK_LAUNCHER")?;
        env.call_method(&intent, "addCategory", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&cat).into()])?;
    }
    env.call_method(&intent, "setComponent", "(Landroid/content/ComponentName;)Landroid/content/Intent;", &[(&comp).into()])?;
    start(env, act, &intent)
}

fn package_intent(env: &mut JNIEnv, act: &JObject, action: &str, pkg: &str) -> Res<()> {
    let action = env.new_string(action)?;
    let uri = env.new_string(format!("package:{pkg}"))?;
    let uri = env
        .call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[(&uri).into()])?
        .l()?;
    let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;Landroid/net/Uri;)V", &[(&action).into(), (&uri).into()])?;
    start(env, act, &intent)
}
