//! Q05: native preferences and secret namespaces are local to the selected app.
use openmis_desktop::profiles::{Directories, Profile, ProfileStore};

#[test]
fn two_instances_persist_independent_profiles_and_selected_endpoints() {
    let root = tempfile::tempdir().unwrap();
    let dirs = |name| {
        Directories::new(
            root.path().join(name).join("preferences ü"),
            root.path().join(name).join("cache ü"),
        )
        .unwrap()
    };
    let a_dirs = dirs("a");
    let b_dirs = dirs("b");
    let mut a = ProfileStore::open(&a_dirs).unwrap();
    let mut b = ProfileStore::open(&b_dirs).unwrap();
    a.save(Profile::new("research", "First", "https://first.example/api/v1/", false).unwrap())
        .unwrap();
    b.save(
        Profile::new(
            "research",
            "Second",
            "https://second.example/api/v1/",
            false,
        )
        .unwrap(),
    )
    .unwrap();
    a.select("research").unwrap();
    b.select("research").unwrap();
    let a_before = a.snapshot();
    let b_before = b.snapshot();
    drop((a, b));
    let a = ProfileStore::open(&a_dirs).unwrap().snapshot();
    let b = ProfileStore::open(&b_dirs).unwrap().snapshot();
    assert_eq!(a.instance_id, a_before.instance_id);
    assert_eq!(b.instance_id, b_before.instance_id);
    assert_ne!(a.instance_id, b.instance_id);
    assert_eq!(a.profiles[0].api_base(), "https://first.example/api/v1/");
    assert_eq!(b.profiles[0].api_base(), "https://second.example/api/v1/");
    assert_eq!(a.selected.as_deref(), Some("research"));
    assert_eq!(b.selected.as_deref(), Some("research"));
}

#[test]
fn malformed_preferences_do_not_silently_replace_existing_configuration() {
    let root = tempfile::tempdir().unwrap();
    let dirs =
        Directories::new(root.path().join("preferences"), root.path().join("cache")).unwrap();
    let store = ProfileStore::open(&dirs).unwrap();
    drop(store);
    let path = dirs.preferences().join("profiles.json");
    let bytes = b"{\"unexpected_token\":\"must-not-be-read\"}";
    std::fs::write(&path, bytes).unwrap();
    assert!(ProfileStore::open(&dirs).is_err());
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}

#[test]
fn an_instance_cannot_have_competing_profile_file_writers() {
    let root = tempfile::tempdir().unwrap();
    let directories =
        Directories::new(root.path().join("preferences"), root.path().join("cache")).unwrap();
    let first = ProfileStore::open(&directories).unwrap();
    assert!(ProfileStore::open(&directories).is_err());
    drop(first);
    assert!(ProfileStore::open(&directories).is_ok());
}
