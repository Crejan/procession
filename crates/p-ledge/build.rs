// `pledge --version` names the commit it was built from and, if it was built as one, the release's tag.
include!("../../ci/built_from.rs");

/// `PLEDGE_RELEASE`, set by ci/package/package.sh; empty when this is no release. A tag a site bundle could not name
/// (`doc/approval-formats.md`, section 10, `release.tag`) ends the build.
fn release() -> String {
    println!("cargo:rerun-if-env-changed=PLEDGE_RELEASE");
    let tag = std::env::var("PLEDGE_RELEASE").unwrap_or_default();
    let fits = tag.is_empty()
        || (tag.len() <= 64
            && tag.starts_with(|c: char| c.is_ascii_alphanumeric())
            && tag.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')));
    assert!(fits, "PLEDGE_RELEASE is not a release's tag: [A-Za-z0-9][A-Za-z0-9._-]{{0,63}}");
    tag
}

fn main() {
    println!("cargo:rustc-env=BUILT_FROM={}", built_from());
    println!("cargo:rustc-env=RELEASE_TAG={}", release());
}
