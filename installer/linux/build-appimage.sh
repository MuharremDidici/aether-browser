#!/usr/bin/env bash
set -euo pipefail

# Packages the Linux `aether` CLI binary (`aether-cli`) into an AppDir / AppImage.
# Note: The desktop GUI binary (`aether-browser`) currently targets Windows x64; this
# script intentionally does not create a misleading `aether-browser -> aether` symlink.
# For offline builds, vendor crates with `cargo vendor --locked vendor` and set `CARGO_HOME`
# (and `CARGO_NET_OFFLINE=true`) before running this script.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DIST_DIR="${ROOT_DIR}/dist/linux"
APP_DIR="${DIST_DIR}/AetherCLI.AppDir"
ARCH="${ARCH:-$(uname -m)}"

rm -rf "${APP_DIR}"
mkdir -p \
  "${APP_DIR}/usr/bin" \
  "${APP_DIR}/usr/share/applications" \
  "${APP_DIR}/usr/share/icons/hicolor/512x512/apps" \
  "${APP_DIR}/usr/share/metainfo"

echo "[aether] Building release CLI binary (aether-cli)..."
cargo build --locked --manifest-path "${ROOT_DIR}/Cargo.toml" --release -p aether-cli
install -Dm755 "${ROOT_DIR}/target/release/aether" "${APP_DIR}/usr/bin/aether"

install -Dm644 "${ROOT_DIR}/assets/aether-icon.png" \
  "${APP_DIR}/usr/share/icons/hicolor/512x512/apps/org.aetherbrowser.Aether.png"
install -Dm644 "${ROOT_DIR}/assets/aether-icon.png" \
  "${APP_DIR}/org.aetherbrowser.Aether.png"
install -Dm644 "${ROOT_DIR}/installer/linux/aether-browser.desktop" \
  "${APP_DIR}/usr/share/applications/org.aetherbrowser.Aether.desktop"
install -Dm644 "${ROOT_DIR}/installer/linux/aether-browser.desktop" \
  "${APP_DIR}/org.aetherbrowser.Aether.desktop"
install -Dm644 "${ROOT_DIR}/installer/linux/org.aetherbrowser.Aether.metainfo.xml" \
  "${APP_DIR}/usr/share/metainfo/org.aetherbrowser.Aether.metainfo.xml"

cat > "${APP_DIR}/AppRun" << 'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="${HERE}/usr/bin:${PATH}"
exec "${HERE}/usr/bin/aether" "$@"
EOF
chmod +x "${APP_DIR}/AppRun"

if command -v appimagetool >/dev/null 2>&1; then
  OUT_IMAGE="${DIST_DIR}/AetherCLI-${ARCH}.AppImage"
  ARCH="${ARCH}" appimagetool "${APP_DIR}" "${OUT_IMAGE}"
  echo "[aether] Created AppImage: ${OUT_IMAGE}"
else
  echo "[aether] AppDir staged at ${APP_DIR} (install appimagetool to package .AppImage)"
fi
