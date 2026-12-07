// The question to the device owner on a Mac (src/owner.rs) is a small Objective-C part, mac/owner.m, linked into
// `preserve`. Nothing is compiled for another target.
//
// `PRESERVE_PACKAGE_RELEASE`, set by ci/package/package.sh for a Mac release, is the release this preserve is built as
// (src/site.rs): such a preserve never takes the development form. Empty or unset is the build from the checkout; a
// value in a build for another system ends the build.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=mac/owner.m");
    println!("cargo:rerun-if-env-changed=PRESERVE_PACKAGE_RELEASE");
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let release = var("PRESERVE_PACKAGE_RELEASE");
    assert!(
        release.is_empty() || var("CARGO_CFG_TARGET_OS") == "macos",
        "PRESERVE_PACKAGE_RELEASE is for a build for macOS: only there does preserve ask pledge"
    );
    assert!(!release.chars().any(char::is_control), "PRESERVE_PACKAGE_RELEASE is one line");
    println!("cargo:rustc-env=PACKAGE_RELEASE={release}");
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
