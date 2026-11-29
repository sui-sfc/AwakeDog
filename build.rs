use std::env;

fn main() {
    println!("cargo:rerun-if-changed=awakedog.rc");
    println!("cargo:rerun-if-changed=awakedog.manifest");
    println!("cargo:rerun-if-changed=assets/awakedog.ico");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        // Manifest is embedded via awakedog.rc (RT_MANIFEST id 1); disable linker default manifest to avoid duplicates.
        println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
    }

    embed_resource::compile("awakedog.rc", embed_resource::NONE)
        .manifest_required()
        .expect("failed to compile Windows resource file awakedog.rc");
}
