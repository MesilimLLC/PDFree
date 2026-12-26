#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
metadata=$(cargo metadata --manifest-path "$root/Cargo.toml" --no-deps --format-version 1)
version=$(python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "pdfree"))' <<< "$metadata")
target_dir=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])' <<< "$metadata")
export BINDGEN_EXTRA_CLANG_ARGS="${BINDGEN_EXTRA_CLANG_ARGS:--include stddef.h}"
if [[ -z "${LIBCLANG_PATH:-}" ]] && command -v xcode-select >/dev/null 2>&1; then
    developer=$(xcode-select -p)
    if [[ -f "$developer/Toolchains/XcodeDefault.xctoolchain/usr/lib/libclang.dylib" ]]; then
        export LIBCLANG_PATH="$developer/Toolchains/XcodeDefault.xctoolchain/usr/lib"
    elif [[ -f "$developer/usr/lib/libclang.dylib" ]]; then
        export LIBCLANG_PATH="$developer/usr/lib"
    fi
fi

cargo build --manifest-path "$root/Cargo.toml" --locked --release -p pdfree -p pdfree-cli

arch=$(uname -m)
case "$arch" in
    arm64|aarch64) arch=arm64 ;;
    x86_64) arch=x86_64 ;;
    *)
        echo "Unsupported macOS architecture: $arch" >&2
        exit 1
        ;;
esac

app="$root/dist/PDFree.app"
rm -rf -- "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 0755 "$target_dir/release/pdfree" "$app/Contents/MacOS/pdfree"
install -m 0755 "$target_dir/release/pdfree-cli" "$app/Contents/MacOS/pdfree-cli"
install -m 0644 "$root/assets/pdfree-logo.svg" "$app/Contents/Resources/pdfree-logo.svg"
install -m 0644 "$root/LICENSE" "$app/Contents/Resources/LICENSE"
install -m 0644 "$root/THIRD_PARTY_NOTICES.md" "$app/Contents/Resources/THIRD_PARTY_NOTICES.md"
install -m 0644 "$root/assets/signatures/OFL.txt" "$app/Contents/Resources/Caveat-OFL.txt"
mkdir -p "$app/Contents/Resources/signature-fonts"
for license in "$root"/assets/signatures/OFL-*.txt; do
    install -m 0644 "$license" "$app/Contents/Resources/signature-fonts/$(basename "$license")"
done
for document in docs/agent assets/agent; do
    while IFS= read -r file; do
        destination="$app/Contents/Resources/$file"
        mkdir -p "$(dirname "$destination")"
        install -m 0644 "$root/$file" "$destination"
    done < <(cd "$root" && find "$document" -type f)
done

# Bundle a local OCR worker when the checkout already prepared one. The app
# still falls back to `tesseract` on PATH.
ocr_dir=${PDFREE_OCR_DIR:-"$root/.tools/forms/ocr"}
if [[ -x "$ocr_dir/tesseract" && -f "$ocr_dir/tessdata/eng.traineddata" && -f "$ocr_dir/tessdata/spa.traineddata" ]]; then
    mkdir -p "$app/Contents/MacOS/ocr/tessdata" "$app/Contents/MacOS/lib"
    cp -L "$ocr_dir/tesseract" "$app/Contents/MacOS/ocr/tesseract"
    chmod 0755 "$app/Contents/MacOS/ocr/tesseract"
    cp "$ocr_dir/tessdata/eng.traineddata" "$app/Contents/MacOS/ocr/tessdata/eng.traineddata"
    cp "$ocr_dir/tessdata/spa.traineddata" "$app/Contents/MacOS/ocr/tessdata/spa.traineddata"
    if [[ -d "$ocr_dir/tessdata/configs" ]]; then
        # configs is often an absolute symlink into the checkout; copy the files.
        cp -RL "$ocr_dir/tessdata/configs" "$app/Contents/MacOS/ocr/tessdata/configs"
    fi
    python3 - "$ocr_dir/tesseract" "$app/Contents/MacOS/lib" <<'PY'
import os, shutil, subprocess, sys
from pathlib import Path

worker = Path(sys.argv[1]).resolve()
dest = Path(sys.argv[2])
search = [worker.parent, worker.parent.parent / "lib", worker.parent / "lib"]
seen = set()
queue = [worker]
while queue:
    current = queue.pop()
    resolved = current.resolve()
    if resolved in seen or not resolved.exists():
        continue
    seen.add(resolved)
    listing = subprocess.check_output(["otool", "-L", str(resolved)], text=True)
    for line in listing.splitlines()[1:]:
        dep = line.strip().split(" ", 1)[0]
        if dep.startswith("/usr/lib/") or dep.startswith("/System/"):
            continue
        name = os.path.basename(dep)
        found = None
        if dep.startswith("/"):
            candidate = Path(dep)
            if candidate.exists():
                found = candidate
        else:
            for base in [resolved.parent, *search]:
                candidate = base / name
                if candidate.exists():
                    found = candidate
                    break
        if found is None:
            raise SystemExit(f"Missing OCR library {dep} needed by {resolved}")
        target = dest / name
        if not target.exists():
            shutil.copy2(found.resolve(), target)
        queue.append(found)
PY
    "$app/Contents/MacOS/ocr/tesseract" --version >/dev/null
    test -f "$app/Contents/MacOS/ocr/tessdata/configs/tsv"
    test ! -L "$app/Contents/MacOS/ocr/tessdata/configs"
fi

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>PDFree</string>
    <key>CFBundleExecutable</key>
    <string>pdfree</string>
    <key>CFBundleIdentifier</key>
    <string>com.mesilim.pdfree</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>PDFree</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${version}</string>
    <key>CFBundleVersion</key>
    <string>${version}</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key>
            <string>PDF Document</string>
            <key>CFBundleTypeRole</key>
            <string>Viewer</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>com.adobe.pdf</string>
            </array>
        </dict>
    </array>
</dict>
</plist>
EOF

mkdir -p "$root/dist"
zip_name="PDFree-${version}-macos-${arch}.zip"
rm -f -- "$root/dist/$zip_name"
(cd "$root/dist" && ditto -c -k --keepParent PDFree.app "$zip_name")
echo "Created $root/dist/$zip_name"
