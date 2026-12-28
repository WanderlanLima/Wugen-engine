//! Android: the entry point and the bridge to `RugenActivity` (`android/`).
//!
//! The activity is a `NativeActivity` that keeps its input to itself:
//! winit's Android backend passes on neither a gamepad's hat and triggers nor
//! a keyboard's text box, so touches, keys and pads arrive through the
//! `native*` methods below as [`HostEvent`]s the shell takes once per loop.
//! Windows, surfaces and the lifecycle stay winit's.

// the only FFI of the game: exported entry points and raw JNI handles
#![allow(unsafe_code)]

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

use jni::objects::{JClass, JFloatArray, JObject, JString, JValue};
use jni::sys::{jboolean, jfloat, jint};
use jni::{JNIEnv, JavaVM};
use winit::keyboard::{Key, NamedKey};
use winit::platform::android::activity::AndroidApp;

use crate::touch::{Finger, Phase};

/// What the activity reports.
#[derive(Clone, Debug)]
pub enum HostEvent {
    Finger(Finger),
    /// A keyboard key (or the system's Back, as Escape).
    Key(Key, bool),
    PadKey {
        id: i32,
        name: String,
        code: i32,
        pressed: bool,
    },
    /// Left stick x / y, hat x / y, left and right trigger.
    PadAxes {
        id: i32,
        name: String,
        axes: [f32; 6],
    },
    PadGone(i32),
    /// The text dialog closed: its text, or `None` when it was cancelled.
    Text(Option<String>),
    /// Files were copied into `chars/` or `stages/`.
    Imported,
    /// A `rugen://` link opened while the game runs.
    Link(String),
    /// A newer build is out (its version).
    Update(String),
    /// The system destroys the activity and waits for the game to stop.
    Destroyed,
}

static APP: OnceLock<AndroidApp> = OnceLock::new();
static DESTROYED: AtomicBool = AtomicBool::new(false);
static EVENTS: Mutex<Vec<HostEvent>> = Mutex::new(Vec::new());

/// The running activity's handle.
pub fn app() -> &'static AndroidApp {
    APP.get()
        .expect("android_main stores it before anything runs")
}

/// Everything reported since the last call.
pub fn take_events() -> Vec<HostEvent> {
    std::mem::take(&mut *EVENTS.lock().unwrap_or_else(|e| e.into_inner()))
}

fn push(e: HostEvent) {
    EVENTS.lock().unwrap_or_else(|e| e.into_inner()).push(e);
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let _ = APP.set(app);
    let failure = match std::panic::catch_unwind(start) {
        Ok(Ok(())) => None,
        Ok(Err(e)) => Some(format!("{e:#}")),
        Err(p) => Some(
            p.downcast_ref::<String>()
                .cloned()
                .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "unknown panic".into()),
        ),
    };
    if let Some(msg) = &failure {
        eprintln!("rugen stopped: {msg}");
        // another process shows it once this one is gone
        call_void("showFatal", "(Ljava/lang/String;)V", &[Arg::Text(msg)]);
    }
    if failure.is_none() && !DESTROYED.load(Ordering::SeqCst) {
        call_void("finishAndRemoveTask", "()V", &[]);
    }
    // winit makes one event loop per process: a relaunch needs a new one
    std::process::exit(i32::from(failure.is_some()));
}

/// The log goes to stderr (logcat) and to `Wugen/logs/rugen.log`, so a
/// problem seen on the phone can be read from the Wugen folder. The file
/// keeps the last run and the one before (`rugen.old.log`), about 512 KB each.
fn init_log(root: &std::path::Path) {
    use std::io::Write;
    struct Sink(Option<std::fs::File>);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            let _ = std::io::stderr().write_all(b);
            if let Some(f) = self.0.as_mut() {
                let _ = f.write_all(b);
            }
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            match self.0.as_mut() {
                Some(f) => f.flush(),
                None => Ok(()),
            }
        }
    }
    let dir = root.join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("rugen.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 512 << 10) {
        let _ = std::fs::rename(&path, dir.join("rugen.old.log"));
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok();
    let _ = env_logger::Builder::new()
        .parse_filters("info,wgpu_hal=error,wgpu_core=warn,naga=warn,arboard=error")
        .target(env_logger::Target::Pipe(Box::new(Sink(file))))
        .try_init();
}

