// Snapcrab: macOS menu-bar screenshot & recording tool.
// Rust backend (Tauri) + static HTML/JS windows in ./ui.
// Capture/recording use macOS `screencapture`; OCR uses Vision via JXA; video export uses ffmpeg.
mod stitch;

use base64::Engine;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry,
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::TrayIconBuilder,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

// ---------- config ----------

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Config {
    save_dir: String,
    format: String, // "png" | "jpg"
    copy_to_clipboard: bool,
    show_overlay: bool,
    overlay_seconds: u64, // 0 = stay until closed
    sound: bool,
    window_shadow: bool,
    freeze_screen: bool,
    record_audio: bool,
    record_clicks: bool,
    gif_fps: u32,
    gif_width: u32,
    /// Shell command run with $FILE set; first http(s) URL in its output is copied.
    upload_command: String,
    hotkeys: HashMap<String, String>,
}

const HOTKEYS: [(&str, &str); 10] = [
    ("area", "Alt+Shift+1"),
    ("window", "Alt+Shift+2"),
    ("fullscreen", "Alt+Shift+3"),
    ("ocr", "Alt+Shift+4"),
    ("record", "Alt+Shift+5"),
    ("gif", "Alt+Shift+6"),
    ("scrolling", "Alt+Shift+7"),
    ("previous", "Alt+Shift+8"),
    ("allinone", "Alt+Shift+9"),
    ("history", "Alt+Shift+0"),
];

impl Default for Config {
    fn default() -> Self {
        Self {
            save_dir: home().join("Pictures/Snapcrab").display().to_string(),
            format: "png".into(),
            copy_to_clipboard: true,
            show_overlay: true,
            overlay_seconds: 0,
            sound: true,
            window_shadow: true,
            freeze_screen: true,
            record_audio: false,
            record_clicks: true,
            gif_fps: 15,
            gif_width: 960,
            upload_command: String::new(),
            hotkeys: HOTKEYS.iter().map(|(a, k)| (a.to_string(), k.to_string())).collect(),
        }
    }
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()))
}

fn config_path(app: &AppHandle) -> PathBuf {
    app.path().app_config_dir().unwrap().join("config.json")
}

fn load_config(app: &AppHandle) -> Config {
    std::fs::read_to_string(config_path(app))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

// ---------- state ----------

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}
impl Rect {
    fn arg(&self) -> String {
        format!("{},{},{},{}", self.x.round(), self.y.round(), self.w.round(), self.h.round())
    }
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Area,
    Scroll,
    Record,
    Gif,
}

struct Rec {
    child: Child,
    path: PathBuf,
    gif: bool,
    start: Instant,
}

#[derive(Default)]
struct St {
    cfg: Mutex<Config>,
    overlay: Mutex<Vec<String>>,
    last_rect: Mutex<Option<Rect>>,
    pending: Mutex<Option<(Mode, Option<PathBuf>)>>,
    rec: Mutex<Option<Rec>>,
    scroll: Mutex<Option<Arc<AtomicU8>>>, // 0 running, 1 done, 2 cancel
    shortcuts: Mutex<HashMap<u32, String>>,
    win_args: Mutex<HashMap<String, String>>,
    rec_items: Mutex<Vec<MenuItem<Wry>>>,
    seq: Mutex<u32>,
}

fn st(app: &AppHandle) -> &St {
    app.state::<St>().inner()
}
fn cfg(app: &AppHandle) -> Config {
    st(app).cfg.lock().unwrap().clone()
}

// ---------- helpers ----------

fn save_dir(c: &Config) -> PathBuf {
    let d = PathBuf::from(&c.save_dir);
    std::fs::create_dir_all(&d).ok();
    d
}

fn new_path(c: &Config, ext: &str) -> PathBuf {
    let o = Command::new("date").arg("+%Y-%m-%d at %H.%M.%S").output().unwrap();
    let stamp = String::from_utf8_lossy(&o.stdout).trim().to_string();
    let dir = save_dir(c);
    let mut p = dir.join(format!("Snapcrab {stamp}.{ext}"));
    for i in 2.. {
        if !p.exists() {
            break;
        }
        p = dir.join(format!("Snapcrab {stamp} ({i}).{ext}"));
    }
    p
}

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(name)
}

