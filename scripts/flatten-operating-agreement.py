#!/usr/bin/env python3
"""Rebuild tests/corpus/operating-agreement-flat.pdf from the form copy.

The documented steps are in tests/corpus/manifest.json: bake widgets and
annotations with PyMuPDF Document.bake(annots=True, widgets=True), then save
with garbage=3, deflate=True, and no_new_id=1. The last flag keeps the source
PDF ID, so repeated rebuilds produce the same bytes. Requires PyMuPDF 2.2.
"""
from pathlib import Path
import hashlib
import json
import os
import tempfile

try:
    import pymupdf
except ImportError as error:
    raise SystemExit("PyMuPDF is required: pip install pymupdf") from error

PYMUPDF_VERSION = "2.2"
ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "tests" / "corpus" / "operating-agreement.pdf"
TARGET = ROOT / "tests" / "corpus" / "operating-agreement-flat.pdf"
MANIFEST = ROOT / "tests" / "corpus" / "manifest.json"


def temporary_path(path: Path) -> Path:
    handle, name = tempfile.mkstemp(prefix=path.name + ".", suffix=".tmp", dir=path.parent)
    os.close(handle)
    temporary = Path(name)
    temporary.unlink()
    return temporary


def main() -> None:
    if pymupdf.__version__ != PYMUPDF_VERSION:
        raise SystemExit(
            f"PyMuPDF {PYMUPDF_VERSION} is required; found {pymupdf.__version__}."
        )
    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    entry = next((item for item in manifest if item["file"] == TARGET.name), None)
    if entry is None:
        raise SystemExit(f"{MANIFEST.relative_to(ROOT)} has no {TARGET.name} entry")

    document = pymupdf.open(SOURCE)
    document.bake(annots=True, widgets=True)
    temporary = temporary_path(TARGET)
    try:
        document.save(temporary, garbage=3, deflate=True, no_new_id=1)
    except BaseException:
        temporary.unlink(missing_ok=True)
        raise
    finally:
        document.close()

    try:
        rebuilt = pymupdf.open(temporary)
        try:
            pages = rebuilt.page_count
            form = rebuilt.is_form_pdf
            widgets = sum(1 for page in rebuilt for _ in (page.widgets() or []))
        finally:
            rebuilt.close()
        if form or widgets:
            raise SystemExit(f"Rebuild still has form fields: {widgets} widgets")

        data = temporary.read_bytes()
        sha = hashlib.sha256(data).hexdigest()
        entry["sha256"] = sha
        entry["bytes"] = len(data)
        entry["pages"] = pages
        entry["provenance"] = (
            "Flattened copy of operating-agreement.pdf made with PyMuPDF "
            f"{pymupdf.__version__} Document.bake(annots=True, widgets=True), then "
            "save(garbage=3, deflate=True, no_new_id=1): widgets baked into page "
            "content; no form widgets"
        )
        manifest_tmp = temporary_path(MANIFEST)
        manifest_tmp.write_text(
            json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
        )
        os.replace(temporary, TARGET)
        os.replace(manifest_tmp, MANIFEST)
    except BaseException:
        temporary.unlink(missing_ok=True)
        if "manifest_tmp" in locals():
            manifest_tmp.unlink(missing_ok=True)
        raise

    print(
        f"Wrote {TARGET.relative_to(ROOT)}: {pages} pages, no widgets, "
        f"{len(data)} bytes, sha256 {sha}"
    )


if __name__ == "__main__":
    main()