fn start() -> anyhow::Result<()> {
    use anyhow::Context;
    let app = app();
    let private = app
        .internal_data_path()
        .context("no internal storage for the game")?;
    // the Wugen folder, or Android/data/<package>/files without permission
    let root = call_string("contentRoot")
        .map(std::path::PathBuf::from)
        .or_else(|| app.external_data_path())
        .unwrap_or_else(|| private.clone());
    for d in ["chars", "stages", "themes"] {
        std::fs::create_dir_all(root.join(d))
            .with_context(|| format!("cannot write to {}", root.display()))?;
    }
    init_log(&root);
    let assets = private.join("assets");
    let id = String::from_utf8(asset(c"rugen-assets.id")?)?;
    let fresh = rugen_content::unpack_bundle(&asset(c"rugen-assets.zip")?, id.trim(), &assets)?;
    eprintln!(
        "rugen: files in {}, assets {} in {}",
        root.display(),
        if fresh { "unpacked" } else { "ready" },
        assets.display()
    );
    rugen_content::set_install(root, assets);
    let mut args = Vec::new();
    if let Some(url) = call_string("takeLaunchLink") {
        args.push(url);
    }
    crate::run(args)
}

fn asset(name: &std::ffi::CStr) -> anyhow::Result<Vec<u8>> {
    use anyhow::Context;
    let mut a = app()
        .asset_manager()
        .open(name)
        .with_context(|| format!("the APK has no asset {name:?}"))?;
    Ok(a.buffer()?.to_vec())
}

/// The system language as a tag (`pt-BR`).
pub fn locale() -> Option<String> {
    call_string("systemLanguage").filter(|s| !s.is_empty())
}

// ---------------------------------------------------------------- calls into Java

enum Arg<'a> {
    Text(&'a str),
    Flag(bool),
    /// `null` where a text goes.
    Nothing,
}

/// Call `name` on the activity; `None` (logged) when Java threw.
fn call<T>(
    name: &str,
    sig: &str,
    args: &[Arg],
    read: impl FnOnce(&mut JNIEnv, jni::objects::JValueOwned) -> jni::errors::Result<T>,
) -> Option<T> {
    let run = || -> jni::errors::Result<T> {
        // SAFETY: both handles are the running process's VM and the global
        // reference android-activity holds to the activity
        let vm = unsafe { JavaVM::from_raw(app().vm_as_ptr().cast()) }?;
        let activity = unsafe { JObject::from_raw(app().activity_as_ptr().cast()) };
        let mut env = vm.attach_current_thread()?;
        let r = env.with_local_frame(16, |env| {
            let null = JObject::null();
            let mut objs: Vec<Option<JString>> = Vec::new();
            for a in args {
                objs.push(match a {
                    Arg::Text(t) => Some(env.new_string(t)?),
                    Arg::Flag(_) | Arg::Nothing => None,
                });
            }
            let vals: Vec<JValue> = args
                .iter()
                .zip(&objs)
                .map(|(a, o)| match (a, o) {
                    (Arg::Text(_), Some(s)) => JValue::Object(s),
                    (Arg::Flag(b), _) => JValue::Bool(u8::from(*b)),
                    (Arg::Nothing, _) => JValue::Object(&null),
                    (Arg::Text(_), None) => unreachable!("made above"),
                })
                .collect();
            let v = env.call_method(&activity, name, sig, &vals)?;
            read(env, v)
        });
        if r.is_err() && env.exception_check()? {
            env.exception_describe()?;
            env.exception_clear()?;
        }
        r
    };
    run()
        .inspect_err(|e| log::warn!("android: {name}: {e}"))
        .ok()
}

fn call_void(name: &str, sig: &str, args: &[Arg]) {
    call(name, sig, args, |_, _| Ok(()));
}

fn call_string(name: &str) -> Option<String> {
    call(name, "()Ljava/lang/String;", &[], |env, v| {
        let o = v.l()?;
        if o.is_null() {
            return Ok(None);
        }
        Ok(Some(env.get_string(&JString::from(o))?.into()))
    })
    .flatten()
}

pub fn open_url(url: &str) -> bool {
    call(
        "openUrl",
        "(Ljava/lang/String;)Z",
        &[Arg::Text(url)],
        |_, v| v.z(),
    )
    .unwrap_or(false)
}

/// The installed APK's version (the crate's, and the build).
pub fn version() -> &'static str {
    static V: OnceLock<String> = OnceLock::new();
    V.get_or_init(|| call_string("versionName").unwrap_or_else(|| env!("CARGO_PKG_VERSION").into()))
}

