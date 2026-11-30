//! The example files in `contrib/` are read by the broker's own readers: a roll-out that renders the same shape
//! writes files the broker takes.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// A copy with a mode of its own: the readers refuse a file that group or others can write, which a checkout under
/// another umask may be.
fn copy(dir: &Path, name: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("contrib").join(name);
    let to = dir.join(name);
    std::fs::copy(&from, &to).unwrap();
    std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o644)).unwrap();
    to
}

#[test]
fn the_shipped_example_settings_are_read_by_page() {
    let dir = tempfile::tempdir().unwrap();
    let config = p_age::config::Config::read(&copy(dir.path(), "page.json")).expect("page.json is read");
    assert_eq!(config.state_dir, Path::new("/var/lib/page"));
    assert_eq!(config.administrators_group.as_deref(), Some("page-admins"));
    assert_eq!(config.log, Path::new(p_age::config::LOG_TO_STDERR), "the shipped broker logs to the journal");
    assert!(config.client_release.is_none(), "copied as it is, the example pins no release");
}

#[test]
fn the_shipped_example_site_file_and_directory_are_read_by_page() {
    let dir = tempfile::tempdir().unwrap();
    let site = copy(dir.path(), "site.json");
    copy(dir.path(), "directory.json");
    let directory = p_age::site::Site::directory_path(&site);
    let view = p_age::site::Site::load(&site, &directory, std::time::SystemTime::now()).expect("both are read");
    assert_eq!(view.directory_problem(), None);
    assert!(view.person("jan").is_some_and(|p| p.enabled && p.keys.is_some()));
    assert!(view.in_group("jan", "rt-users"));
    assert!(view.host_key("player.example").is_some());
}