fn kind(p: &str) -> &'static str {
    match Path::new(p).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase().as_str() {
        "mov" | "mp4" => "video",
        "gif" => "gif",
        _ => "image",
    }
}

fn as_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn osa(script: &str) {
    Command::new("osascript").args(["-e", script]).status().ok();
}

fn notify(msg: &str) {
    osa(&format!(r#"display notification "{}" with title "Snapcrab""#, as_str(msg)));
}

fn copy_text(text: &str) {
    if let Ok(mut c) = Command::new("pbcopy").stdin(Stdio::piped()).spawn() {
        c.stdin.take().unwrap().write_all(text.as_bytes()).ok();
        c.wait().ok();
    }
}

fn copy_path(p: &str) {
    let k = kind(p);
    let jpg = p.to_lowercase().ends_with(".jpg");
    let p = as_str(p);
    match (k, jpg) {
        ("image", false) => osa(&format!(r#"set the clipboard to (read (POSIX file "{p}") as «class PNGf»)"#)),
        ("image", true) => osa(&format!(r#"set the clipboard to (read (POSIX file "{p}") as JPEG picture)"#)),
        _ => osa(&format!(r#"set the clipboard to (POSIX file "{p}")"#)),
    }
}

fn play_capture_sound() {
    Command::new("afplay")
        .arg("/System/Library/Components/CoreAudio.component/Contents/SharedSupport/SystemSounds/system/Screen Capture.aif")
        .spawn()
        .ok();
}

/// Runs `screencapture`; returns the file if the user didn't cancel.
fn screencapture(args: &[String], path: &Path) -> Option<PathBuf> {
    Command::new("screencapture").args(args).arg(path).status().ok()?;
    path.exists().then(|| path.to_path_buf())
}

fn ffmpeg() -> Option<PathBuf> {
    // GUI apps get a minimal PATH, so check Homebrew locations explicitly.
    ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg", "/usr/bin/ffmpeg"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
}

fn primary(app: &AppHandle) -> (f64, f64, f64) {
    let m = app.primary_monitor().ok().flatten().expect("no monitor");
    let s = m.scale_factor();
    (m.size().width as f64 / s, m.size().height as f64 / s, s)
}

const OCR_JXA: &str = r#"
ObjC.import('Vision');
function run(argv) {
  const req = $.VNRecognizeTextRequest.alloc.init;
  req.recognitionLevel = 0;
  req.usesLanguageCorrection = true;
  req.automaticallyDetectsLanguage = true;
  const h = $.VNImageRequestHandler.alloc.initWithURLOptions($.NSURL.fileURLWithPath(argv[0]), $());
  h.performRequestsError($([req]), null);
  const r = req.results, out = [];
  for (let i = 0; i < r.count; i++) out.push(r.objectAtIndex(i).topCandidates(1).objectAtIndex(0).string.js);
  return out.join('\n');
}"#;

fn ocr(path: &Path) -> String {
    Command::new("osascript")
        .args(["-l", "JavaScript", "-e", OCR_JXA])
        .arg(path)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn ocr_and_copy(path: &Path) -> String {
    let text = ocr(path);
    if text.is_empty() {
        notify("No text found");
    } else {
        copy_text(&text);
        notify(&format!("Copied text: {}", text.chars().take(60).collect::<String>()));
    }
    text
}

// ---------- windows ----------

fn next_label(app: &AppHandle, prefix: &str) -> String {
    let mut n = st(app).seq.lock().unwrap();
    *n += 1;
    format!("{prefix}-{n}")
}

/// Raise a window above the menu bar and full-screen apps.
fn raise(w: &WebviewWindow, level: isize) {
    let w2 = w.clone();
    w.run_on_main_thread(move || {
        if let Ok(ptr) = w2.ns_window() {
            let obj = unsafe { &*(ptr as *const objc2::runtime::AnyObject) };
            let _: () = unsafe { objc2::msg_send![obj, setLevel: level] };
        }
    })
    .ok();
}

fn panel<'a>(app: &'a AppHandle, label: &'a str, page: &str) -> WebviewWindowBuilder<'a, Wry, AppHandle> {
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into()))
        .transparent(true)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .accept_first_mouse(true)
        .visible_on_all_workspaces(true)
}

fn open_window(app: &AppHandle, label: &str, page: &str, title: &str, w: f64, h: f64, arg: Option<String>) {
    if let Some(a) = arg {
        st(app).win_args.lock().unwrap().insert(label.into(), a);
    }
    if let Some(win) = app.get_webview_window(label) {
        win.set_focus().ok();
        return;
    }
    if let Ok(win) = WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into()))
        .title(title)
        .inner_size(w, h)
        .center()
        .build()
    {
        win.set_focus().ok();
    }
}

fn open_editor(app: &AppHandle, path: String) {
    let (sw, sh, _) = primary(app);
    let (page, title) = if kind(&path) == "video" { ("video.html", "Snapcrab: Video") } else { ("editor.html", "Snapcrab: Annotate") };
    let label = next_label(app, "editor");
    open_window(app, &label, page, title, (sw * 0.8).max(900.0), (sh * 0.8).max(600.0), Some(path));
}

fn open_pin(app: &AppHandle, path: String) {
    let (sw, sh, scale) = primary(app);
    let (iw, ih) = image::image_dimensions(&path).unwrap_or((800, 600));
    let (mut w, mut h) = (iw as f64 / scale, ih as f64 / scale);
    let fit = (sw * 0.7 / w).min(sh * 0.7 / h).min(1.0);
    (w, h) = (w * fit, h * fit);
    let label = next_label(app, "pin");
    st(app).win_args.lock().unwrap().insert(label.clone(), path);
    if let Ok(win) = panel(app, &label, "pin.html").inner_size(w, h).center().resizable(true).shadow(true).build() {
        win.set_focus().ok();
    }
}

// ---------- overlay (quick access) ----------

fn overlay_add(app: &AppHandle, path: &str) {
    {
        let mut v = st(app).overlay.lock().unwrap();
        v.retain(|p| p != path);
        v.insert(0, path.to_string());
        v.truncate(5);
    }
    if app.get_webview_window("overlay").is_none() {
        let (_, sh, _) = primary(app);
        if let Ok(w) = panel(app, "overlay", "overlay.html")
            .inner_size(300.0, 220.0)
            .position(16.0, sh - 236.0)
            .resizable(false)
            .focused(false)
            .build()
        {
            raise(&w, 25);
        }
    }
    app.emit("overlay-changed", ()).ok();
}

fn overlay_remove(app: &AppHandle, path: &str) {
    let empty = {
        let mut v = st(app).overlay.lock().unwrap();
        v.retain(|p| p != path);
        v.is_empty()
    };
    if empty {
        if let Some(w) = app.get_webview_window("overlay") {
            w.close().ok();
        }
    } else {
        app.emit("overlay-changed", ()).ok();
    }
}

fn after_capture(app: &AppHandle, path: &Path) {
    let c = cfg(app);
    let p = path.display().to_string();
    if c.copy_to_clipboard {
        copy_path(&p);
    }
    if c.show_overlay {
        overlay_add(app, &p);
    } else {
        notify(if c.copy_to_clipboard { "Saved & copied" } else { "Saved" });
    }
    app.emit("history-changed", ()).ok();
}

// ---------- capture actions ----------

fn shot(app: &AppHandle, flags: &[&str]) {
    let c = cfg(app);
    let mut args: Vec<String> = flags.iter().map(|s| s.to_string()).collect();
    if !c.sound {
        args.push("-x".into());
    }
    args.extend(["-t".into(), c.format.clone()]);
    if let Some(p) = screencapture(&args, &new_path(&c, &c.format)) {
        after_capture(app, &p);
    }
}

fn select(app: &AppHandle, mode: Mode) {
    if app.get_webview_window("select").is_some() {
        return;
    }
    let c = cfg(app);
    let bg = (mode == Mode::Area && c.freeze_screen).then(|| {
        let p = tmp("snapcrab-freeze.png");
        std::fs::remove_file(&p).ok();
        // ponytail: main display only; multi-monitor needs one selector per screen.
        Command::new("screencapture").args(["-x", "-m"]).arg(&p).status().ok();
        p
    });
    if bg.as_ref().is_some_and(|p| !p.exists()) {
        notify("Screen capture failed: grant Screen Recording permission to Snapcrab");
        return;
    }
    *st(app).pending.lock().unwrap() = Some((mode, bg));
    let (sw, sh, _) = primary(app);
    if let Ok(w) = panel(app, "select", "select.html").inner_size(sw, sh).position(0.0, 0.0).resizable(false).build() {
        raise(&w, 1000);
        w.set_focus().ok();
    }
}

fn run_action(app: &AppHandle, action: &str) {
    match action {
        "area" => select(app, Mode::Area),
        "previous" => {
            let last = *st(app).last_rect.lock().unwrap();
            match last {
                Some(r) => shot(app, &["-R", &r.arg()]),
                None => notify("No previous area yet: use Capture Area first"),
            }
        }
        "window" => shot(app, if cfg(app).window_shadow { &["-iW"] } else { &["-iW", "-o"] }),
        "fullscreen" => shot(app, &[]),
        "timer3" => shot(app, &["-T", "3"]),
        "timer5" => shot(app, &["-T", "5"]),
        "timer10" => shot(app, &["-T", "10"]),
        "allinone" => shot(app, &["-iU"]),
        "scrolling" => select(app, Mode::Scroll),
        "ocr" => {
            let p = tmp("snapcrab-ocr.png");
            std::fs::remove_file(&p).ok();
            if let Some(p) = screencapture(&["-i".into(), "-x".into()], &p) {
                ocr_and_copy(&p);
                std::fs::remove_file(&p).ok();
            }
        }
        "record" | "gif" => {
            let recording = st(app).rec.lock().unwrap().is_some();
            if recording {
                stop_record(app);
            } else {
                select(app, if action == "gif" { Mode::Gif } else { Mode::Record });
            }
        }
        "restore" => match history(app).first() {
            Some(i) => overlay_add(app, &i.path),
            None => notify("No captures yet"),
        },
        "history" => open_window(app, "history", "history.html", "Snapcrab: History", 960.0, 640.0, None),
        "settings" => open_window(app, "settings", "settings.html", "Snapcrab: Settings", 560.0, 720.0, None),
        "folder" => {
            Command::new("open").arg(save_dir(&cfg(app))).status().ok();
        }
        "desktop_icons" => {
            let hide = desktop_icons_visible();
            Command::new("defaults")
                .args(["write", "com.apple.finder", "CreateDesktop", "-bool", if hide { "false" } else { "true" }])
                .status()
                .ok();
            Command::new("killall").arg("Finder").status().ok();
        }
        _ => {}
    }
}

fn dispatch(app: &AppHandle, action: &str) {
    let (app, action) = (app.clone(), action.to_string());
    // Off the main thread: screencapture blocks until the user finishes.
    thread::spawn(move || run_action(&app, &action));
}

fn desktop_icons_visible() -> bool {
    let o = Command::new("defaults").args(["read", "com.apple.finder", "CreateDesktop"]).output();
    let v = o.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    !(v == "0" || v == "false")
}

// ---------- scrolling capture ----------

fn start_scroll(app: &AppHandle, r: Rect) {
    let flag = Arc::new(AtomicU8::new(0));
    *st(app).scroll.lock().unwrap() = Some(flag.clone());
    let (_, sh, _) = primary(app);
    let y = if r.y + r.h + 70.0 < sh { r.y + r.h + 10.0 } else if r.y > 70.0 { r.y - 60.0 } else { r.y + 10.0 };
    if let Ok(w) = panel(app, "scroll", "scroll.html").inner_size(320.0, 50.0).position(r.x, y).resizable(false).build() {
        raise(&w, 1000);
    }
    let app = app.clone();
    thread::spawn(move || {
        let f = tmp("snapcrab-scroll.png");
        let mut stitcher: Option<stitch::Stitcher> = None;
        while flag.load(Ordering::SeqCst) == 0 {
            std::fs::remove_file(&f).ok();
            Command::new("screencapture").args(["-x", "-R", &r.arg()]).arg(&f).status().ok();
            if let Ok(img) = image::open(&f) {
                let img = img.to_rgba8();
                match stitcher.as_mut() {
                    None => stitcher = Some(stitch::Stitcher::new(img)),
                    Some(s) => {
                        s.push(img);
                    }
                }
                if let Some(s) = &stitcher {
                    app.emit_to("scroll", "scroll-progress", s.out.height()).ok();
                }
            }
            thread::sleep(Duration::from_millis(200));
        }
        if let Some(w) = app.get_webview_window("scroll") {
            w.close().ok();
        }
        if flag.load(Ordering::SeqCst) == 1
            && let Some(s) = stitcher
        {
            let c = cfg(&app);
            let p = new_path(&c, &c.format);
            if image::DynamicImage::ImageRgba8(s.out).to_rgb8().save(&p).is_ok() {
                after_capture(&app, &p);
            }
        }
    });
}

// ---------- recording ----------

fn set_rec_ui(app: &AppHandle, on: bool) {
    let items = st(app).rec_items.lock().unwrap().clone();
    for (i, item) in items.iter().enumerate() {
        let label = match (on, i) {
            (true, _) => "⏹ Stop Recording",
            (false, 0) => "Record Screen",
            (false, _) => "Record GIF",
        };
        item.set_text(label).ok();
    }
    if !on && let Some(t) = app.tray_by_id("main") {
        t.set_title(None::<&str>).ok();
    }
}

fn start_record(app: &AppHandle, rect: Option<Rect>, gif: bool) {
    let c = cfg(app);
    let path = if gif { tmp("snapcrab-rec.mov") } else { new_path(&c, "mov") };
    std::fs::remove_file(&path).ok();
    let mut args = vec!["-v".to_string(), "-x".into()];
    if c.record_clicks {
        args.push("-k".into());
    }
    if c.record_audio && !gif {
        args.push("-g".into());
    }
    if let Some(r) = rect {
        args.extend(["-R".into(), r.arg()]);
    }
    let child = match Command::new("screencapture").args(&args).arg(&path).stdin(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => return notify(&format!("Recording failed: {e}")),
    };
    *st(app).rec.lock().unwrap() = Some(Rec { child, path, gif, start: Instant::now() });
    set_rec_ui(app, true);
    let app = app.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(500));
            let mut g = st(&app).rec.lock().unwrap();
            let Some(rec) = g.as_mut() else { break };
            if !matches!(rec.child.try_wait(), Ok(None)) {
                // screencapture exited on its own (e.g. stopped from its own UI).
                let rec = g.take().unwrap();
                drop(g);
                finish_record(&app, rec);
                break;
            }
            let s = rec.start.elapsed().as_secs();
            drop(g);
            if let Some(t) = app.tray_by_id("main") {
                t.set_title(Some(format!("● {}:{:02}", s / 60, s % 60))).ok();
            }
        }
    });
}

fn stop_record(app: &AppHandle) {
    let Some(mut rec) = st(app).rec.lock().unwrap().take() else { return };
    Command::new("kill").args(["-INT", &rec.child.id().to_string()]).status().ok();
    for i in 0..50 {
        if !matches!(rec.child.try_wait(), Ok(None)) {
            break;
        }
        if i == 20
            && let Some(si) = rec.child.stdin.as_mut()
        {
            si.write_all(b"\n").ok(); // fallback: screencapture also stops on a keypress
        }
        thread::sleep(Duration::from_millis(100));
    }
    finish_record(app, rec);
}

fn finish_record(app: &AppHandle, rec: Rec) {
    set_rec_ui(app, false);
    if !rec.path.exists() {
        return notify("Recording was not saved");
    }
    let out = if rec.gif {
        match to_gif(app, &rec.path, None) {
            Ok(g) => {
                std::fs::remove_file(&rec.path).ok();
                g
            }
            Err(e) => {
                notify(&e);
                let keep = new_path(&cfg(app), "mov");
                std::fs::rename(&rec.path, &keep).ok();
                keep
            }
        }
    } else {
        rec.path
    };
    after_capture(app, &out);
}

fn to_gif(app: &AppHandle, src: &Path, range: Option<(f64, f64)>) -> Result<PathBuf, String> {
    let ff = ffmpeg().ok_or("GIF export needs ffmpeg: brew install ffmpeg")?;
    let c = cfg(app);
    let out = new_path(&c, "gif");
    let vf = format!(
        "fps={},scale='min({},iw)':-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a",
        c.gif_fps, c.gif_width
    );
    let mut cmd = Command::new(ff);
    cmd.arg("-y");
    if let Some((s, e)) = range {
        cmd.args(["-ss", &s.to_string(), "-to", &e.to_string()]);
    }
    let ok = cmd.arg("-i").arg(src).args(["-vf", &vf, "-loop", "0"]).arg(&out).output().map(|o| o.status.success());
    if matches!(ok, Ok(true)) { Ok(out) } else { Err("GIF export failed".into()) }
}

// ---------- history ----------

#[derive(Serialize)]
struct Item {
    path: String,
    name: String,
    kind: &'static str,
    modified: u64,
}

fn item(p: &Path) -> Item {
    let path = p.display().to_string();
    Item {
        name: p.file_name().unwrap_or_default().to_string_lossy().into(),
        kind: kind(&path),
        modified: p
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs()),
        path,
    }
}

