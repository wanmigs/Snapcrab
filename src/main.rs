// Snapcrab: menu-bar screenshot tool. Shells out to macOS-native tools:
// `screencapture` (capture/record), Vision via JXA (OCR), Preview (annotate).
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use std::{
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex},
    thread,
};
use tao::{
    event::{Event, StartCause},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::macos::{ActivationPolicy, EventLoopExtMacOS},
};
use tray_icon::{
    Icon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Area,
    Window,
    Full,
    Text,
    Record,
    Annotate,
    Folder,
}

const ACTIONS: [(Action, &str, Code); 5] = [
    (Action::Area, "Capture Area", Code::Digit1),
    (Action::Window, "Capture Window", Code::Digit2),
    (Action::Full, "Capture Fullscreen", Code::Digit3),
    (Action::Text, "Capture Text (OCR)", Code::Digit4),
    (Action::Record, "Record Screen", Code::Digit5),
];
const MODS: Modifiers = Modifiers::ALT.union(Modifiers::SHIFT);

const OCR_JXA: &str = r#"
ObjC.import('Vision');
function run(argv) {
  const req = $.VNRecognizeTextRequest.alloc.init;
  req.recognitionLevel = 0; // accurate
  req.usesLanguageCorrection = true;
  const h = $.VNImageRequestHandler.alloc.initWithURLOptions($.NSURL.fileURLWithPath(argv[0]), $());
  h.performRequestsError($([req]), null);
  const r = req.results, out = [];
  for (let i = 0; i < r.count; i++) out.push(r.objectAtIndex(i).topCandidates(1).objectAtIndex(0).string.js);
  return out.join('\n');
}"#;

fn out_dir() -> PathBuf {
    let d = PathBuf::from(std::env::var("HOME").unwrap()).join("Pictures/Snapcrab");
    std::fs::create_dir_all(&d).ok();
    d
}

