use super::Fixture;
use openmis_server::config::{Config, paths::resolve_logical};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};

#[test]
fn q02_missing_roots_overlaps_and_read_only_owned_roots_fail() {
    let fixture = Fixture::new();
    let original = fs::read_to_string(&fixture.file).unwrap();
    for replacement in ["missing", "native", "native/nested"] {
        fs::write(
            &fixture.file,
            original.replace(
                "staging_root = \"staging\"",
                &format!("staging_root = \"{replacement}\""),
            ),
        )
        .unwrap();
        assert!(Config::load(fixture.input()).is_err(), "{replacement}");
        assert!(!fixture.root.join("native/nested").exists());
    }
    fs::write(&fixture.file, original).unwrap();
    let staging = fixture.root.join("staging");
    fs::set_permissions(&staging, fs::Permissions::from_mode(0o500)).unwrap();
    assert!(Config::load(fixture.input()).is_err());
    fs::set_permissions(&staging, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        fs::read_dir(fixture.root.join("native"))
            .unwrap()
            .next()
            .is_none()
    );
}

#[test]
fn q06_paths_reject_absolute_parent_and_escaping_symlinks() {
    let fixture = Fixture::new();
    let native = fixture.root.join("native");
    symlink(fixture.root.join("state"), native.join("escape")).unwrap();
    for name in ["/etc/passwd", "../state", "a/../../state", "escape/secret"] {
        assert!(resolve_logical(&native, name).is_err(), "{name}");
    }
    fs::write(native.join("file ü"), b"unchanged\0\xff").unwrap();
    let path = resolve_logical(&native, "file ü").unwrap();
    assert_eq!(fs::read(path).unwrap(), b"unchanged\0\xff");
}

#[test]
fn q01_relative_environment_paths_use_the_selected_file_base() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.root.join("other staging")).unwrap();
    let mut input = fixture.input();
    input.environment.insert(
        "OPENMIS_STORAGE_STAGING_ROOT".into(),
        "other staging".into(),
    );
    assert_eq!(
        Config::load(input).unwrap().storage.staging_root,
        fixture.root.join("other staging")
    );
}

#[test]
fn catalog_resources_follow_explicit_configuration_and_stay_out_of_owned_storage() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.root.join("catalog ü")).unwrap();
    let mut input = fixture.input();
    input
        .environment
        .insert("OPENMIS_RESOURCES_CATALOG_ROOT".into(), "catalog ü".into());
    assert_eq!(
        Config::load(input).unwrap().resources.catalog_root,
        Some(fixture.root.join("catalog ü"))
    );
    for value in ["missing", "state", "native"] {
        let mut input = fixture.input();
        input
            .overrides
            .insert("resources.catalog_root".into(), value.into());
        assert!(Config::load(input).is_err(), "{value}");
    }
}