/// Look for a newer build ([`HostEvent::Update`] follows when there is one);
/// `manual` offers it at once and answers when there is none.
pub fn check_update(manual: bool) {
    call_void("checkUpdate", "(Z)V", &[Arg::Flag(manual)]);
}

/// Offer the newer build found last: download and install it.
pub fn show_update() {
    call_void("showUpdate", "()V", &[]);
}

pub fn toast(text: &str) {
    call_void("toast", "(Ljava/lang/String;)V", &[Arg::Text(text)]);
}

/// Ask for fighters or stages to import ([`HostEvent::Imported`] follows).
pub fn import() {
    call_void("showImport", "()V", &[]);
}

/// Open the device's file manager for the owner's page on files, or on a
/// folder ([`crate::adminscreen::picked`] follows).
pub fn pick(folder: bool) {
    call_void("pickToSend", "(Z)V", &[Arg::Flag(folder)]);
}

/// Open the phone's pictures for the owner's page: the one chosen comes as a
/// PNG, the right way up ([`crate::adminscreen::picked`] follows).
pub fn pick_picture() {
    call_void("pickPicture", "()V", &[]);
}

/// The same for a video: its file as it is.
pub fn pick_video() {
    call_void("pickVideo", "()V", &[]);
}

/// What `nativeFilm` said last: 1 it plays, 2 it is over.
static FILM: AtomicU8 = AtomicU8::new(0);

/// How the video of [`play_video`] does. One that ended says so once: alone
/// on the title, it plays again.
pub fn film() -> crate::reel::Film {
    use crate::reel::Film;
    let over = FILM.compare_exchange(2, 1, Ordering::SeqCst, Ordering::SeqCst);
    match over {
        Ok(_) => Film::Over,
        Err(1) => Film::Playing,
        Err(_) => Film::Waiting,
    }
}

/// YouTube's own player over the game, silent, on `x y w h` of the window.
pub fn play_video(id: &str, [x, y, w, h]: [i32; 4]) {
    let at = format!("{x} {y} {w} {h}");
    FILM.store(0, Ordering::SeqCst);
    call_void(
        "playVideo",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        &[Arg::Text(id), Arg::Text(&at)],
    );
}

pub fn stop_video() {
    call_void("stopVideo", "()V", &[]);
}

/// The phone's storage and its cards, when the game may read them.
pub fn storage_roots() -> Vec<std::path::PathBuf> {
    let all = call_string("storageRoots").unwrap_or_default();
    all.lines().map(Into::into).collect()
}

/// Open the text dialog on `text` ([`HostEvent::Text`] follows).
pub fn edit_text(text: &str, secret: bool) {
    call_void(
        "editText",
        "(Ljava/lang/String;Z)V",
        &[Arg::Text(text), Arg::Flag(secret)],
    );
}

pub fn clipboard_set(text: &str) -> bool {
    call(
        "copyText",
        "(Ljava/lang/String;)Z",
        &[Arg::Text(text)],
        |_, v| v.z(),
    )
    .unwrap_or(false)
}

/// Offer `text` to the other apps (a messenger).
pub fn share(text: &str) -> bool {
    call(
        "shareText",
        "(Ljava/lang/String;)Z",
        &[Arg::Text(text)],
        |_, v| v.z(),
    )
    .unwrap_or(false)
}

/// Keep running while the player is in another app (or no longer).
pub fn hold(on: bool) {
    call_void("hold", "(Z)V", &[Arg::Flag(on)]);
}

pub fn clipboard_get() -> Option<String> {
    call_string("pasteText")
}

// ---------------------------------------------------------------- calls from Java