fn history(app: &AppHandle) -> Vec<Item> {
    let mut v: Vec<Item> = std::fs::read_dir(save_dir(&cfg(app)))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("png" | "jpg" | "gif" | "mov" | "mp4")))
                .map(|p| item(&p))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.modified.cmp(&a.modified));
    v.truncate(300);
    v
}

// ---------- commands (called from ui/*.html) ----------

type CmdResult<T> = Result<T, String>;

#[tauri::command]
fn window_arg(app: AppHandle, window: WebviewWindow) -> Option<String> {
    st(&app).win_args.lock().unwrap().get(window.label()).cloned()
}

#[tauri::command]
fn get_config(app: AppHandle) -> serde_json::Value {
    let mut v = serde_json::to_value(cfg(&app)).unwrap();
    v["ffmpeg"] = ffmpeg().is_some().into();
    v
}

#[tauri::command]
fn set_config(app: AppHandle, config: Config) -> CmdResult<()> {
    let p = config_path(&app);
    std::fs::create_dir_all(p.parent().unwrap()).ok();
    std::fs::write(&p, serde_json::to_string_pretty(&config).unwrap()).map_err(|e| e.to_string())?;
    app.asset_protocol_scope().allow_directory(&config.save_dir, true).ok();
    *st(&app).cfg.lock().unwrap() = config;
    let hk = register_hotkeys(&app);
    if let Some(t) = app.tray_by_id("main") {
        t.set_menu(Some(build_menu(&app).map_err(|e| e.to_string())?)).ok();
    }
    hk
}

