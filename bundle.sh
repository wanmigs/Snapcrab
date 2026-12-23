#!/bin/bash
# Build Snapcrab.app and install it to /Applications.
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release
APP=target/Snapcrab.app
rm -rf "$APP" && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/snapcrab "$APP/Contents/MacOS/"

# App icon: icons/icon.png -> .icns
SET=target/icon.iconset; rm -rf "$SET"; mkdir -p "$SET"
for s in 16 32 128 256 512; do
  sips -z $s $s icons/icon.png --out "$SET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s*2)) $((s*2)) icons/icon.png --out "$SET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$SET" -o "$APP/Contents/Resources/icon.icns"

VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Snapcrab</string>
  <key>CFBundleDisplayName</key><string>Snapcrab</string>
  <key>CFBundleIdentifier</key><string>dev.snapcrab</string>
  <key>CFBundleExecutable</key><string>snapcrab</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSUIElement</key><true/>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>NSMicrophoneUsageDescription</key><string>Snapcrab records microphone audio with screen recordings when enabled.</string>
  <key>NSAppleEventsUsageDescription</key><string>Snapcrab uses AppleScript to copy captures to the clipboard and show notifications.</string>
</dict></plist>
PLIST
codesign --force --deep --sign - "$APP"
pkill -x snapcrab 2>/dev/null || true
rm -rf /Applications/Snapcrab.app && cp -R "$APP" /Applications/
echo "Installed /Applications/Snapcrab.app"
