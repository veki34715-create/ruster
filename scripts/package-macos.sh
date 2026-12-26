#!/usr/bin/env bash
set -euo pipefail

# Builds Ruster.app (ad-hoc signed, or Developer ID signed when MACOS_CERTIFICATE_P12
# and MACOS_CERTIFICATE_PASSWORD are set), packages a .dmg and .tar.gz under dist/,
# and writes SHA256SUMS-macos.txt. Notarization runs when MACOS_NOTARY_APPLE_ID,
# MACOS_NOTARY_PASSWORD and MACOS_NOTARY_TEAM_ID are also set.

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

UNIVERSAL=0
for arg in "$@"; do
  case "$arg" in
    --universal) UNIVERSAL=1 ;;
    -h|--help)
      echo "Usage: scripts/package-macos.sh [--universal]"
      echo "Builds Ruster.app and a .dmg/.tar.gz under dist/."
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
if [ "$UNIVERSAL" -eq 1 ]; then
  LABEL="universal"
else
  LABEL="$ARCH"
fi
NAME="ruster-${VERSION}-macos-${LABEL}"
DIST="$ROOT/dist"

TMP_DIR="$(mktemp -d)"
KEYCHAIN=""
cleanup() {
  if [ -n "$KEYCHAIN" ]; then
    security delete-keychain "$KEYCHAIN" >/dev/null 2>&1 || true
  fi
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

APP="$TMP_DIR/Ruster.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$DIST"

CARGO_FLAGS=(--locked)
echo "Building Ruster $VERSION for macOS ($LABEL)..."
if [ "$UNIVERSAL" -eq 1 ]; then
  if ! command -v lipo >/dev/null 2>&1; then
    echo "lipo is required for --universal. Run this on macOS with both Rust targets installed." >&2
    exit 1
  fi
  rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
  cargo build --release "${CARGO_FLAGS[@]}" --features native-window --target aarch64-apple-darwin
  cargo build --release "${CARGO_FLAGS[@]}" --features native-window --target x86_64-apple-darwin
  lipo -create -output "$APP/Contents/MacOS/ruster" \
    target/aarch64-apple-darwin/release/ruster \
    target/x86_64-apple-darwin/release/ruster
else
  cargo build --release "${CARGO_FLAGS[@]}" --features native-window
  cp target/release/ruster "$APP/Contents/MacOS/ruster"
fi
chmod +x "$APP/Contents/MacOS/ruster"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Ruster</string>
  <key>CFBundleDisplayName</key><string>Ruster</string>
  <key>CFBundleIdentifier</key><string>io.ruster.launcher</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleExecutable</key><string>ruster</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.games</string>
</dict>
</plist>
PLIST

cp README.md LICENSE "$APP/Contents/Resources/"
if [ -f web/assets/inter-LICENSE.txt ]; then
  cp web/assets/inter-LICENSE.txt "$APP/Contents/Resources/INTER-LICENSE.txt"
fi

SIGNED=0
if [ -n "${MACOS_CERTIFICATE_P12:-}" ] && command -v security >/dev/null 2>&1; then
  KEYCHAIN="$TMP_DIR/ruster.keychain-db"
  KEYCHAIN_PASSWORD="${MACOS_KEYCHAIN_PASSWORD:-ruster-ci}"
  echo "$MACOS_CERTIFICATE_P12" | base64 --decode > "$TMP_DIR/cert.p12"
  security create-keychain -p "$KEYCHAIN_PASSWORD" "$KEYCHAIN"
  security set-keychain-settings -lut 21600 "$KEYCHAIN"
  security unlock-keychain -p "$KEYCHAIN_PASSWORD" "$KEYCHAIN"
  security import "$TMP_DIR/cert.p12" -k "$KEYCHAIN" -P "${MACOS_CERTIFICATE_PASSWORD:-}" -T /usr/bin/codesign
  security set-key-partition-list -S apple-tool:,apple: -s -k "$KEYCHAIN_PASSWORD" "$KEYCHAIN" >/dev/null
  IDENTITY="$(security find-identity -v -p codesigning "$KEYCHAIN" | awk '/Developer ID Application/ {print $2; exit}')"
  if [ -z "$IDENTITY" ]; then
    echo "MACOS_CERTIFICATE_P12 does not contain a Developer ID Application identity." >&2
    exit 1
  fi
  codesign --force --deep --options runtime --timestamp --sign "$IDENTITY" "$APP"
  SIGNED=1
elif command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP"
else
  echo "Notice: codesign is unavailable; leaving Ruster.app unsigned."
fi
if command -v codesign >/dev/null 2>&1; then
  codesign --verify --deep --strict "$APP"
fi

DMG="$DIST/$NAME.dmg"
if command -v hdiutil >/dev/null 2>&1; then
  ln -s /Applications "$TMP_DIR/Applications"
  rm -f "$DMG"
  hdiutil create -volname "Ruster" -srcfolder "$TMP_DIR" -ov -format UDZO "$DMG" >/dev/null
else
  echo "Notice: hdiutil is unavailable; skipping the .dmg (build on macOS to include it)."
fi

TARBALL="$DIST/$NAME.tar.gz"
tar -czf "$TARBALL" -C "$TMP_DIR" Ruster.app

if [ "$SIGNED" -eq 1 ] && [ -f "$DMG" ] && [ -n "${MACOS_NOTARY_APPLE_ID:-}" ] && [ -n "${MACOS_NOTARY_PASSWORD:-}" ] && [ -n "${MACOS_NOTARY_TEAM_ID:-}" ]; then
  echo "Notarizing $DMG..."
  xcrun notarytool submit "$DMG" \
    --apple-id "$MACOS_NOTARY_APPLE_ID" \
    --password "$MACOS_NOTARY_PASSWORD" \
    --team-id "$MACOS_NOTARY_TEAM_ID" \
    --wait
  xcrun stapler staple "$DMG"
fi

(
  cd "$DIST"
  names=("$NAME.tar.gz")
  if [ -f "$NAME.dmg" ]; then
    names+=("$NAME.dmg")
  fi
  shasum -a 256 "${names[@]}" > "SHA256SUMS-macos.txt"
)

echo "Packaged:"
echo "  $TARBALL"
if [ -f "$DMG" ]; then
  echo "  $DMG"
fi
echo "  $DIST/SHA256SUMS-macos.txt"
