#!/usr/bin/env bash
# Quality gate: formatting, lints (warnings are errors), tests, dependency checks.
# Fix formatting/lints mechanically first: `cargo fmt && cargo clippy --fix --all-targets`.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "==> fmt";    cargo fmt --check
echo "==> clippy"; cargo clippy --all-targets --quiet -- -D warnings
echo "==> test";   cargo test --quiet
if cargo deny --version >/dev/null 2>&1; then
  echo "==> deny"; cargo deny --log-level error check
else
  echo "==> skipping cargo deny (not installed; Fedora: dnf install cargo-deny)"
fi
