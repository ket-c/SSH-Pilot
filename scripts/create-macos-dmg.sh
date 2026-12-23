#!/bin/sh
set -eu

PROJECT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
TARGET_DIR="${CARGO_TARGET_DIR:-$PROJECT_DIR/target}"
APP_PATH="$TARGET_DIR/release/bundle/macos/SSHPilot.app"
DMG_DIR="$TARGET_DIR/release/bundle/dmg"
DMG_PATH="$DMG_DIR/SSHPilot_0.1.0_aarch64.dmg"

if [ "$(uname -s)" != "Darwin" ]; then
  echo "DMG packaging requires macOS." >&2
  exit 1
fi
if [ ! -d "$APP_PATH" ]; then
  echo "SSHPilot.app was not found. Build the app bundle first." >&2
  exit 1
fi

if ! codesign --verify --deep --strict "$APP_PATH" >/dev/null 2>&1; then
  echo "Applying a complete ad-hoc signature to the local app bundle..."
  codesign --force --deep --sign - "$APP_PATH"
fi
codesign --verify --deep --strict "$APP_PATH"

case "$(uname -m)" in
  arm64) DMG_ARCH="aarch64" ;;
  x86_64) DMG_ARCH="x64" ;;
  *)
    echo "Unsupported macOS architecture: $(uname -m)" >&2
    exit 1
    ;;
esac
DMG_PATH="$DMG_DIR/SSHPilot_0.1.0_${DMG_ARCH}.dmg"

STAGING_DIR=$(mktemp -d "${TMPDIR:-/tmp}/sshpilot-dmg.XXXXXX")
trap 'rm -rf "$STAGING_DIR"' EXIT INT TERM

mkdir -p "$DMG_DIR"
ditto "$APP_PATH" "$STAGING_DIR/SSHPilot.app"
ln -s /Applications "$STAGING_DIR/Applications"

echo "Creating $DMG_PATH..."
hdiutil create \
  -volname "SSHPilot" \
  -srcfolder "$STAGING_DIR" \
  -ov \
  -format UDZO \
  "$DMG_PATH"

echo "DMG installer created at $DMG_PATH."
