//! Which pledge this is: the version, the release it was built as, the commit (`build.rs`).

/// The crate's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The commit it was built from, with `-dirty` where files differed from it; `unknown` without one.
pub const COMMIT: &str = env!("BUILT_FROM");

/// The release's tag, if it was built as one.
#[must_use]
pub fn release() -> Option<&'static str> {
    Some(env!("RELEASE_TAG")).filter(|tag| !tag.is_empty())
}

/// `0.0.0 (release release-1, built from 0123456789ab)`, or `(no release, built from ...)`.
#[must_use]
pub fn words(version: &str, release: Option<&str>, commit: &str) -> String {
    let release = release.map_or_else(|| "no release".to_owned(), |tag| format!("release {tag}"));
    format!("{version} ({release}, built from {commit})")
}
