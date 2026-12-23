#!/bin/bash
# Build DeepVoice.app from the Rust release binary. Run on macOS.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/bin:$PATH"

cargo build --release

APP="build/DeepVoice.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Frameworks" "$APP/Contents/Resources"
cp target/release/deepvoice "$APP/Contents/MacOS/DeepVoice"
cp resources/Info.plist "$APP/Contents/Info.plist"
cp resources/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
cp resources/models.json "$APP/Contents/Resources/models.json"
cp resources/styles.json "$APP/Contents/Resources/styles.json"
cp -R resources/i18n "$APP/Contents/Resources/i18n"
cp -R resources/en.lproj resources/ru.lproj "$APP/Contents/Resources/"

# ONNX Runtime ships as a dylib via the ort crate. Bundle it (and the clang
# runtime if present) so the app is self-contained.
for lib in target/release/libonnxruntime*.dylib target/release/libonnxruntime*.dylib.*; do
  [ -e "$lib" ] || continue
  cp "$lib" "$APP/Contents/Frameworks/"
done
# The linker points to the dylibs with @rpath; make sure our bundled Frameworks
# directory is on the runtime search path, and fix dependency install names.
install_name_tool -add_rpath '@executable_path/../Frameworks' "$APP/Contents/MacOS/DeepVoice" 2>/dev/null || true
for dylib in "$APP"/Contents/Frameworks/*.dylib; do
  [ -e "$dylib" ] || continue
  install_name_tool -id "@rpath/$(basename "$dylib")" "$dylib" 2>/dev/null || true
done

SIGN_IDENTITY="${DEEPVOICE_SIGN_IDENTITY:--}"
if [ "$SIGN_IDENTITY" = "auto" ]; then
  SIGN_IDENTITY=$(security find-identity -v -p codesigning 2>/dev/null | awk -F'"' '/Apple Development/ {print $2; exit}')
  SIGN_IDENTITY="${SIGN_IDENTITY:--}"
fi
codesign --force --deep --sign "$SIGN_IDENTITY" \
  --entitlements resources/DeepVoice.entitlements \
  "$APP" >/tmp/deepvoice-codesign.log 2>&1 || {
    echo "code signing with '$SIGN_IDENTITY' failed; falling back to ad-hoc" >&2
    codesign --force --deep --sign - --entitlements resources/DeepVoice.entitlements "$APP"
  }
codesign --verify --deep --strict --verbose=2 "$APP"
echo "Built $APP"
