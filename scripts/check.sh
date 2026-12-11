#!/usr/bin/env bash
# Quality gate: formatting, lints (warnings are errors), tests, dependency checks.
# Fix formatting/lints mechanically first: `cargo fmt && cargo clippy --fix --all-targets`.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "==> fmt";    cargo fmt --check
echo "==> clippy"; cargo clippy --all-targets --quiet -- -D warnings
# clippy only sees the host's cfg; also lint the Windows-only code paths.
if [[ -d "$(rustc --print sysroot)/lib/rustlib/x86_64-pc-windows-gnu" ]]; then
  echo "==> clippy (windows)"
  cargo clippy --all-targets --quiet --target x86_64-pc-windows-gnu -- -D warnings
fi
echo "==> test";   cargo test --quiet
if [[ ${SKIP_WINE:-} != 1 ]] && command -v wine >/dev/null && command -v x86_64-w64-mingw32-gcc >/dev/null; then
  echo "==> wine e2e (SKIP_WINE=1 to skip)"; scripts/wine-e2e.sh
else
  echo "==> skipping wine e2e (needs wine + mingw64-gcc; or SKIP_WINE=1 set)"
fi
if cargo deny --version >/dev/null 2>&1; then
  echo "==> deny"; cargo deny --log-level error check
else
  echo "==> skipping cargo deny (not installed; Fedora: dnf install cargo-deny)"
fi
