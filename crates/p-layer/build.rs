// `rust-embed` bakes `assets/` into the binary but cargo does not watch the folder for it.
fn main() {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=build.rs");
}
