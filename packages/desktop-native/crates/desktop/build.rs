fn main() {
    println!("cargo:rerun-if-changed=assets/paseo-native.rc");
    println!("cargo:rerun-if-changed=assets/paseo-native.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_resource::compile("assets/paseo-native.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("failed to embed Windows application icon");
    }
}
