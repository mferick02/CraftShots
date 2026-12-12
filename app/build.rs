//! Incrusta en el `.exe` el icono, el manifiesto y la información de versión.

fn main() {
    println!("cargo:rerun-if-changed=recursos.rc");
    println!("cargo:rerun-if-changed=craftshots.manifest");
    println!("cargo:rerun-if-changed=iconos/icono.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Si falta el compilador de recursos, la app funciona igual pero sin icono propio.
        if let Err(e) = embed_resource::compile("recursos.rc", embed_resource::NONE).manifest_optional() {
            println!("cargo:warning=No se incrustaron el icono ni el manifiesto: {e:?}");
        }
    }
}
