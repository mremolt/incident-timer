#!/usr/bin/env bash
# Builds release binaries into dist/ for every target this machine can build.
# Linux: always. Windows: needs (Fedora) mingw64-gcc + rust-std-static-x86_64-pc-windows-gnu.
# macOS: build on a Mac (`cargo build --release`) or via the GitHub Actions workflow.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p dist

cargo test --quiet

echo "==> linux-x86_64"
cargo build --release --quiet
cp --remove-destination target/release/incident-timer dist/incident-timer-linux-x86_64

if command -v x86_64-w64-mingw32-gcc >/dev/null; then
  echo "==> windows-x86_64"
  CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
    cargo build --release --quiet --target x86_64-pc-windows-gnu
  cp --remove-destination target/x86_64-pc-windows-gnu/release/incident-timer.exe dist/incident-timer-windows-x86_64.exe
else
  echo "==> skipping windows (install mingw64-gcc rust-std-static-x86_64-pc-windows-gnu)"
fi

ls -lh dist/
