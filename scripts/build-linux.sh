#!/usr/bin/env bash
set -euo pipefail

# Build Watchkitty desktop on Linux (Debian/Ubuntu dependencies noted below).
# sudo apt install build-essential pkg-config libmpv-dev libfontconfig1-dev \
#   libfreetype6-dev libx11-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

cargo test --workspace --exclude watchkitty-jni
cargo build --release --bin watchkitty
mkdir -p "$REPO_ROOT/release-dist"
tar -czf "$REPO_ROOT/release-dist/watchkitty-linux-x86_64.tar.gz" \
  -C "$REPO_ROOT/target/release" watchkitty \
  -C "$REPO_ROOT" README.md
echo "Built Linux binary at: $REPO_ROOT/target/release/watchkitty"
echo "Packaged tarball at:   $REPO_ROOT/release-dist/watchkitty-linux-x86_64.tar.gz"
