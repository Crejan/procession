// The question to the device owner on a Mac (src/owner.rs) is a small Objective-C part, mac/owner.m, linked into
// `preserve`. Nothing is compiled for another target.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=mac/owner.m");
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "macos" {
        return;
    }
    // A check of the Mac build on another system (`cargo check --target`) has no Objective-C compiler and links
    // nothing: the Rust is checked, the Objective-C is not, and a link from there fails on the missing symbols.
    if !var("HOST").contains("apple") {
        println!("cargo:warning=mac/owner.m is not compiled on this host: this build can be checked, not linked");
        return;
    }
    cc::Build::new().file("mac/owner.m").flag("-fobjc-arc").compile("preserve_owner");
}
