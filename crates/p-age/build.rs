// `page --version` names the commit it was built from.
include!("../../ci/built_from.rs");

fn main() {
    println!("cargo:rustc-env=BUILT_FROM={}", built_from());
}
