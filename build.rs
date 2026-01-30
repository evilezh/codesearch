fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=codesearch.rc");
        println!("cargo:rerun-if-changed=codesearch_tray.ico");
        embed_resource::compile("codesearch.rc", embed_resource::NONE);
    }
}