fn stamp() -> String {
    let o = Command::new("date").arg("+%Y-%m-%d at %H.%M.%S").output().unwrap();
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn osa(script: &str) {
    Command::new("osascript").args(["-e", script]).status().ok();
}

fn notify(msg: &str) {
    osa(&format!(r#"display notification "{}" with title "Snapcrab""#, msg.replace('"', "'")));
}

/// Runs `screencapture` with `flags`; returns the file if the user didn't cancel.
fn capture(flags: &[&str], path: PathBuf) -> Option<PathBuf> {
    Command::new("screencapture").args(flags).arg(&path).status().ok()?;
    path.exists().then_some(path)
}

fn run(action: Action, last: &Mutex<Option<PathBuf>>) {
    let png = || out_dir().join(format!("Snapcrab {}.png", stamp()));
    let shot = match action {
        Action::Area => capture(&["-i", "-x"], png()),
        Action::Window => capture(&["-iW", "-x", "-o"], png()),
        Action::Full => capture(&["-x"], png()),
        Action::Record => {
            let mov = out_dir().join(format!("Snapcrab {}.mov", stamp()));
            // -v interactive recording: select area, stop from the menu bar stop button.
            if let Some(p) = capture(&["-v", "-i", "-k"], mov) {
                notify("Recording saved");
                Command::new("open").arg("-R").arg(&p).status().ok();
                *last.lock().unwrap() = Some(p);
            }
            return;
        }
        Action::Text => {
            let tmp = std::env::temp_dir().join("snapcrab-ocr.png");
            std::fs::remove_file(&tmp).ok();
            if let Some(p) = capture(&["-i", "-x"], tmp) {
                let o = Command::new("osascript")
                    .args(["-l", "JavaScript", "-e", OCR_JXA])
                    .arg(&p)
                    .output();
                std::fs::remove_file(&p).ok();
                let text = o.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
                if text.is_empty() {
                    notify("No text found");
                } else {
                    let mut pb = Command::new("pbcopy").stdin(std::process::Stdio::piped()).spawn().unwrap();
                    use std::io::Write;
                    pb.stdin.take().unwrap().write_all(text.as_bytes()).ok();
                    pb.wait().ok();
                    notify(&format!("Copied text: {}", text.chars().take(60).collect::<String>()));
                }
            }
            return;
        }
        Action::Annotate => {
            match last.lock().unwrap().clone() {
                // Preview has Markup (arrows, text, shapes, highlight, crop).
                Some(p) => { Command::new("open").args(["-a", "Preview"]).arg(p).status().ok(); }
                None => notify("Nothing captured yet"),
            }
            return;
        }
        Action::Folder => {
            Command::new("open").arg(out_dir()).status().ok();
            return;
        }
    };
    if let Some(p) = shot {
        let posix = p.display().to_string().replace('"', "\\\"");
        osa(&format!(r#"set the clipboard to (read (POSIX file "{posix}") as «class PNGf»)"#));
        notify("Saved & copied to clipboard");
        *last.lock().unwrap() = Some(p);
    }
}

/// 32x32 viewfinder glyph (template image, so macOS tints it for light/dark).
fn icon() -> Icon {
    let n = 32;
    let mut px = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let edge = |v: usize| v < 3 || v >= n - 3;
            let near = |v: usize| v < 11 || v >= n - 11;
            let bracket = (edge(x) && near(y)) || (edge(y) && near(x));
            let (dx, dy) = (x as i32 - 15, y as i32 - 15);
            let dot = dx * dx + dy * dy <= 16;
            if bracket || dot {
                px[(y * n + x) * 4 + 3] = 255;
            }
        }
    }
    Icon::from_rgba(px, n as u32, n as u32).unwrap()
}

fn main() {
    let mut event_loop = EventLoopBuilder::<Action>::with_user_event().build();
    event_loop.set_activation_policy(ActivationPolicy::Accessory); // menu bar only, no Dock icon

    let hk = GlobalHotKeyManager::new().unwrap();
    let mut menu_ids = vec![];
    let mut hotkeys = vec![];
    let menu = Menu::new();
    for (action, label, code) in ACTIONS {
        let hotkey = HotKey::new(Some(MODS), code);
        if let Err(e) = hk.register(hotkey) {
            eprintln!("hotkey {label} not registered: {e}");
        }
        hotkeys.push((hotkey.id(), action));
        let key = format!("{:?}", code).replace("Digit", "");
        let item = MenuItem::new(format!("{label}\t⌥⇧{key}"), true, None);
        menu_ids.push((item.id().clone(), action));
        menu.append(&item).unwrap();
    }
    menu.append(&PredefinedMenuItem::separator()).unwrap();
    for (action, label) in [(Action::Annotate, "Annotate Last Capture"), (Action::Folder, "Open Captures Folder")] {
        let item = MenuItem::new(label, true, None);
        menu_ids.push((item.id().clone(), action));
        menu.append(&item).unwrap();
    }
    menu.append(&PredefinedMenuItem::separator()).unwrap();
    menu.append(&PredefinedMenuItem::quit(Some("Quit Snapcrab"))).unwrap();

    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        if let Some((_, a)) = menu_ids.iter().find(|(id, _)| *id == e.id) {
            proxy.send_event(*a).ok();
        }
    })));
    let proxy = event_loop.create_proxy();
    GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
        if e.state == HotKeyState::Pressed {
            if let Some((_, a)) = hotkeys.iter().find(|(id, _)| *id == e.id) {
                proxy.send_event(*a).ok();
            }
        }
    }));

    let last = Arc::new(Mutex::new(None));
    let busy = Arc::new(Mutex::new(()));
    let mut _tray = None;
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let _keep = &hk;
        match event {
            // macOS requires the tray to be created once the loop is running.
            Event::NewEvents(StartCause::Init) => {
                _tray = Some(
                    TrayIconBuilder::new()
                        .with_menu(Box::new(menu.clone()))
                        .with_icon_templated(icon())
                        .with_tooltip("Snapcrab")
                        .build()
                        .unwrap(),
                );
            }
            Event::UserEvent(a) => {
                let (last, busy) = (last.clone(), busy.clone());
                // Off the main thread: screencapture -i blocks until the user finishes.
                // One capture at a time; extra presses while busy are ignored.
                thread::spawn(move || {
                    if let Ok(_g) = busy.try_lock() {
                        run(a, &last);
                    }
                });
            }
            _ => {}
        }
    });
}
