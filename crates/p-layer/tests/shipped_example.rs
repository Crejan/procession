//! `contrib/p-layer.toml` is read by the daemon's own reader.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

#[test]
fn the_shipped_example_settings_are_read_by_player() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p-layer.toml");
    // A copy with a mode of its own: the reader refuses a file that group or others can write.
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("contrib/p-layer.toml"), &path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let config = p_layer::config::Config::load(&path, true).expect("p-layer.toml is read");
    assert_eq!(config.socket, Path::new("/run/p-layer/p-layer.sock"));
    assert_eq!(config.listen, None);
}
