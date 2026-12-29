#!/usr/bin/env bash
set -euo pipefail

# Packages Trimdeck as a native macOS .app bundle so Cmd shortcuts,
# Dock icon, menus, and activation work cleanly.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
APP_NAME="Trimdeck"
APP_BUNDLE="$PROJECT_DIR/$APP_NAME.app"
BUILD_PROFILE="${1:-debug}"

cd "$PROJECT_DIR"

if [[ "$BUILD_PROFILE" == "release" ]]; then
    cargo build --release --locked
    BIN_PATH="$PROJECT_DIR/target/release/trimdeck"
else
    cargo build --locked
    BIN_PATH="$PROJECT_DIR/target/debug/trimdeck"
fi

rm -rf "$APP_BUNDLE"
mkdir -p "$APP_BUNDLE/Contents/MacOS"
mkdir -p "$APP_BUNDLE/Contents/Resources"

cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/trimdeck"

ICON_PNG="$PROJECT_DIR/assets/AppIcon.png"
ICON_ICNS="$PROJECT_DIR/assets/AppIcon.icns"

if [[ -f "$ICON_PNG" && ( ! -f "$ICON_ICNS" || "$ICON_PNG" -nt "$ICON_ICNS" ) ]]; then
    echo "Generating AppIcon.icns from AppIcon.png..."
    ICONSET_DIR="$(mktemp -d)/AppIcon.iconset"
    mkdir -p "$ICONSET_DIR"
    for size in 16 32 128 256 512; do
        double=$((size * 2))
        sips -z "$size" "$size" "$ICON_PNG" --out "$ICONSET_DIR/icon_${size}x${size}.png" >/dev/null
        sips -z "$double" "$double" "$ICON_PNG" --out "$ICONSET_DIR/icon_${size}x${size}@2x.png" >/dev/null
    done
    iconutil -c icns "$ICONSET_DIR" -o "$ICON_ICNS"
    rm -rf "$(dirname "$ICONSET_DIR")"
fi

if [[ -f "$ICON_ICNS" ]]; then
    cp "$ICON_ICNS" "$APP_BUNDLE/Contents/Resources/AppIcon.icns"
fi

cat > "$APP_BUNDLE/Contents/Info.plist" << 'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Trimdeck</string>
    <key>CFBundleDisplayName</key>
    <string>Trimdeck</string>
    <key>CFBundleIdentifier</key>
    <string>dev.trimdeck.app</string>
    <key>CFBundleVersion</key>
    <string>0.1.0</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
    <key>CFBundleExecutable</key>
    <string>trimdeck</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF

echo "Bundled $APP_BUNDLE ($BUILD_PROFILE)"
echo "Launch with: open \"$APP_BUNDLE\""
