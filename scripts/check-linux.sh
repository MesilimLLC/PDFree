#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"
export BINDGEN_EXTRA_CLANG_ARGS="${BINDGEN_EXTRA_CLANG_ARGS:--include stddef.h}"
export PDFREE_OCR_DIR="${PDFREE_OCR_DIR:-$root/.tools/forms/ocr}"

bash scripts/test-ocr.sh
python3 scripts/check-module-wiring.py
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