#[tauri::command]
fn action(app: AppHandle, name: String) {
    dispatch(&app, &name);
}

#[tauri::command]
fn selector_info(app: AppHandle) -> serde_json::Value {
    let p = st(&app).pending.lock().unwrap().clone();
    serde_json::json!({
        "mode": p.as_ref().map(|p| p.0),
        "bg": p.and_then(|p| p.1).map(|b| b.display().to_string()),
    })
}

/// rect: selection in CSS px (== screen points); None = cancelled unless `full` (whole screen).
#[tauri::command]
fn selector_done(app: AppHandle, rect: Option<Rect>, vw: f64, full: bool) {
    if let Some(w) = app.get_webview_window("select") {
        w.close().ok();
    }
    let Some((mode, bg)) = st(&app).pending.lock().unwrap().take() else { return };
    if rect.is_none() && !full {
        return;
    }
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(150)); // let the selector window disappear
        match mode {
            Mode::Area => {
                let c = cfg(&app);
                let Some(r) = rect else { return shot(&app, &[]) };
                *st(&app).last_rect.lock().unwrap() = Some(r);
                match bg.and_then(|b| image::open(b).ok()) {
                    Some(img) => {
                        let s = img.width() as f64 / vw;
                        let crop = img.crop_imm((r.x * s) as u32, (r.y * s) as u32, (r.w * s) as u32, (r.h * s) as u32);
                        let p = new_path(&c, &c.format);
                        if crop.to_rgb8().save(&p).is_ok() {
                            if c.sound {
                                play_capture_sound();
                            }
                            after_capture(&app, &p);
                        }
                    }
                    None => shot(&app, &["-R", &r.arg()]),
                }
            }
            Mode::Scroll => match rect {
                Some(r) => start_scroll(&app, r),
                None => notify("Drag to select the scrollable area"),
            },
            Mode::Record | Mode::Gif => start_record(&app, rect, mode == Mode::Gif),
        }
    });
}

