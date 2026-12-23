# Snapcrab

A macOS menu-bar app for screenshots and screen recording, written in Rust with [Tauri](https://tauri.app). It covers capture, a quick-access preview, annotation, pinning, OCR, scrolling capture, GIFs, history and upload.

## Features

| Feature | Default hotkey | Notes |
|---|---|---|
| Capture Area | `⌥⇧1` | Freezes the screen while you select. Has a crosshair, live size readout and pixel magnifier. `Enter` = full screen |
| Capture Window | `⌥⇧2` | Window shadow is optional |
| Capture Fullscreen | `⌥⇧3` | Self-timer (3 / 5 / 10 s) is in the menu |
| Capture Text (OCR) | `⌥⇧4` | Copies the recognised text (Vision framework, on-device) |
| Record Screen | `⌥⇧5` | `.mov` of an area or the full screen. Optional mic audio and click highlights. Press again to stop |
| Record GIF | `⌥⇧6` | Recorded, then converted to an optimised GIF |
| Scrolling Capture | `⌥⇧7` | Select an area, scroll slowly, click **Done**. Frames are stitched into one tall image |
| Capture Previous Area | `⌥⇧8` | Captures the last selected area again |
| All-in-One | `⌥⇧9` | The macOS capture toolbar |
| Capture History | `⌥⇧0` | Search and filter every capture |

All hotkeys can be changed in **Settings**.

**After a capture**, the Quick Access overlay appears in the bottom-left corner. From there you can:
- copy, save, annotate, pin, copy the text, upload or delete the capture
- drag it straight into another app (Slack, Mail, Finder…)

**Annotation editor:**
- tools: arrow, line, rectangle, ellipse (filled or outlined), pen, highlighter, text, numbered counters, blur, pixelate, spotlight, crop
- objects can be moved and deleted; undo and redo are supported
- holding Shift locks lines to 45° and shapes to squares
- **Style** adds a gradient background with padding, rounded corners and a shadow

**Pinned screenshots** float above every window:
- scroll to zoom
- `⌥`+scroll or `1`–`9` changes opacity
- right-click opens a menu; double-click or `Esc` closes it

**Video tools:**
- trim a recording, remove its audio, and export it as MOV, MP4 or GIF

**Other features:**
- **Restore Last Capture** and **Hide Desktop Icons**, both in the menu
- **Upload** runs any shell command you configure (S3, your own server, imgur…) and copies the URL it prints

Captures are saved to `~/Pictures/Snapcrab/` (you can change this).

## Install

**Requirements:**
- macOS 12 or later
- Rust, from https://rustup.rs
- Xcode Command Line Tools (`xcode-select --install`)
- ffmpeg (optional, needed for GIF export and video trimming): `brew install ffmpeg`

```sh
git clone https://github.com/wanmigs/Snapcrab.git
cd Snapcrab
./bundle.sh          # builds, ad-hoc signs, installs /Applications/Snapcrab.app
open /Applications/Snapcrab.app
```

The Snapcrab icon appears in the menu bar. The app has no Dock icon.

### Permissions (first run)

1. **Screen Recording:** the first capture triggers a macOS prompt. Go to **System Settings → Privacy & Security → Screen & System Audio Recording** and turn on **Snapcrab**. Then quit Snapcrab from its menu and open it again.
2. **Microphone:** asked for only if you turn on *Record microphone audio*.
3. **Automation / Notifications:** Snapcrab uses `osascript` for the clipboard and notifications. Allow these if macOS asks.

The app has an ad-hoc signature, so macOS may forget the Screen Recording permission after you rebuild it. If captures come out blank or fail, remove Snapcrab from that list and add it again.

### Launch at login

**System Settings → General → Login Items → +** → choose `/Applications/Snapcrab.app`.

### Upload setup (optional)

In **Settings → Upload**, enter a command that uploads `$FILE` and prints a URL. For example:

```sh
curl -s -F "file=@$FILE" https://your-host.example/upload
```

## Uninstall

```sh
pkill -x snapcrab; rm -rf /Applications/Snapcrab.app ~/Library/Application\ Support/dev.snapcrab
```

## Develop

```
src/main.rs     backend: tray, hotkeys, capture/record flows, commands
src/stitch.rs   scrolling-capture frame stitching (cargo test)
ui/*.html       windows: select, overlay, editor, pin, history, settings, video, scroll
```

```sh
cargo test           # stitching test
cargo run            # run unbundled (Screen Recording permission goes to your terminal)
./bundle.sh          # build + install the .app
```

## Limitations

- Area selection and freeze cover the main display only.
- Scrolling capture follows downward scrolling only. You scroll by hand; there is no auto-scroll.
- Recording has no system audio, webcam overlay or keystroke display.
- There is no hosted cloud. Upload uses your own command.
