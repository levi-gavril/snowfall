#!/usr/bin/env bash
# Builds a universal (Apple Silicon + Intel) Snowfall.app and a DMG.
# Requires the Xcode command line tools (lipo, iconutil, codesign, hdiutil).
set -euo pipefail
cd "$(dirname "$0")/../.."
VERSION=$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2)
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build -p snowfall --release --target aarch64-apple-darwin
cargo build -p snowfall --release --target x86_64-apple-darwin

APP=dist/Snowfall.app
rm -rf "$APP" && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create -output "$APP/Contents/MacOS/Snowfall" \
  target/aarch64-apple-darwin/release/Snowfall target/x86_64-apple-darwin/release/Snowfall
sed "s/__VERSION__/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
iconutil -c icns assets/icon/Snowfall.iconset -o "$APP/Contents/Resources/Snowfall.icns"
cp LICENSE "$APP/Contents/Resources/LICENSE.txt"

# Ad-hoc signature so the binary runs on Apple Silicon. This is NOT a
# Developer ID signature and the app is NOT notarized.
codesign --force --deep --sign - "$APP"

rm -f dist/Snowfall-macOS.dmg
STAGE=$(mktemp -d)
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
# hdiutil occasionally fails with "Resource busy" on CI machines; retry.
for attempt in 1 2 3 4 5; do
  if hdiutil create -volname "Snowfall" -srcfolder "$STAGE" -ov -format UDZO dist/Snowfall-macOS.dmg; then break; fi
  if [ "$attempt" = 5 ]; then echo "hdiutil failed" >&2; exit 1; fi
  sleep $((attempt * 5))
done
rm -rf "$STAGE"
(cd dist && zip -qry Snowfall-macOS-app.zip Snowfall.app)
ls -la dist
