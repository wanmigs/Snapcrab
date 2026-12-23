# Snapcrab

A small macOS menu-bar screenshot tool written in Rust. It does capture, OCR, screen recording and quick annotation, using the tools macOS already ships with:

- `screencapture` for screenshots and recordings
- the Vision framework (through JavaScript for Automation) for OCR
- Preview's Markup for annotation

## Features

| Action | Hotkey | Result |
|---|---|---|
| Capture Area | `⌥⇧1` | Saves a PNG and copies it to the clipboard |
| Capture Window | `⌥⇧2` | Saves a PNG without the window shadow and copies it to the clipboard |
| Capture Fullscreen | `⌥⇧3` | Saves a PNG and copies it to the clipboard |
| Capture Text (OCR) | `⌥⇧4` | Copies the recognised text to the clipboard |
| Record Screen | `⌥⇧5` | Saves a `.mov` with clicks shown. Stop it from the menu-bar stop button |

From the menu-bar icon you can also choose **Annotate Last Capture** (opens it in Preview Markup) and **Open Captures Folder**.

Captures are saved to `~/Pictures/Snapcrab/`. Press `Esc` during a capture to cancel.

## Install

Requirements: macOS 12 or later, and Rust (install it from https://rustup.rs).

```sh
git clone https://github.com/wanmigs/RustShotX.git
cd RustShotX
./bundle.sh          # builds, ad-hoc signs, installs /Applications/Snapcrab.app
open /Applications/Snapcrab.app
```

### Permissions (first run)

1. The first capture triggers a macOS prompt. Open **System Settings → Privacy & Security → Screen & System Audio Recording** and turn on **Snapcrab**.
2. Quit Snapcrab from its menu and open it again.
3. If you get no notifications, allow them for **Script Editor**. Snapcrab sends notifications through `osascript`.

The app has an ad-hoc signature, so macOS may forget the Screen Recording permission after you rebuild it. If captures come out blank or fail, remove Snapcrab from that list and add it again.

### Launch at login

**System Settings → General → Login Items → +** → choose `/Applications/Snapcrab.app`.

## Uninstall

```sh
pkill -x snapcrab; rm -rf /Applications/Snapcrab.app
```

## Develop

```sh
cargo run            # runs from the terminal (permission is granted to the terminal app)
```