fn text(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(Into::into).unwrap_or_default()
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_rugen_android_RugenActivity_nativeTouch(
    _env: JNIEnv,
    _class: JClass,
    id: jint,
    phase: jint,
    x: jfloat,
    y: jfloat,
) {
    let phase = match phase {
        0 => Phase::Down,
        1 => Phase::Move,
        2 => Phase::Up,
        _ => Phase::Cancel,
    };
    push(HostEvent::Finger(Finger {
        id: id as u64,
        phase,
        x,
        y,
    }));
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_rugen_android_RugenActivity_nativeKey(
    _env: JNIEnv,
    _class: JClass,
    code: jint,
    unicode: jint,
    pressed: jboolean,
) {
    if let Some(key) = key_of(code, unicode) {
        push(HostEvent::Key(key, pressed != 0));
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_rugen_android_RugenActivity_nativePadKey(
    mut env: JNIEnv,
    _class: JClass,
    id: jint,
    name: JString,
    code: jint,
    pressed: jboolean,
) {
    push(HostEvent::PadKey {
        id,
        name: text(&mut env, &name),
        code,
        pressed: pressed != 0,
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_rugen_android_RugenActivity_nativePadAxes(
    mut env: JNIEnv,
    _class: JClass,
    id: jint,
    name: JString,
    values: JFloatArray,
) {
    let mut axes = [0.0; 6];
    if env.get_float_array_region(&values, 0, &mut axes).is_ok() {
        push(HostEvent::PadAxes {
            id,
            name: text(&mut env, &name),
            axes,
        });
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_rugen_android_RugenActivity_nativePadGone(
    _env: JNIEnv,
    _class: JClass,
    id: jint,
) {
    push(HostEvent::PadGone(id));
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_rugen_android_RugenActivity_nativeText(
    mut env: JNIEnv,
    _class: JClass,
    value: JString,
) {
    let t = (!value.is_null()).then(|| text(&mut env, &value));
    push(HostEvent::Text(t));
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_rugen_android_RugenActivity_nativeImported(
    _env: JNIEnv,
    _class: JClass,
) {
    push(HostEvent::Imported);
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_rugen_android_RugenActivity_nativeFilm(
    _env: JNIEnv,
    _class: JClass,
    how: jint,
) {
    FILM.store(if how == 1 { 1 } else { 2 }, Ordering::SeqCst);
}

/// Paths, one per line.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_rugen_android_RugenActivity_nativePicked(
    mut env: JNIEnv,
    _class: JClass,
    paths: JString,
) {
    let paths = text(&mut env, &paths);
    let paths = paths.lines().filter(|l| !l.is_empty());
    crate::adminscreen::picked(paths.map(Into::into).collect());
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_rugen_android_RugenActivity_nativeLink(
    mut env: JNIEnv,
    _class: JClass,
    url: JString,
) {
    let url = text(&mut env, &url);
    push(HostEvent::Link(url));
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_rugen_android_RugenActivity_nativeUpdate(
    mut env: JNIEnv,
    _class: JClass,
    version: JString,
) {
    let version = text(&mut env, &version);
    push(HostEvent::Update(version));
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_rugen_android_RugenActivity_nativeDestroyed(
    _env: JNIEnv,
    _class: JClass,
) {
    DESTROYED.store(true, Ordering::SeqCst);
    push(HostEvent::Destroyed);
}

/// winit's logical key of an Android key code (`KeyEvent.KEYCODE_*`) and the
/// character it types (0: none).
fn key_of(code: i32, unicode: i32) -> Option<Key> {
    Some(Key::Named(match code {
        // Back, Escape
        4 | 111 => NamedKey::Escape,
        19 => NamedKey::ArrowUp,
        20 => NamedKey::ArrowDown,
        21 => NamedKey::ArrowLeft,
        22 => NamedKey::ArrowRight,
        23 | 66 | 160 => NamedKey::Enter,
        57 | 58 => NamedKey::Alt,
        59 | 60 => NamedKey::Shift,
        61 => NamedKey::Tab,
        62 => NamedKey::Space,
        67 => NamedKey::Backspace,
        92 => NamedKey::PageUp,
        93 => NamedKey::PageDown,
        112 => NamedKey::Delete,
        113 | 114 => NamedKey::Control,
        122 => NamedKey::Home,
        123 => NamedKey::End,
        131 => NamedKey::F1,
        132 => NamedKey::F2,
        135 => NamedKey::F5,
        142 => NamedKey::F12,
        _ => {
            let c = char::from_u32(u32::try_from(unicode).ok()?)?;
            if c.is_control() {
                return None;
            }
            return Some(Key::Character(c.to_string().into()));
        }
    }))
}

/// The owner's files are on their way: keep running with another app in front
/// or the screen off, and say `what` (`None`: no longer).
pub fn sending(what: Option<&str>) {
    let arg = what.map_or(Arg::Nothing, Arg::Text);
    call_void("sending", "(Ljava/lang/String;)V", &[arg]);
}

/// How the game ended the last times: `<ms>|<reason>|<description>` a line.
pub fn endings() -> String {
    call_string("endings").unwrap_or_default()
}
