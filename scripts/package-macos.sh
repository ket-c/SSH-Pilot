#!/bin/sh
set -eu

PROJECT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
APP_NAME="${APP_NAME:-SSHPilot}"
APP_DISPLAY_NAME="${APP_DISPLAY_NAME:-SSHPilot}"
APP_BUNDLE_ID="${APP_BUNDLE_ID:-com.sshpilot.app}"
TARGET_DIR="${CARGO_TARGET_DIR:-$PROJECT_DIR/target}"
APP_PATH="${APP_PATH:-$TARGET_DIR/release/bundle/macos/$APP_NAME.app}"
BIN_PATH="$TARGET_DIR/release/sshpilot"

if [ "$(uname -s)" != "Darwin" ]; then
  echo "macOS app packaging requires macOS." >&2
  exit 1
fi
sh "$PROJECT_DIR/scripts/prepare-bundled-runtime.sh"
if [ -e "$APP_PATH" ]; then
  echo "Refusing to overwrite existing app bundle: $APP_PATH" >&2
  exit 1
fi
if [ ! -x "$BIN_PATH" ]; then
  (cd "$PROJECT_DIR" && cargo build --release)
fi

mkdir -p "$APP_PATH/Contents/MacOS" "$APP_PATH/Contents/Resources"
cp "$BIN_PATH" "$APP_PATH/Contents/MacOS/sshpilot"
cp "$PROJECT_DIR/src/icons/icon.icns" "$APP_PATH/Contents/Resources/AppIcon.icns"
RUNTIME_DIR="$PROJECT_DIR/src/resources/runtime"
if [ ! -x "$RUNTIME_DIR/python/bin/python3" ] || ! "$RUNTIME_DIR/python/bin/python3" -I -m sshuttle --version >/dev/null 2>&1; then
  echo "The bundled Python/sshuttle runtime failed validation; refusing to package an app that depends on system sshuttle." >&2
  exit 1
fi
cp -R "$RUNTIME_DIR" "$APP_PATH/Contents/Resources/runtime"
cat > "$APP_PATH/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>sshpilot</string>
  <key>CFBundleIdentifier</key><string>$APP_BUNDLE_ID</string>
  <key>CFBundleName</key><string>$APP_DISPLAY_NAME</string>
  <key>CFBundleDisplayName</key><string>$APP_DISPLAY_NAME</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>0.1.0</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>CFBundleIconFile</key><string>AppIcon</string>
</dict>
</plist>
PLIST
printf 'APPL????' > "$APP_PATH/Contents/PkgInfo"
codesign --force --deep --sign - "$APP_PATH"
echo "Native app bundle created at $APP_PATH"
