#!/bin/bash
# Build and install DeepVoice for the current Linux user.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

cargo build --release
install -Dm755 target/release/deepvoice "$HOME/.local/bin/deepvoice"
install -Dm644 assets/AppIcon.png "$HOME/.local/share/icons/hicolor/1024x1024/apps/deepvoice.png"
for size in 16 24 32 48 64 128 256 512; do
    install -Dm644 "assets/AppIcon-${size}.png" \
        "$HOME/.local/share/icons/hicolor/${size}x${size}/apps/deepvoice.png"
done
mkdir -p "$HOME/.local/share/applications"
sed -e "s|@BIN@|$HOME/.local/bin/deepvoice|g" \
    -e "s|@ICON@|deepvoice|g" \
    packaging/linux/deepvoice.desktop > "$HOME/.local/share/applications/deepvoice.desktop"
echo "Installed. Run 'deepvoice' (or use the DeepVoice launcher)."
echo "First run opens Settings; the Download model button will fetch GigaAM into ~/.deepvoice/models."
