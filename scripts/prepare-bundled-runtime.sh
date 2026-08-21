#!/bin/sh
set -eu

PROJECT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
RUNTIME_DIR="$PROJECT_DIR/src-tauri/resources/runtime"
PYTHON_RELEASE="20260510"
PYTHON_VERSION="3.10.20"
SSHUTTLE_VERSION="1.3.2"
MARKER="python=$PYTHON_VERSION+$PYTHON_RELEASE sshuttle=$SSHUTTLE_VERSION"

if [ "$(uname -s)" != "Darwin" ]; then
  echo "Bundled runtime preparation currently supports macOS only." >&2
  exit 1
fi

case "$(uname -m)" in
  arm64) PYTHON_TARGET="aarch64-apple-darwin" ;;
  x86_64) PYTHON_TARGET="x86_64-apple-darwin" ;;
  *)
    echo "Unsupported macOS architecture: $(uname -m)" >&2
    exit 1
    ;;
esac

if [ -x "$RUNTIME_DIR/python/bin/python3" ] \
  && [ -f "$RUNTIME_DIR/VERSIONS" ] \
  && [ "$(sed -n '1p' "$RUNTIME_DIR/VERSIONS")" = "$MARKER" ] \
  && "$RUNTIME_DIR/python/bin/python3" -I -m sshuttle --version >/dev/null 2>&1; then
  echo "Bundled Python and sshuttle runtime is already prepared."
  exit 0
fi

TEMP_DIR=$(mktemp -d "${TMPDIR:-/tmp}/sshpilot-runtime.XXXXXX")
trap 'rm -rf "$TEMP_DIR"' EXIT INT TERM

ARCHIVE="cpython-$PYTHON_VERSION+$PYTHON_RELEASE-$PYTHON_TARGET-install_only.tar.gz"
RELEASE_URL="https://github.com/astral-sh/python-build-standalone/releases/download/$PYTHON_RELEASE"

echo "Downloading embedded Python $PYTHON_VERSION for $PYTHON_TARGET..."
curl --fail --location --silent --show-error \
  "$RELEASE_URL/$ARCHIVE" \
  --output "$TEMP_DIR/$ARCHIVE"
curl --fail --location --silent --show-error \
  "$RELEASE_URL/SHA256SUMS" \
  --output "$TEMP_DIR/SHA256SUMS"

EXPECTED_SHA=$(awk -v archive="$ARCHIVE" '$2 == archive { print $1; exit }' "$TEMP_DIR/SHA256SUMS")
if [ -z "$EXPECTED_SHA" ]; then
  echo "Could not find a published checksum for $ARCHIVE." >&2
  exit 1
fi
ACTUAL_SHA=$(shasum -a 256 "$TEMP_DIR/$ARCHIVE" | awk '{ print $1 }')
if [ "$EXPECTED_SHA" != "$ACTUAL_SHA" ]; then
  echo "Embedded Python checksum verification failed." >&2
  exit 1
fi

mkdir -p "$TEMP_DIR/extracted"
tar -xzf "$TEMP_DIR/$ARCHIVE" -C "$TEMP_DIR/extracted"

echo "Installing sshuttle $SSHUTTLE_VERSION into the embedded runtime..."
"$TEMP_DIR/extracted/python/bin/python3" -m pip install \
  --disable-pip-version-check \
  --no-cache-dir \
  --no-compile \
  "sshuttle==$SSHUTTLE_VERSION"
"$TEMP_DIR/extracted/python/bin/python3" -I -m sshuttle --version

rm -rf "$RUNTIME_DIR"
mkdir -p "$RUNTIME_DIR"
mv "$TEMP_DIR/extracted/python" "$RUNTIME_DIR/python"
printf '%s\n' "$MARKER" > "$RUNTIME_DIR/VERSIONS"

echo "Bundled runtime prepared at $RUNTIME_DIR."
