//! Turns on `cfg(ui_full)`, which gates the extended components. They are always present in this
//! tree; the cfg stays so the component sources keep one shape.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(ui_full)");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-cfg=ui_full");
}