#[tauri::command]
fn scroll_finish(app: AppHandle, cancel: bool) {
    if let Some(f) = st(&app).scroll.lock().unwrap().take() {
        f.store(if cancel { 2 } else { 1 }, Ordering::SeqCst);
    }
}

#[tauri::command]
fn overlay_items(app: AppHandle) -> serde_json::Value {
    let items: Vec<Item> = st(&app).overlay.lock().unwrap().iter().map(|p| item(Path::new(p))).collect();
    serde_json::json!({ "items": items, "seconds": cfg(&app).overlay_seconds })
}

#[tauri::command]
fn overlay_close(app: AppHandle, path: String) {
    overlay_remove(&app, &path);
}

#[tauri::command]
fn overlay_layout(app: AppHandle, height: f64) {
    if let Some(w) = app.get_webview_window("overlay") {
        let (_, sh, _) = primary(&app);
        w.set_size(tauri::LogicalSize::new(300.0, height)).ok();
        w.set_position(tauri::LogicalPosition::new(16.0, sh - height - 16.0)).ok();
    }
}

#[tauri::command]
fn history_items(app: AppHandle) -> Vec<Item> {
    history(&app)
}

#[tauri::command]
fn quick_access(app: AppHandle, path: String) {
    overlay_add(&app, &path);
}

