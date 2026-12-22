fn main() {
    println!("cargo:rerun-if-changed=pdfree.rc");
    println!("cargo:rerun-if-changed=../../assets/pdfree.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for("pdfree.rc", ["pdfree"], embed_resource::NONE)
            .manifest_required()
            .expect("embed PDFree executable icon");
    }

    // Element IDs are kept in every profile. Slint's opt-in MCP server and the
    // element search used by the geometry tests both need them.
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent".into())
        .with_debug_info(true);
    slint_build::compile_with_config("ui/app.slint", config).expect("compile Slint UI");
}
