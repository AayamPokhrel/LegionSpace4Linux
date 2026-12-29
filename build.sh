#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "${SCRIPT_DIR}"

echo "=========================================================="
echo " Building LegionSpace4Linux Workspace (Release Mode)"
echo "=========================================================="

./install.sh --check-deps
cargo build --release --locked

echo ""
echo "Build succeeded!"
echo "Binaries available at:"
echo "  - ${SCRIPT_DIR}/target/release/legion-cli"
echo "  - ${SCRIPT_DIR}/target/release/legionctl"
echo "  - ${SCRIPT_DIR}/target/release/legionspace"
echo "  - ${SCRIPT_DIR}/target/release/legiond"
echo "=========================================================="
