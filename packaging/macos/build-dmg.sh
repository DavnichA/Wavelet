#!/usr/bin/env bash
# Builds Wavelet.app and a drag-to-Applications .dmg.
# Usage: packaging/macos/build-dmg.sh [rust-target-triple]
#   e.g. packaging/macos/build-dmg.sh aarch64-apple-darwin
set -euo pipefail
cd "$(dirname "$0")/../.."

TARGET="${1:-}"
VERSION="$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')"
if [[ -n "$TARGET" ]]; then
  cargo build --release --target "$TARGET"
  BIN="target/$TARGET/release/wavelet"
  ARCH="${TARGET%%-*}"
  [[ "$ARCH" == "aarch64" ]] && ARCH="arm64"
else
  cargo build --release
  BIN="target/release/wavelet"
  ARCH="$(uname -m)"
fi

OUT="dist"
APP="$OUT/Wavelet.app"
rm -rf "$APP" "$OUT/staging"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$OUT/staging"

cp "$BIN" "$APP/Contents/MacOS/wavelet"
cp assets/icon.icns "$APP/Contents/Resources/icon.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Wavelet</string>
  <key>CFBundleDisplayName</key><string>Wavelet</string>
  <key>CFBundleIdentifier</key><string>com.davnicha.wavelet</string>
  <key>CFBundleExecutable</key><string>wavelet</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key><string>Audio file</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>CFBundleTypeExtensions</key>
      <array>
        <string>mp3</string>
        <string>flac</string>
        <string>ogg</string>
        <string>wav</string>
        <string>m4a</string>
        <string>aac</string>
        <string>mp4</string>
        <string>m3u</string>
        <string>m3u8</string>
      </array>
      <key>LSItemContentTypes</key>
      <array>
        <string>public.audio</string>
        <string>public.mp3</string>
        <string>public.mpeg-4-audio</string>
        <string>com.microsoft.waveform-audio</string>
        <string>org.xiph.flac</string>
        <string>public.m3u-playlist</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
PLIST

# Ad-hoc signature: required for the app to run on Apple Silicon.
# (Without an Apple Developer ID the app is not notarized, see README.)
codesign --force --deep --sign - "$APP"

cp -R "$APP" "$OUT/staging/"
ln -s /Applications "$OUT/staging/Applications"
DMG="$OUT/Wavelet-${VERSION}-macos-${ARCH}.dmg"
rm -f "$DMG"
hdiutil create -volname "Wavelet" -srcfolder "$OUT/staging" -ov -format UDZO "$DMG" >/dev/null
rm -rf "$OUT/staging"
echo "Built $DMG"
