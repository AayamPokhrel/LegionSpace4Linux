#!/usr/bin/env bash
# ==============================================================================
# Build standalone universal source tarball, universal binary tarball, and
# Arch Linux (.pkg.tar.zst) package into dist/
# ==============================================================================
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST_DIR="${REPO_DIR}/dist"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "${REPO_DIR}/legion-cli/Cargo.toml" | head -n1)"
ARCH="$(uname -m)"
PKGNAME="legionspace"

DO_UNIVERSAL=true
DO_ARCH=true

for arg in "$@"; do
    case "$arg" in
        --universal-only) DO_ARCH=false ;;
        --arch-only)      DO_UNIVERSAL=false ;;
        -h|--help)
            echo "Usage: $0 [--universal-only | --arch-only]"
            exit 0
            ;;
        *)
            echo "Unknown option: $arg" >&2
            exit 1
            ;;
    esac
done

mkdir -p "${DIST_DIR}"
STAGE="$(mktemp -d)"
trap 'rm -rf "${STAGE}"' EXIT

cd "${REPO_DIR}"

echo "==> Building LegionSpace4Linux v${VERSION} (${ARCH})..."
SRC_ARCHIVE="${DIST_DIR}/${PKGNAME}-${VERSION}-src.tar.gz"
BIN_ARCHIVE="${DIST_DIR}/${PKGNAME}-${VERSION}-linux-${ARCH}.tar.gz"

# 1. Always build standalone source tarball (zero Nix/git/target/codegraph bloat)
echo "==> Creating standalone source tarball: ${SRC_ARCHIVE}"
SRC_STAGE="${STAGE}/${PKGNAME}-${VERSION}"
mkdir -p "${SRC_STAGE}"
tar \
    --exclude='./.git' \
    --exclude='./.codegraph' \
    --exclude='./target' \
    --exclude='./legion-cli/target' \
    --exclude='./legion-gui/target' \
    --exclude='./dist' \
    --exclude='./pkg' \
    --exclude='./src' \
    --exclude='./*.pkg.tar.*' \
    --exclude='./*.tar.gz' \
    --exclude='*.exe' \
    --exclude='./extracted' \
    --exclude='__pycache__' \
    --exclude='*.pyc' \
    --exclude='*.log' \
    --exclude='*.bak' \
    -cf - . | tar -xf - -C "${SRC_STAGE}"
tar -czf "${SRC_ARCHIVE}" -C "${STAGE}" "${PKGNAME}-${VERSION}"

# 2. Universal prebuilt Linux binary tarball
if [ "$DO_UNIVERSAL" = true ]; then
    echo "==> Compiling release binaries..."
    cargo build --release --locked

    echo "==> Creating universal Linux binary bundle: ${BIN_ARCHIVE}"
    BIN_STAGE="${STAGE}/${PKGNAME}-${VERSION}-linux-${ARCH}"
    mkdir -p "${BIN_STAGE}/bin" "${BIN_STAGE}/data" "${BIN_STAGE}/desktop"

    install -m 755 target/release/legion-cli "${BIN_STAGE}/bin/legion-cli"
    install -m 755 target/release/legionctl "${BIN_STAGE}/bin/legionctl"
    install -m 755 target/release/legionspace "${BIN_STAGE}/bin/legionspace"
    ln -sf legionspace "${BIN_STAGE}/bin/legion-gui"
    install -m 755 target/release/legiond "${BIN_STAGE}/bin/legiond"

    cp -a data/. "${BIN_STAGE}/data/"
    cp -a desktop/. "${BIN_STAGE}/desktop/"
    install -m 755 install.sh "${BIN_STAGE}/install.sh"
    install -m 755 uninstall.sh "${BIN_STAGE}/uninstall.sh"
    cp README.md "${BIN_STAGE}/README.md"

    tar -czf "${BIN_ARCHIVE}" -C "${STAGE}" "${PKGNAME}-${VERSION}-linux-${ARCH}"
fi

# 3. Arch Linux package (.pkg.tar.zst) via makepkg
if [ "$DO_ARCH" = true ]; then
    if ! command -v makepkg &>/dev/null; then
        echo "Error: makepkg not found; skipping Arch package build." >&2
        exit 1
    fi
    echo "==> Building Arch Linux package via makepkg..."
    ARCH_STAGE="${STAGE}/archbuild"
    mkdir -p "${ARCH_STAGE}"
    cp packaging/arch/PKGBUILD packaging/arch/legionspace.install "${ARCH_STAGE}/"
    cp "${SRC_ARCHIVE}" "${ARCH_STAGE}/"

    # Populate exact sha256sum of the standalone source tarball in the staged PKGBUILD
    SRC_SHA="$(sha256sum "${ARCH_STAGE}/${PKGNAME}-${VERSION}-src.tar.gz" | awk '{print $1}')"
    sed -i "s|sha256sums=('SKIP')|sha256sums=('${SRC_SHA}')|" "${ARCH_STAGE}/PKGBUILD"

    (
        cd "${ARCH_STAGE}"
        PKGDEST="${DIST_DIR}" makepkg -f --noconfirm
    )
fi

# 4. Generate SHA256SUMS
(
    cd "${DIST_DIR}"
    rm -f SHA256SUMS
    sha256sum ./*.tar.gz ./*.pkg.tar.* 2>/dev/null > SHA256SUMS || true
)

echo ""
echo "==> Packages generated in ${DIST_DIR}:"
ls -lh "${DIST_DIR}"
