//! Puente JNI: listar apps, leer sus banners y abrirlas.
use android_activity::{AndroidApp, AndroidAppWaker};
use jni::objects::{GlobalRef, JObject, JString, JValue};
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

pub enum Job {
    Query,
    Art(AppInfo),
    Open(AppInfo),
    Info(String),
    Uninstall(String),
}

pub enum Reply {
    Apps(Vec<AppInfo>),
    Art(String, Art),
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
                matches!(job, Job::Open(_)).then_some(Reply::OpenFailed)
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

    let mut rgba = vec![0u8; (w * h * 4) as usize];
    // SAFETY: `rgba` vive más que el ByteBuffer, que solo se usa en esta copia.
    let buf = unsafe { env.new_direct_byte_buffer(rgba.as_mut_ptr(), rgba.len())? };
    env.call_method(&bmp, "copyPixelsToBuffer", "(Ljava/nio/Buffer;)V", &[(&buf).into()])?;
    env.call_method(&bmp, "recycle", "()V", &[])?;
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