/// Raw file bytes (ArrayBuffer in JS); used where a canvas must stay exportable.
#[tauri::command]
async fn read_file(path: String) -> CmdResult<tauri::ipc::Response> {
    std::fs::read(&path).map(tauri::ipc::Response::new).map_err(|e| e.to_string())
}

#[tauri::command]
fn copy_file(path: String) {
    thread::spawn(move || copy_path(&path));
}

#[tauri::command]
fn reveal(path: String) {
    Command::new("open").arg("-R").arg(path).spawn().ok();
}

#[tauri::command]
fn delete_file(app: AppHandle, path: String) {
    std::fs::remove_file(&path).ok();
    overlay_remove(&app, &path);
    app.emit("history-changed", ()).ok();
}

#[tauri::command]
fn edit(app: AppHandle, path: String) {
    open_editor(&app, path);
}

#[tauri::command]
fn pin(app: AppHandle, path: String) {
    open_pin(&app, path);
}

#[tauri::command]
async fn ocr_file(path: String) -> String {
    ocr_and_copy(Path::new(&path))
}

#[tauri::command]
async fn upload(app: AppHandle, path: String) -> CmdResult<String> {
    let c = cfg(&app);
    if c.upload_command.trim().is_empty() {
        return Err("Set an upload command in Settings first".into());
    }
    let o = Command::new("/bin/sh").args(["-c", &c.upload_command]).env("FILE", &path).output().map_err(|e| e.to_string())?;
    let out = String::from_utf8_lossy(&o.stdout);
    let url = out
        .split_whitespace()
        .find(|w| w.trim_start_matches(['"', '\'']).starts_with("http"))
        .map(|u| u.trim_matches(|c| c == '"' || c == '\'' || c == ',').to_string())
        .ok_or_else(|| format!("No URL in upload output: {}", String::from_utf8_lossy(&o.stderr).trim()))?;
    copy_text(&url);
    notify("Link copied");
    Ok(url)
}

