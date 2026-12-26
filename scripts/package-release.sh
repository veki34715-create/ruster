#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

NO_NATIVE=0
for arg in "$@"; do
  case "$arg" in
    --no-native) NO_NATIVE=1 ;;
    -h|--help)
      echo "Usage: scripts/package-release.sh [--no-native]"
      echo "Builds Linux release archives under dist/."
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 2
      ;;
  esac
done

VERSION="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' Cargo.toml | head -n 1)"
if [ -z "$VERSION" ]; then
  echo "Could not read version from Cargo.toml" >&2
  exit 1
fi
ARCH="$(uname -m)"
NAME="ruster-${VERSION}-linux-${ARCH}"
DIST="$ROOT/dist"

CARGO_FLAGS=()
if [ -f Cargo.lock ]; then
  CARGO_FLAGS+=(--locked)
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT
STAGE="$TMP_DIR/$NAME"
mkdir -p "$STAGE" "$DIST"

echo "Building portable release (version $VERSION, arch $ARCH)..."
cargo build --release "${CARGO_FLAGS[@]}"
cp target/release/ruster "$STAGE/ruster"
chmod +x "$STAGE/ruster"

cp README.md "$STAGE/README.md"
cp LICENSE "$STAGE/LICENSE"
if [ -f web/assets/inter-LICENSE.txt ]; then
  cp web/assets/inter-LICENSE.txt "$STAGE/INTER-LICENSE.txt"
fi

if [ "$NO_NATIVE" -eq 1 ]; then
  echo "Skipping desktop binary (--no-native)."
elif command -v pkg-config >/dev/null 2>&1 && pkg-config --exists webkit2gtk-4.1; then
  echo "Building native-window desktop binary..."
  cargo build --release --features native-window "${CARGO_FLAGS[@]}"
  cp target/release/ruster "$STAGE/ruster-desktop"
  chmod +x "$STAGE/ruster-desktop"
else
  echo "Notice: WebKitGTK 4.1 (webkit2gtk-4.1) was not found; packaging without ruster-desktop."
  echo "        Install libwebkit2gtk-4.1-dev and libgtk-3-dev, then re-run to include the native window."
fi

TARBALL="$DIST/$NAME.tar.gz"
ZIPFILE="$DIST/$NAME.zip"

tar -czf "$TARBALL" -C "$TMP_DIR" "$NAME"

if command -v zip >/dev/null 2>&1; then
  (cd "$TMP_DIR" && zip -qr "$ZIPFILE" "$NAME")
else
  python3 - "$TMP_DIR" "$NAME" "$ZIPFILE" <<'PY'
import os
import sys
import zipfile

root, folder, out = sys.argv[1], sys.argv[2], sys.argv[3]
base = os.path.join(root, folder)
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as archive:
    for dirpath, _, filenames in os.walk(base):
        for filename in sorted(filenames):
            path = os.path.join(dirpath, filename)
            arcname = os.path.relpath(path, root)
            info = zipfile.ZipInfo.from_file(path, arcname)
            info.compress_type = zipfile.ZIP_DEFLATED
            with open(path, "rb") as handle:
                archive.writestr(info, handle.read())
PY
fi

(
  cd "$DIST"
  shopt -s nullglob
  archives=(*.tar.gz *.zip)
  if [ "${#archives[@]}" -gt 0 ]; then
    printf '%s\n' "${archives[@]}" | LC_ALL=C sort | xargs sha256sum > SHA256SUMS
  fi
)

echo "Packaged:"
echo "  $TARBALL"
echo "  $ZIPFILE"
echo "  $DIST/SHA256SUMS"
