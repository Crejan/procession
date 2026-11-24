// `rust-embed` bakes `assets/` into the binary but cargo does not watch the folder for it. `player --version` names
// the commit it was built from.
include!("../../ci/built_from.rs");

fn main() {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-env=BUILT_FROM={}", built_from());
}
