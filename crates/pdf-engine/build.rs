//! Tie the detection cache to the detection source and OCR model lock.
//!
//! The cache path includes this fingerprint, so a detection-rule or model
//! change cannot reuse results from an older build. The cache format version
//! stays separate and changes only when the file layout changes.

use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
};

fn collect_rust(dir: &Path, files: &mut Vec<PathBuf>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut entries = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", dir.display()))
        .map(|entry| {
            entry
                .unwrap_or_else(|error| panic!("cannot read {dir:?}: {error}"))
                .path()
        })
        .collect::<Vec<_>>();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_rust(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src/pkcs12_keys.c");
    if matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("linux" | "macos")
    ) {
        let mut build = cc::Build::new();
        build.file("src/pkcs12_keys.c").warnings(true);
        // Vendored OpenSSL on macOS exposes headers through openssl-sys.
        if let Some(include) = std::env::var_os("DEP_OPENSSL_INCLUDE") {
            build.include(include);
        }
        build.compile("pdfree_pkcs12_keys");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace = root
        .parent()
        .and_then(Path::parent)
        .expect("pdf-engine must sit inside the workspace");
    let mut files = Vec::new();
    collect_rust(&root.join("src"), &mut files);
    collect_rust(&root.join("../viewer-core/src"), &mut files);
    files.extend([
        root.join("build.rs"),
        root.join("Cargo.toml"),
        workspace.join("Cargo.toml"),
        workspace.join("Cargo.lock"),
        workspace.join("assets/forms-tools.lock.json"),
        root.join("../viewer-core/Cargo.toml"),
    ]);
    files.sort();

    let mut hasher = DefaultHasher::new();
    for path in files {
        // Every file is hashed below. Cargo must rerun this script when any
        // of them changes, including the OCR resource lock.
        println!("cargo:rerun-if-changed={}", path.display());
        let bytes = fs::read(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        // The path keeps two files with the same bytes distinct.
        path.strip_prefix(workspace)
            .unwrap_or(&path)
            .hash(&mut hasher);
        bytes.hash(&mut hasher);
    }
    println!(
        "cargo:rustc-env=PDFREE_DETECTION_BUILD={:016x}",
        hasher.finish()
    );
}
