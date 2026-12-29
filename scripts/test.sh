#!/usr/bin/env bash
set -euo pipefail

# Runs Trimdeck's local verification checks, mirroring GitHub Actions CI.
#
# Usage:
#   ./scripts/test.sh

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

cd "$PROJECT_DIR"

echo "==> Checking shell script syntax (bash -n)..."
bash -n scripts/*.sh

echo "==> Checking formatting (cargo fmt, non-blocking)..."
if command -v rustup >/dev/null 2>&1 && rustup component list --installed | grep -q "^rustfmt"; then
    if ! cargo fmt --all -- --check; then
        echo "[warn] Formatting issues found. Run 'cargo fmt --all' to format."
    fi
elif cargo fmt --version >/dev/null 2>&1; then
    if ! cargo fmt --all -- --check; then
        echo "[warn] Formatting issues found. Run 'cargo fmt --all' to format."
    fi
else
    echo "[skip] rustfmt not installed (run: rustup component add rustfmt)"
fi

echo "==> Running Clippy..."
cargo clippy --all-targets --locked

echo "==> Running tests..."
cargo test --locked

echo "==> All checks passed."
