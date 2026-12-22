#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
distro=${1:-}
case "$distro" in
    ubuntu24.04|debian13) ;;
    *)
        echo "Usage: $0 ubuntu24.04|debian13" >&2
        exit 2
        ;;
esac

metadata=$(cargo metadata --manifest-path "$root/Cargo.toml" --no-deps --format-version 1)
version=$(python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "pdfree"))' <<< "$metadata")
target_dir=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])' <<< "$metadata")
export BINDGEN_EXTRA_CLANG_ARGS="${BINDGEN_EXTRA_CLANG_ARGS:--include stddef.h}"
cargo build --manifest-path "$root/Cargo.toml" --locked --release -p pdfree -p pdfree-cli

package_root=$(mktemp -d)
trap 'rm -rf -- "$package_root"' EXIT
install -D -m 0755 "$target_dir/release/pdfree" "$package_root/usr/bin/pdfree"
install -D -m 0755 "$target_dir/release/pdfree-cli" "$package_root/usr/bin/pdfree-cli"
install -D -m 0644 "$root/assets/pdfree.desktop" \
    "$package_root/usr/share/applications/pdfree.desktop"
install -D -m 0644 "$root/assets/pdfree-logo.svg" \
    "$package_root/usr/share/icons/hicolor/scalable/apps/pdfree.svg"
# Ship the project license, third-party notices, and the embedded Caveat font
# license alongside the binary so redistributed copies carry their notices.
install -D -m 0644 "$root/LICENSE" \
    "$package_root/usr/share/doc/pdfree/LICENSE"
install -D -m 0644 "$root/THIRD_PARTY_NOTICES.md" \
    "$package_root/usr/share/doc/pdfree/THIRD_PARTY_NOTICES.md"
install -D -m 0644 "$root/assets/signatures/OFL.txt" \
    "$package_root/usr/share/doc/pdfree/Caveat-OFL.txt"
for license in "$root"/assets/signatures/OFL-*.txt; do
    install -D -m 0644 "$license" \
        "$package_root/usr/share/doc/pdfree/signature-fonts/$(basename "$license")"
done

# The command reference and the agent guide link to each other, so keep their
# relative positions.
for document in docs/agent assets/agent; do
    (cd "$root" && find "$document" -type f -exec install -D -m 0644 \
        "{}" "$package_root/usr/share/doc/pdfree/{}" \;)
done

mkdir -p "$package_root/DEBIAN"
cat > "$package_root/DEBIAN/control" <<EOF
Package: pdfree
Version: ${version}-1~${distro}
Section: graphics
Priority: optional
Architecture: amd64
Maintainer: Mesilim LLC
Depends: libc6, libssl3t64 | libssl3, libfontconfig1, libfreetype6, libx11-6, libx11-xcb1, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-cursor0, libwayland-egl1, libegl1, libgl1, libxcursor1, libxi6, libxrandr2, libxext6, libxrender1, libxcb-render0, libxcb-shape0, libxcb-xfixes0, libdbus-1-3, xdg-utils, xdg-desktop-portal, cups-client, tesseract-ocr, tesseract-ocr-eng, tesseract-ocr-spa
Recommends: xdg-desktop-portal-gtk
Description: PDF reader, editor, forms and offline OCR
 PDFree is a desktop application for reading and editing PDF documents.
 It includes form tools and offline OCR, and integrates with the system PDF
 viewer menus, file dialogs, printer queue, and desktop settings. The
 pdfree-cli command offers the same operations to scripts and agents.
EOF

mkdir -p "$root/dist"
output="$root/dist/PDFree-${version}-linux-${distro}-x86_64.deb"
dpkg-deb --root-owner-group --build "$package_root" "$output"
dpkg-deb --info "$output"
echo "Created $output"
