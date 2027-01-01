#!/bin/sh
# Local, ad-hoc signed macOS build. Both executables must stay in MacOS/.
set -eu
cd "$(dirname "$0")"
if [ "$(uname -s)" != Darwin ]; then
    echo "Build the app on a Mac with Xcode Command Line Tools." >&2
    exit 1
fi
cargo build --workspace --locked --release --features gpui_platform/runtime_shaders
bin="${CARGO_TARGET_DIR:-target}/release"
version=$(awk -F '"' '/^version = "/ { print $2; exit }' Cargo.toml)
test -n "$version"
"$bin/xpin-ios" check
out=dist/XPin.app
stage=$(mktemp -d "$PWD/.xpin-build.XXXXXX")
trap 'rm -rf "$stage"' EXIT
app="$stage/XPin.app"
resources="$app/Contents/Resources"
mkdir -p "$resources" "$app/Contents/MacOS" dist
cp "$bin/XPin" "$bin/xpin-ios" "$app/Contents/MacOS/"
cp LICENSE README.md platform/windows/perf/IOS.md crates/xpin-ios/MIT-Jackson-Coxson.txt "$resources/"
icons="$stage/XPin.iconset"
mkdir -p "$icons"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" crates/xpin-app/assets/perf.png --out "$icons/icon_${size}x${size}.png" >/dev/null
    twice=$((size * 2))
    sips -z "$twice" "$twice" crates/xpin-app/assets/perf.png --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$resources/XPin.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>XPin</string>
  <key>CFBundleIdentifier</key><string>local.xpin.desktop</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleExecutable</key><string>XPin</string>
  <key>CFBundleIconFile</key><string>XPin.icns</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>NSLocalNetworkUsageDescription</key><string>通过 Wi-Fi 连接已信任的 iPhone 和 iPad。</string>
  <key>NSBonjourServices</key><array><string>_apple-mobdev2._tcp</string></array>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app/Contents/MacOS/xpin-ios"
codesign --force --sign - "$app"
codesign --verify --strict --deep "$app"
if [ -e "$out" ]; then
    test -f "$out/Contents/MacOS/XPin"
    mv "$out" "$stage/previous.app"
fi
if ! mv "$app" "$out"; then
    if [ -d "$stage/previous.app" ]; then mv "$stage/previous.app" "$out"; fi
    exit 1
fi
echo "Built $out"