/// Writes a base64 image from the editor. Empty `path` = save as a new capture.
#[tauri::command]
fn write_image(app: AppHandle, path: String, data: String, copy: bool) -> CmdResult<String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
    let c = cfg(&app);
    let p = if path.is_empty() { new_path(&c, &c.format) } else { PathBuf::from(&path) };
    std::fs::write(&p, bytes).map_err(|e| e.to_string())?;
    let p = p.display().to_string();
    if copy {
        copy_path(&p);
    }
    app.emit("file-updated", &p).ok();
    app.emit("history-changed", ()).ok();
    Ok(p)
}

/// Trim / convert a recording. kind: "mov" | "mp4" | "gif".
#[tauri::command]
async fn video_export(app: AppHandle, path: String, start: f64, end: f64, kind: String, mute: bool) -> CmdResult<String> {
    let src = PathBuf::from(&path);
    let out = if kind == "gif" {
        to_gif(&app, &src, Some((start, end)))?
    } else {
        let ff = ffmpeg().ok_or("Video export needs ffmpeg: brew install ffmpeg")?;
        let out = new_path(&cfg(&app), if kind == "mp4" { "mp4" } else { "mov" });
        let mut cmd = Command::new(ff);
        cmd.args(["-y", "-ss", &start.to_string(), "-to", &end.to_string(), "-i"]).arg(&src);
        cmd.args(["-c:v", "h264_videotoolbox", "-b:v", "8M", "-pix_fmt", "yuv420p"]);
        if mute {
            cmd.arg("-an");
        } else {
            cmd.args(["-c:a", "aac"]);
        }
        let o = cmd.arg(&out).output().map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("export failed").to_string());
        }
        out
    };
    let p = out.display().to_string();
    overlay_add(&app, &p);
    app.emit("history-changed", ()).ok();
    Ok(p)
}

