//! Mirrors oxyn-gpui's `cfg(oxyn_pro)`: on when the Oxyn Pro sources are overlaid on
//! vendor/oxyn (its root then holds the `.oxyn-pro` marker). The app uses Pro components behind
//! this cfg and falls back to the free set without it.
//!
//! On Windows it also embeds the Prime Agent butterfly as icon resource 1, which GPUI loads for
//! the window and taskbar and Explorer shows for the exe.

use std::path::Path;

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let marker = Path::new(&dir).join("vendor/oxyn/.oxyn-pro");
    println!("cargo::rustc-check-cfg=cfg(oxyn_pro)");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=OXYN_PRO_MODE");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_icon();
    }
    if marker.exists() {
        println!("cargo::rerun-if-changed={}", marker.display());
        println!("cargo::rustc-cfg=oxyn_pro");
    }
}

#[cfg(windows)]
fn embed_icon() {
    println!("cargo::rerun-if-changed=assets/brand/prime-agent.rc");
    println!("cargo::rerun-if-changed=assets/brand/prime-agent.ico");
    embed_resource::compile("assets/brand/prime-agent.rc", embed_resource::ParamsIncludeDirs(["assets/brand"]))
        .manifest_optional()
        .unwrap();
}

#[cfg(not(windows))]
fn embed_icon() {}
