#!/usr/bin/env bash
# Package the app as "DJ Mix.app" inside a drag-to-Applications DMG.
#
#   packaging/macos/build-dmg.sh <version> <binary> <out-dir>
#
# Signs with $MACOS_SIGN_IDENTITY (Developer ID, hardened runtime) if set, otherwise
# ad-hoc. Notarizing is done separately (see .github/workflows/release.yml).
set -euo pipefail

version="$1"
binary="$2"
out="$3"

name="DJ Mix"
exe="dj-mix"
bundle_id="${MACOS_BUNDLE_ID:-io.github.dj-mix}"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
app="$work/dmg/$name.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/$exe"
chmod +x "$app/Contents/MacOS/$exe"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$name</string>
  <key>CFBundleDisplayName</key><string>$name</string>
  <key>CFBundleIdentifier</key><string>$bundle_id</string>
  <key>CFBundleExecutable</key><string>$exe</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST

if [[ -n "${MACOS_SIGN_IDENTITY:-}" ]]; then
  codesign --force --options runtime --timestamp --sign "$MACOS_SIGN_IDENTITY" "$app"
else
  codesign --force --sign - "$app"
fi
codesign --verify --strict "$app"

ln -s /Applications "$work/dmg/Applications"
mkdir -p "$out"
dmg="$out/DJ-Mix-$version-macos.dmg"
rm -f "$dmg"
hdiutil create -volname "$name $version" -srcfolder "$work/dmg" -ov -format UDZO "$dmg" >/dev/null
if [[ -n "${MACOS_SIGN_IDENTITY:-}" ]]; then
  codesign --force --timestamp --sign "$MACOS_SIGN_IDENTITY" "$dmg"
fi
echo "$dmg"
