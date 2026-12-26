#!/usr/bin/env bash
# Install a private Tesseract with the pinned English and Spanish models and
# run the OCR tests. Supported on Linux x86_64/aarch64 and macOS x86_64/arm64.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
ocr_dir=${PDFREE_OCR_DIR:-"$root/.tools/ocr"}
# Symlinks need an absolute target even when the caller passes a relative
# PDFREE_OCR_DIR.
if [[ "$ocr_dir" != /* ]]; then
    ocr_dir="$PWD/$ocr_dir"
fi
lock="$root/assets/forms-tools.lock.json"
micromamba="$root/.tools/bin/micromamba"

hash_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    else
        shasum -a 256 "$1" | cut -d' ' -f1
    fi
}

# Linux CI uses the distribution's Tesseract. Keep the pinned model in the
# private directory so the detector uses the same English data on each host.
if [[ "$(uname -s)-$(uname -m)" == Linux-x86_64 ]] && command -v tesseract >/dev/null; then
    command -v python3 >/dev/null || { echo 'python3 is required.' >&2; exit 1; }
    command -v curl >/dev/null || { echo 'curl is required.' >&2; exit 1; }
    mkdir -p "$ocr_dir/tessdata/configs"
    model_rows_file=$(mktemp "$ocr_dir/tessdata/.models.XXXXXX")
    temporary=
    cleanup_ocr_temps() {
        if [[ -n "${model_rows_file:-}" ]]; then
            rm -f -- "$model_rows_file"
        fi
        if [[ -n "${temporary:-}" ]]; then
            rm -f -- "$temporary"
        fi
        return 0
    }
    trap cleanup_ocr_temps EXIT
    if ! python3 - "$lock" >"$model_rows_file" <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as source:
    lock = json.load(source)
for name, code in (("english", "eng"), ("spanish", "spa")):
    resource = lock[name]
    print(name.title(), code, resource["url"], resource["sha256"].lower(), sep="\t")
PY
    then
        echo 'Could not read the pinned OCR model lock.' >&2
        exit 1
    fi
    model_count=0
    while IFS=$'\t' read -r model_name model_code model_url model_sha; do
        [[ "$model_url" == https://* && "$model_sha" =~ ^[0-9a-f]{64}$ ]] || exit 1
        model="$ocr_dir/tessdata/$model_code.traineddata"
        if [[ -e "$model" && ! -f "$model" ]]; then
            echo "$model_name model destination is not a regular file: $model" >&2
            exit 1
        fi
        have=
        if [[ -f "$model" ]]; then
            have=$(hash_file "$model")
        fi
        if [[ "$have" != "$model_sha" ]]; then
            temporary=$(mktemp "$ocr_dir/tessdata/.$model_code.XXXXXX")
            curl --fail --location --silent --show-error --proto '=https' --tlsv1.2 "$model_url" -o "$temporary"
            [[ $(hash_file "$temporary") == "$model_sha" ]] || { echo "$model_name model checksum mismatch." >&2; exit 1; }
            mv -f -- "$temporary" "$model"
            temporary=
            [[ -f "$model" ]] || { echo "$model_name model destination is not a regular file: $model" >&2; exit 1; }
        fi
        model_count=$((model_count + 1))
    done < "$model_rows_file"
    if [[ "$model_count" -ne 2 ]]; then
        echo "Expected two OCR models, found $model_count." >&2
        exit 1
    fi
    rm -f -- "$model_rows_file"
    model_rows_file=

    printf 'tessedit_create_tsv 1\n' > "$ocr_dir/tessdata/configs/tsv"
    worker=$(command -v tesseract)
    ln -sfn "$worker" "$ocr_dir/tesseract"
    "$worker" --version
    echo "OCR worker: $worker"
    cd "$root"
    PDFREE_OCR_DIR="$ocr_dir" cargo test -p pdf-engine --test detection --test detection_quality -- --test-threads=1
    exit
fi

if [[ ! -x "$ocr_dir/env/bin/tesseract" ]]; then
    command -v curl >/dev/null || { echo 'curl is required.' >&2; exit 1; }
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64) platform=linux-64 ;;
        Linux-aarch64 | Linux-arm64) platform=linux-aarch64 ;;
        Darwin-x86_64) platform=osx-64 ;;
        Darwin-arm64) platform=osx-arm64 ;;
        *)
            echo "Unsupported platform: $(uname -s) $(uname -m)" >&2
            exit 1
            ;;
    esac
    case "$platform" in
        linux-64) micromamba_sha=9a97976244929bbae28fb1fae504e74a3e7e6d1932870e3a03321f01b7fbd07b ;;
        linux-aarch64) micromamba_sha=890bc4906e6ab17f1b393f0da21547f75e000078e573a156316ec925b92a4a4c ;;
        osx-64) micromamba_sha=17b20c4271d65c030a5c86788f5ca86eb575187209f626edabdb8c6a875c6838 ;;
        osx-arm64) micromamba_sha=acef4eaab19ec2174ad5a449e5aad981ca326270db819502ff096a92fc31caa6 ;;
        *) echo "Unsupported micromamba platform: $platform" >&2; exit 1 ;;
    esac
    mkdir -p "$root/.tools/bin"
    archive="$root/.tools/micromamba-$platform-2.10.0.tar.bz2"
    if [[ ! -f "$archive" ]] || [[ $(hash_file "$archive") != "$micromamba_sha" ]]; then
        echo "Downloading micromamba 2.10.0..."
        download="$archive.tmp.$$"
        # The micro.mamba.pm version URL follows the latest rebuild of 2.10.0.
        # Pin the GitHub 2.10.0-0 archive that matches the checksums above.
        curl -LfsS "https://github.com/mamba-org/micromamba-releases/releases/download/2.10.0-0/micromamba-$platform.tar.bz2" -o "$download"
        if [[ $(hash_file "$download") != "$micromamba_sha" ]]; then
            echo "Micromamba checksum mismatch: $download" >&2
            rm -f "$download"
            exit 1
        fi
        mv -f "$download" "$archive"
    fi
    # Reinstall from the verified pinned archive. Never trust or execute a
    # previously installed binary that may have come from the old latest URL.
    rm -f "$micromamba"
    tar -xj -C "$root/.tools" -f "$archive" bin/micromamba
    [[ "$("$micromamba" --version)" == "2.10.0" ]] || {
        echo "Unexpected micromamba version." >&2
        exit 1
    }
    echo "Installing Tesseract 5.5.0 into $ocr_dir..."
    MAMBA_ROOT_PREFIX="$root/.tools/mamba" "$micromamba" create -y \
        -p "$ocr_dir/env" -c conda-forge tesseract=5.5.0 >/dev/null
fi

mkdir -p "$ocr_dir/tessdata"
if [[ -L "$ocr_dir/tesseract" || ! -e "$ocr_dir/tesseract" ]]; then
    ln -sfn "$ocr_dir/env/bin/tesseract" "$ocr_dir/tesseract"
fi
# Whatever worker the suite executes must be the pinned release. A
# pre-existing regular file is kept by the symlink step above, so check
# the resolved worker rather than the env binary it may not point to.
worker_version=$("$ocr_dir/tesseract" --version 2>/dev/null | head -n 1 || true)
case "$worker_version" in
    "tesseract 5.5.0"*) ;;
    *)
        echo "The OCR worker is '$worker_version', expected Tesseract 5.5.0." >&2
        echo "Remove $ocr_dir/tesseract or set PDFREE_OCR_DIR to a clean directory." >&2
        exit 1
        ;;
esac
if [[ -L "$ocr_dir/tessdata/configs" ]]; then
    ln -sfn "$ocr_dir/env/share/tessdata/configs" "$ocr_dir/tessdata/configs"
elif [[ ! -d "$ocr_dir/tessdata/configs" ]]; then
    ln -s "$ocr_dir/env/share/tessdata/configs" "$ocr_dir/tessdata/configs"
fi

command -v python3 >/dev/null || { echo 'python3 is required.' >&2; exit 1; }
if ! model_rows=$(python3 - "$lock" <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as source:
    lock = json.load(source)
for key, code in (("english", "eng"), ("spanish", "spa")):
    resource = lock[key]
    print(key.title(), code, resource["url"], resource["sha256"].lower(), sep="\t")
PY
); then
    echo 'Could not read the pinned OCR model lock.' >&2
    exit 1
fi
tsv_sha=$(python3 - "$lock" <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as source:
    print(json.load(source)["runtime_files"]["tessdata/configs/tsv"].lower())
PY
)
if [[ ! "$tsv_sha" =~ ^[0-9a-f]{64}$ ]]; then
    echo "The OCR resource lock is invalid." >&2
    exit 1
fi
temporary=
cleanup_ocr_temp() {
    if [[ -n "$temporary" ]]; then
        rm -f -- "$temporary"
    fi
    return 0
}
trap cleanup_ocr_temp EXIT
model_count=0
while IFS=$'\t' read -r model_name model_code model_url model_sha; do
    if [[ ! "$model_url" =~ ^https:// ]] || [[ ! "$model_sha" =~ ^[0-9a-f]{64}$ ]] || [[ ! "$model_code" =~ ^(eng|spa)$ ]]; then
        echo "The $model_name OCR resource lock is invalid." >&2
        exit 1
    fi
    model="$ocr_dir/tessdata/$model_code.traineddata"
    if [[ -e "$model" && ! -f "$model" ]]; then
        echo "$model_name model destination is not a regular file: $model" >&2
        exit 1
    fi
    have=
    if [[ -f "$model" ]]; then
        have=$(hash_file "$model")
    fi
    if [[ "$have" != "$model_sha" ]]; then
        echo "Downloading the pinned $model_name OCR model..."
        command -v curl >/dev/null || { echo 'curl is required.' >&2; exit 1; }
        temporary=$(mktemp "$ocr_dir/tessdata/.$model_code.XXXXXX")
        curl --fail --location --silent --show-error --proto '=https' --tlsv1.2 "$model_url" -o "$temporary"
        if [[ "$(hash_file "$temporary")" != "$model_sha" ]]; then
            echo "$model_name model checksum mismatch: $temporary" >&2
            exit 1
        fi
        mv -f -- "$temporary" "$model"
        temporary=
        if [[ ! -f "$model" ]]; then
            echo "$model_name model destination is not a regular file: $model" >&2
            exit 1
        fi
    fi
    model_count=$((model_count + 1))
done <<< "$model_rows"
if [[ "$model_count" -ne 2 ]]; then
    echo "Expected two OCR models, found $model_count." >&2
    exit 1
fi
if [[ ! -f "$ocr_dir/tessdata/configs/tsv" ]]; then
    echo "Missing the tsv config in $ocr_dir/tessdata/configs." >&2
    exit 1
fi
if [[ "$(hash_file "$ocr_dir/tessdata/configs/tsv")" != "$tsv_sha" ]]; then
    echo "tsv config checksum mismatch: $ocr_dir/tessdata/configs/tsv" >&2
    exit 1
fi

"$ocr_dir/tesseract" --version
echo "OCR worker: $ocr_dir/tesseract"
cd "$root"
PDFREE_OCR_DIR="$ocr_dir" cargo test -p pdf-engine --test detection --test detection_quality -- --test-threads=1
