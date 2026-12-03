//! Mirrors oxyn-gpui's `cfg(oxyn_pro)`: on when the Oxyn Pro sources are overlaid on
//! vendor/oxyn (its root then holds the `.oxyn-pro` marker). The app uses Pro components behind
//! this cfg and falls back to the free set without it.

use std::path::Path;

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let marker = Path::new(&dir).join("vendor/oxyn/.oxyn-pro");
    println!("cargo::rustc-check-cfg=cfg(oxyn_pro)");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=OXYN_PRO_MODE");
    if marker.exists() {
        println!("cargo::rerun-if-changed={}", marker.display());
        println!("cargo::rustc-cfg=oxyn_pro");
    }
}
