fn main() {
    println!("cargo:rerun-if-changed=src/pkcs12_keys.c");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        cc::Build::new()
            .file("src/pkcs12_keys.c")
            .warnings(true)
            .compile("pdfree_pkcs12_keys");
    }
}
