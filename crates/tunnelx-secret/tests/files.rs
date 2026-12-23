#![cfg(unix)]
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
};
use tunnelx_secret::{Error, Store};
#[test]
fn rejects_traversal_symlinks_and_excess_permissions() {
    let dir = std::env::temp_dir().join(format!("tunnelx-secret-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let file = dir.join("key");
    fs::write(&file, "example\n").unwrap();
    let store = Store::new(Some(dir.clone()));
    assert!(matches!(store.get("../key"), Err(Error::Denied)));
    assert!(matches!(store.get("absent"), Err(Error::Missing)));
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(store.get("key"), Err(Error::Denied)));
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(store.get("key").unwrap().as_str(), "example");
    symlink(&file, dir.join("link")).unwrap();
    assert!(matches!(store.get("link"), Err(Error::Denied)));
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(store.get("key"), Err(Error::Denied)));
    fs::remove_dir_all(dir).unwrap();
}