// ---------- tray + hotkeys ----------

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let c = cfg(app);
    let item = |id: &str, text: &str| {
        let accel = c.hotkeys.get(id).filter(|k| !k.is_empty()).map(|k| k.as_str());
        MenuItem::with_id(app, id, text, true, accel)
    };
    let rec = item("record", "Record Screen")?;
    let gif = item("gif", "Record GIF")?;
    *st(app).rec_items.lock().unwrap() = vec![rec.clone(), gif.clone()];
    let timer = Submenu::with_items(
        app,
        "Self-Timer Fullscreen",
        true,
        &[&item("timer3", "3 seconds")?, &item("timer5", "5 seconds")?, &item("timer10", "10 seconds")?],
    )?;
    let icons = CheckMenuItem::with_id(app, "desktop_icons", "Hide Desktop Icons", true, !desktop_icons_visible(), None::<&str>)?;
    let sep = || PredefinedMenuItem::separator(app);
    Menu::with_items(
        app,
        &[
            &item("area", "Capture Area")?,
            &item("previous", "Capture Previous Area")?,
            &item("window", "Capture Window")?,
            &item("fullscreen", "Capture Fullscreen")?,
            &timer,
            &item("scrolling", "Scrolling Capture")?,
            &item("ocr", "Capture Text (OCR)")?,
            &item("allinone", "All-in-One")?,
            &sep()?,
            &rec,
            &gif,
            &sep()?,
            &item("restore", "Restore Last Capture")?,
            &item("history", "Capture History…")?,
            &item("folder", "Open Captures Folder")?,
            &icons,
            &sep()?,
            &item("settings", "Settings…")?,
            &PredefinedMenuItem::quit(app, Some("Quit Snapcrab"))?,
        ],
    )
}

fn register_hotkeys(app: &AppHandle) -> CmdResult<()> {
    let gs = app.global_shortcut();
    gs.unregister_all().ok();
    let hotkeys = cfg(app).hotkeys;
    let mut map = st(app).shortcuts.lock().unwrap();
    map.clear();
    let mut errors = vec![];
    for (action, key) in hotkeys {
        if key.trim().is_empty() {
            continue;
        }
        match key.parse::<Shortcut>() {
            Ok(s) => match gs.register(s) {
                Ok(()) => {
                    map.insert(s.id(), action);
                }
                Err(e) => errors.push(format!("{key}: {e}")),
            },
            Err(e) => errors.push(format!("{key}: {e}")),
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) }
}

fn main() {
    tauri::Builder::default()
        .manage(St::default())
        .plugin(tauri_plugin_drag::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let action = st(app).shortcuts.lock().unwrap().get(&shortcut.id()).cloned();
                        if let Some(a) = action {
                            dispatch(app, &a);
                        }
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            window_arg, get_config, set_config, action, selector_info, selector_done, scroll_finish,
            overlay_items, overlay_close, overlay_layout, history_items, quick_access, copy_file, reveal,
            delete_file, edit, pin, ocr_file, upload, write_image, video_export, read_file
        ])
        .setup(|app| {
            app.set_activation_policy(tauri::ActivationPolicy::Accessory); // menu bar only
            let h = app.handle().clone();
            let c = load_config(&h);
            app.asset_protocol_scope().allow_directory(&c.save_dir, true).ok();
            *st(&h).cfg.lock().unwrap() = c;
            if let Err(e) = register_hotkeys(&h) {
                eprintln!("hotkeys: {e}");
            }
            TrayIconBuilder::with_id("main")
                .icon_templated(Image::from_bytes(include_bytes!("../icons/tray.png"))?)
                .tooltip("Snapcrab")
                .menu(&build_menu(&h)?)
                .on_menu_event(|app, e| dispatch(app, e.id().as_ref()))
                .build(app)?;
            Ok(())
        })
        // Keep running with no windows open (menu-bar app).
        .build(tauri::generate_context!())
        .expect("error while building Snapcrab")
        .run(|_, e| {
            if let tauri::RunEvent::ExitRequested { api, code: None, .. } = e {
                api.prevent_exit();
            }
        });
}
