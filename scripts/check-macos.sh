#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"
export BINDGEN_EXTRA_CLANG_ARGS="${BINDGEN_EXTRA_CLANG_ARGS:--include stddef.h}"
export PDFREE_OCR_DIR="${PDFREE_OCR_DIR:-$root/.tools/forms/ocr}"
if [[ -z "${LIBCLANG_PATH:-}" ]]; then
    if command -v xcode-select >/dev/null 2>&1; then
        developer=$(xcode-select -p)
        if [[ -f "$developer/Toolchains/XcodeDefault.xctoolchain/usr/lib/libclang.dylib" ]]; then
            export LIBCLANG_PATH="$developer/Toolchains/XcodeDefault.xctoolchain/usr/lib"
        elif [[ -f "$developer/usr/lib/libclang.dylib" ]]; then
            export LIBCLANG_PATH="$developer/usr/lib"
        fi
    fi
fi

bash scripts/test-ocr.sh
python3 scripts/check-module-wiring.py
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
