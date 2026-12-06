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

/// `PLEDGE_PACKAGE_HOLDER_ID` and `PLEDGE_PACKAGE_DIALOG`, set by ci/package/package.sh for a Mac release: the key
/// holder's identifier and the dialog program's path that this pledge always uses (`src/package_form.rs`). Both or
/// neither; a value that is not what pledge takes from `config.json` for the same member, or a build for another
/// system than macOS, ends the build. Neither is the build from the checkout.
fn package_form() -> (String, String) {
    for name in ["PLEDGE_PACKAGE_HOLDER_ID", "PLEDGE_PACKAGE_DIALOG"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let holder = std::env::var("PLEDGE_PACKAGE_HOLDER_ID").unwrap_or_default();
    let dialog = std::env::var("PLEDGE_PACKAGE_DIALOG").unwrap_or_default();
    assert!(
        holder.is_empty() == dialog.is_empty(),
        "PLEDGE_PACKAGE_HOLDER_ID and PLEDGE_PACKAGE_DIALOG are both set or both empty"
    );
    if holder.is_empty() {
        return (holder, dialog);
    }
    assert!(
        std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos"),
        "PLEDGE_PACKAGE_HOLDER_ID is for a build for macOS: the Mac key holder is a Mac's"
    );
    assert!(
        holder.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')),
        "PLEDGE_PACKAGE_HOLDER_ID is not a code signing identifier: letters, digits, dots, hyphens"
    );
    assert!(
        dialog.starts_with('/') && !dialog.contains("/../") && !dialog.chars().any(char::is_control),
        "PLEDGE_PACKAGE_DIALOG is not an absolute path without `..`"
    );
    (holder, dialog)
}

fn main() {
    println!("cargo:rustc-env=BUILT_FROM={}", built_from());
    println!("cargo:rustc-env=RELEASE_TAG={}", release());
    let (holder, dialog) = package_form();
    println!("cargo:rustc-env=PACKAGE_HOLDER_ID={holder}");
    println!("cargo:rustc-env=PACKAGE_DIALOG={dialog}");
}
