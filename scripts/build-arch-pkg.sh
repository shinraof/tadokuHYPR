#!/usr/bin/env bash
set -euo pipefail

WORK_DIR="${WORK_DIR:-/work}"
BUILD_DIR="/build"
OUT_DIR="${WORK_DIR}/dist-arch"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "${WORK_DIR}/src-tauri/Cargo.toml" | head -n1)"
if [ -z "$VERSION" ]; then
  echo "ERROR: Could not determine version from ${WORK_DIR}/src-tauri/Cargo.toml" >&2
  exit 1
fi

echo "Building native Arch Linux package for tadoku-hypr v${VERSION}..."

pacman -Syu --noconfirm --needed \
  base-devel \
  git \
  curl \
  unzip \
  pkgconf \
  patchelf \
  rust \
  gtk3 \
  webkit2gtk-4.1 \
  libayatana-appindicator \
  librsvg \
  openssl \
  xz \
  xdg-utils \
  hicolor-icon-theme \
  gvfs

if ! command -v bun >/dev/null 2>&1; then
  curl -fsSL -o /tmp/bun.zip https://github.com/oven-sh/bun/releases/latest/download/bun-linux-x64.zip
  unzip -qo /tmp/bun.zip -d /tmp/bun-extract
  BUN_BIN="$(find /tmp/bun-extract -type f -name bun | head -n1)"
  test -n "$BUN_BIN"
  install -Dm755 "$BUN_BIN" /usr/local/bin/bun
  rm -rf /tmp/bun.zip /tmp/bun-extract
fi
bun --version
rustc --version
cargo --version

id -u builder >/dev/null 2>&1 || useradd -m -s /bin/bash builder

rm -rf "$BUILD_DIR"
mkdir -p "$BUILD_DIR"

sed "s/^pkgver=.*/pkgver=${VERSION} # x-release-please-version/" \
  "${WORK_DIR}/packaging/arch/PKGBUILD" > "${BUILD_DIR}/PKGBUILD"

git config --global --add safe.directory "$WORK_DIR"
git -C "$WORK_DIR" archive \
  --format=tar.gz \
  --prefix="tadokuHYPR-app-v${VERSION}/" \
  -o "${BUILD_DIR}/tadoku-hypr-${VERSION}.tar.gz" \
  HEAD

chown -R builder:builder "$BUILD_DIR"

su - builder -c "cd '${BUILD_DIR}' && makepkg -f --noconfirm"

mkdir -p "$OUT_DIR"
rm -f "${OUT_DIR}"/*.pkg.tar.zst
cp -v "${BUILD_DIR}"/*.pkg.tar.zst "$OUT_DIR/"
chmod 755 "$OUT_DIR"
chmod 644 "${OUT_DIR}"/*.pkg.tar.zst

for pkg in "${OUT_DIR}"/*.pkg.tar.zst; do
  echo "=== Package info: $pkg ==="
  pacman -Qip "$pkg"
  echo "=== Package files: $pkg ==="
  pacman -Qlp "$pkg"
done
