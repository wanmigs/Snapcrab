#!/bin/bash
# Build Snapcrab.app and install to /Applications.
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release
APP=target/Snapcrab.app
rm -rf "$APP" && mkdir -p "$APP/Contents/MacOS"
cp target/release/snapcrab "$APP/Contents/MacOS/"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Snapcrab</string>
  <key>CFBundleIdentifier</key><string>dev.snapcrab</string>
  <key>CFBundleExecutable</key><string>snapcrab</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>LSUIElement</key><true/>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
</dict></plist>
PLIST
codesign --force --sign - "$APP"
rm -rf /Applications/Snapcrab.app && cp -R "$APP" /Applications/
echo "Installed /Applications/Snapcrab.app"
