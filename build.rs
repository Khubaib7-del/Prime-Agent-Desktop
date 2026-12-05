//! On Windows, embeds the Prime Agent butterfly as icon resource 1, which GPUI loads for
//! the window and taskbar and Explorer shows for the exe.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_icon();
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
