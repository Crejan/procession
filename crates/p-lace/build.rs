// `rust-embed` bakes `assets/` into the binary at compile time but cargo does not watch the folder for it: a file added or
// changed there (the vendored htmx, `app.js`) would otherwise leave an old binary.
fn main() {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=build.rs");
}
