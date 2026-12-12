//! Embeds the icon, the manifest and the version information in the `.exe`.

fn main() {
    println!("cargo:rerun-if-changed=resources.rc");
    println!("cargo:rerun-if-changed=craftshots.manifest");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Without a resource compiler the app works just the same, only without its own icon.
        if let Err(e) = embed_resource::compile("resources.rc", embed_resource::NONE).manifest_optional() {
            println!("cargo:warning=The icon and the manifest were not embedded: {e:?}");
        }
    }
}
