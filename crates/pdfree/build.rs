fn main() {
    println!("cargo:rerun-if-changed=pdfree.rc");
    println!("cargo:rerun-if-changed=../../assets/pdfree.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for("pdfree.rc", ["pdfree"], embed_resource::NONE)
            .manifest_required()
            .expect("embed PDFree executable icon");
    }

    // Slint's element search API needs debug info in the generated tree. The
    // geometry test uses it; release builds do not ship that metadata.
    println!("cargo:rerun-if-env-changed=SLINT_EMIT_DEBUG_INFO");
    let mut config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    // Keep metadata in test builds too: `cargo test --release` uses the
    // release profile, but the element-search tests still need it.
    let debug_info = std::env::var_os("SLINT_EMIT_DEBUG_INFO").is_some()
        || std::env::var("PROFILE").as_deref() != Ok("release")
        || cfg!(test);
    if debug_info {
        config = config.with_debug_info(true);
    }
    slint_build::compile_with_config("ui/app.slint", config).expect("compile Slint UI");
}
