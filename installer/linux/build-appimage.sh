#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DIST_DIR="${ROOT_DIR}/dist/linux"
APP_DIR="${DIST_DIR}/AetherBrowser.AppDir"
ARCH="${ARCH:-$(uname -m)}"

rm -rf "${APP_DIR}"
mkdir -p \
  "${APP_DIR}/usr/bin" \
  "${APP_DIR}/usr/share/applications" \
  "${APP_DIR}/usr/share/metainfo"

echo "[aether] Building release CLI binary..."
cargo build --manifest-path "${ROOT_DIR}/Cargo.toml" --release -p aether-cli
install -Dm755 "${ROOT_DIR}/target/release/aether" "${APP_DIR}/usr/bin/aether"

if [[ -f "${ROOT_DIR}/target/release/aether-browser" ]]; then
  install -Dm755 "${ROOT_DIR}/target/release/aether-browser" "${APP_DIR}/usr/bin/aether-browser"
else
  ln -sf aether "${APP_DIR}/usr/bin/aether-browser"
fi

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
exec "${HERE}/usr/bin/aether-browser" "$@"
EOF
chmod +x "${APP_DIR}/AppRun"

if command -v appimagetool >/dev/null 2>&1; then
  OUT_IMAGE="${DIST_DIR}/AetherBrowser-${ARCH}.AppImage"
  ARCH="${ARCH}" appimagetool "${APP_DIR}" "${OUT_IMAGE}"
  echo "[aether] Created AppImage: ${OUT_IMAGE}"
else
  echo "[aether] AppDir staged at ${APP_DIR} (install appimagetool to package .AppImage)"
fi
