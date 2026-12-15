#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
ocr_dir=${PDFREE_OCR_DIR:-"$root/.tools/forms/ocr"}
if [[ "$ocr_dir" != /* ]]; then
    ocr_dir="$PWD/$ocr_dir"
fi

if [[ "$(uname -s)-$(uname -m)" != "Linux-x86_64" ]]; then
    echo "This OCR test helper supports Linux x86_64." >&2
    exit 1
fi
if ! command -v tesseract >/dev/null 2>&1; then
    echo "Install the distribution's tesseract-ocr package first." >&2
    exit 1
fi
if ! command -v curl >/dev/null 2>&1; then
    echo "curl is required to download the pinned English OCR model." >&2
    exit 1
fi
if ! command -v python3 >/dev/null 2>&1; then
    echo "python3 is required to read the resource lock." >&2
    exit 1
fi

lock="$root/assets/forms-tools.lock.json"
read -r model_url expected_sha < <(python3 - "$lock" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as lock_file:
    lock = json.load(lock_file)
resource = lock["english"]
print(resource["url"], resource["sha256"].lower())
PY
)
if [[ ! "$model_url" =~ ^https:// ]] || [[ ! "$expected_sha" =~ ^[0-9a-f]{64}$ ]]; then
    echo "The English OCR resource lock is invalid." >&2
    exit 1
fi

tessdata="$ocr_dir/tessdata"
mkdir -p "$tessdata"
model="$tessdata/eng.traineddata"
temporary=$(mktemp "$tessdata/.eng.traineddata.XXXXXX")
trap 'rm -f -- "$temporary"' EXIT

model_is_valid=false
if [[ -f "$model" ]] && [[ "$(sha256sum "$model" | cut -d' ' -f1)" == "$expected_sha" ]]; then
    model_is_valid=true
fi
if [[ "$model_is_valid" != true ]]; then
    curl --fail --location --silent --show-error --proto '=https' --tlsv1.2 \
        "$model_url" -o "$temporary"
    actual_sha=$(sha256sum "$temporary" | cut -d' ' -f1)
    if [[ "$actual_sha" != "$expected_sha" ]]; then
        echo "The downloaded English OCR model failed its SHA-256 check." >&2
        exit 1
    fi
    mv -f -- "$temporary" "$model"
fi

# The custom tessdata directory hides system configs, so provide the TSV
# config requested by the detector alongside the pinned language model.
mkdir -p "$tessdata/configs"
printf 'tessedit_create_tsv 1\n' > "$tessdata/configs/tsv"

echo "Using $(tesseract --version | head -n 1) with the pinned English model."
PDFREE_OCR_DIR="$ocr_dir" cargo test -p pdf-engine --test detection \
    scanned_form_detection_uses_offline_ocr -- --exact
