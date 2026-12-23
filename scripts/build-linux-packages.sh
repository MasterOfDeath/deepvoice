#!/usr/bin/env bash
# Build installable .deb and .rpm packages for DeepVoice.
#
# Run on Linux from the repository root (or any directory):
#   bash scripts/build-linux-packages.sh
#
# Output: dist/deepvoice_<version>-<release>_<deb-arch>.deb
#         dist/deepvoice-<version>-<release>.<rpm-arch>.rpm
#         dist/SHA256SUMS
#
# Requires cargo, dpkg-deb, rpmbuild, sha256sum. Built for the host architecture:
# amd64/x86_64 or arm64/aarch64. On Debian: apt-get install rpm.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

for tool in cargo dpkg-deb rpmbuild sha256sum; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "build-linux-packages.sh: missing tool: $tool" >&2
        exit 1
    fi
done

VERSION="${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)}"
RELEASE="${RELEASE:-1}"
if [ -z "$VERSION" ]; then
    echo "build-linux-packages.sh: could not read version from Cargo.toml" >&2
    exit 1
fi

case "$(uname -m)" in
    x86_64|amd64)
        DEB_ARCH=amd64
        RPM_ARCH=x86_64
        ;;
    aarch64|arm64)
        DEB_ARCH=arm64
        RPM_ARCH=aarch64
        ;;
    *)
        echo "build-linux-packages.sh: unsupported architecture: $(uname -m)" >&2
        exit 1
        ;;
esac

DIST="$ROOT/dist"
STAGE="$ROOT/build/linux-packaging"
DEBROOT="$STAGE/debroot"
RPMTOP="$STAGE/rpmbuild"
mkdir -p "$DIST"
rm -rf "$STAGE"
mkdir -p "$DEBROOT/DEBIAN" "$DEBROOT/usr/bin" \
    "$DEBROOT/usr/share/applications" \
    "$DEBROOT/usr/share/icons/hicolor/1024x1024/apps" \
    "$DEBROOT/usr/share/doc/deepvoice" \
    "$RPMTOP/BUILD" "$RPMTOP/RPMS" "$RPMTOP/SOURCES" "$RPMTOP/SPECS" "$RPMTOP/SRPMS"

cargo build --release
BIN="$ROOT/target/release/deepvoice"
test -x "$BIN"

# Shared files for both package formats.
install -Dm755 "$BIN" "$DEBROOT/usr/bin/deepvoice"
install -Dm644 assets/AppIcon.png "$DEBROOT/usr/share/icons/hicolor/1024x1024/apps/deepvoice.png"
for size in 16 24 32 48 64 128 256 512; do
    install -Dm644 "assets/AppIcon-${size}.png" \
        "$DEBROOT/usr/share/icons/hicolor/${size}x${size}/apps/deepvoice.png"
done
sed -e 's|@BIN@|/usr/bin/deepvoice|g' -e 's|@ICON@|deepvoice|g' \
    packaging/linux/deepvoice.desktop > "$STAGE/deepvoice.desktop"
install -Dm644 "$STAGE/deepvoice.desktop" "$DEBROOT/usr/share/applications/deepvoice.desktop"
install -Dm644 README.md "$DEBROOT/usr/share/doc/deepvoice/README.md"
install -Dm644 LICENSE "$DEBROOT/usr/share/doc/deepvoice/LICENSE"

# ---- Debian / Ubuntu ----
DEB_DEPENDS="libc6, libgcc-s1, libstdc++6, libx11-6, libxcb1, libasound2t64 | libasound2, libgl1, libegl1, libwayland-client0, libwayland-egl1, libwayland-cursor0, libxkbcommon0, libxkbcommon-x11-0, libxcursor1, libxi6, libxrandr2, libxxf86vm1, libxfixes3, libxrender1, libxext6, libx11-xcb1, xdotool"
cat > "$DEBROOT/DEBIAN/control" <<EOF
Package: deepvoice
Version: ${VERSION}-${RELEASE}
Section: sound
Priority: optional
Architecture: ${DEB_ARCH}
Maintainer: DeepVoice contributors <deepvoice@localhost>
Installed-Size: $(du -sk "$DEBROOT" | cut -f1)
Depends: ${DEB_DEPENDS}
Recommends: gnome-shell-extension-appindicator
Description: Local Russian voice typing with GigaAM
 DeepVoice is a lightweight, local Russian voice keyboard for X11 and Wayland
 (GNOME/KDE through XDG desktop portals). Hold Ctrl+Alt+Space, speak, and
 release: recognized text is typed into the active window. Recognition runs on
 GigaAM via ONNX Runtime and never sends audio to the network. The model is
 downloaded on first use to ~/.deepvoice/models.
EOF
(cd "$DEBROOT" && find usr -type f -print0 | sort -z | xargs -0 md5sum > DEBIAN/md5sums)
DEB_FILE="$DIST/deepvoice_${VERSION}-${RELEASE}_${DEB_ARCH}.deb"
dpkg-deb --root-owner-group --build "$DEBROOT" "$DEB_FILE"
dpkg-deb --info "$DEB_FILE" >/dev/null

# ---- RPM (Fedora-like) ----
install -m644 "$BIN" "$RPMTOP/SOURCES/deepvoice"
install -m644 "$STAGE/deepvoice.desktop" "$RPMTOP/SOURCES/deepvoice.desktop"
install -m644 assets/AppIcon.png "$RPMTOP/SOURCES/deepvoice.png"
for size in 16 24 32 48 64 128 256 512; do
    install -m644 "assets/AppIcon-${size}.png" "$RPMTOP/SOURCES/deepvoice-${size}.png"
done
install -m644 README.md "$RPMTOP/SOURCES/README.md"
install -m644 LICENSE "$RPMTOP/SOURCES/LICENSE"
sed -e "s/@VERSION@/${VERSION}/g" -e "s/@RELEASE@/${RELEASE}/g" \
    packaging/linux/deepvoice.spec.in > "$RPMTOP/SPECS/deepvoice.spec"
rpmbuild -bb --define "_topdir $RPMTOP" --target "$RPM_ARCH" \
    "$RPMTOP/SPECS/deepvoice.spec" > "$STAGE/rpmbuild.log" 2>&1 || {
        tail -40 "$STAGE/rpmbuild.log" >&2
        exit 1
    }
RPM_BUILT="$(find "$RPMTOP/RPMS" -type f -name 'deepvoice-*.rpm' | sort | head -n 1)"
test -n "$RPM_BUILT"
RPM_FILE="$DIST/deepvoice-${VERSION}-${RELEASE}.${RPM_ARCH}.rpm"
install -m644 "$RPM_BUILT" "$RPM_FILE"
mkdir -p "$STAGE/rpmdb"
rpm --dbpath "$STAGE/rpmdb" -qp --qf '%{NAME} %{VERSION}-%{RELEASE} %{ARCH}\n' "$RPM_FILE" \
    | grep -q '^deepvoice '

(cd "$DIST" && sha256sum "$(basename "$DEB_FILE")" "$(basename "$RPM_FILE")" > SHA256SUMS)

echo "Built:"
ls -lh "$DEB_FILE" "$RPM_FILE"
echo "Checksums: $DIST/SHA256SUMS"
