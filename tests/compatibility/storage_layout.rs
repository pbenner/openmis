use openmis_compatibility::openbis_7_0::storage::{
    NativeLocation, ShareBinding, StorageError, StoreBinding, StoreBindings,
};
fn bindings() -> StoreBindings {
    StoreBindings::new(vec![StoreBinding {
        code: "DSS1".into(),
        uuid: "NATIVE-STORE".into(),
        shares: vec![ShareBinding {
            id: "1".into(),
            resource: "committed-main".into(),
            relative_prefix: "shares/one ü".into(),
        }],
    }])
    .unwrap()
}
fn location<'a>(location: &'a str) -> NativeLocation<'a> {
    NativeLocation {
        store_code: "DSS1",
        store_uuid: "NATIVE-STORE",
        share: "1",
        dataset: "native-dataset",
        location,
    }
}
#[test]
fn native_layout_is_relative_to_an_explicit_share_and_preserves_unicode() {
    let bound = bindings()
        .resolve(location("NATIVE-STORE/aa/bb/cc/native-dataset"))
        .unwrap();
    assert_eq!(bound.resource, "committed-main");
    assert_eq!(
        bound.relative_directory,
        "shares/one ü/NATIVE-STORE/aa/bb/cc/native-dataset"
    );
    assert_eq!(
        bound.file("original/a ü.bin").unwrap(),
        "shares/one ü/NATIVE-STORE/aa/bb/cc/native-dataset/original/a ü.bin"
    );
}
#[test]
fn malformed_paths_wrong_storage_identity_and_unconfigured_shares_are_rejected() {
    for path in [
        "/absolute",
        "../native-dataset",
        "NATIVE-STORE/../native-dataset",
        "NATIVE-STORE//native-dataset",
        "NATIVE-STORE/./native-dataset",
        "NATIVE-STORE\\native-dataset",
        "NATIVE-STORE/a\0/native-dataset",
    ] {
        assert!(bindings().resolve(location(path)).is_err(), "{path:?}");
    }
    for path in ["OTHER/aa/native-dataset", "NATIVE-STORE/aa/other-dataset"] {
        assert_eq!(
            bindings().resolve(location(path)).unwrap_err(),
            StorageError::IdentityMismatch
        );
    }
    let mut loc = location("NATIVE-STORE/native-dataset");
    loc.store_uuid = "OTHER";
    assert_eq!(
        bindings().resolve(loc).unwrap_err(),
        StorageError::IdentityMismatch
    );
    let mut loc = location("NATIVE-STORE/native-dataset");
    loc.share = "unconfigured";
    assert_eq!(
        bindings().resolve(loc).unwrap_err(),
        StorageError::Unsupported
    );
    let bound = bindings()
        .resolve(location("NATIVE-STORE/native-dataset"))
        .unwrap();
    for path in ["", "/secret", "../secret", "a//b", "a/../b", "a\\b"] {
        assert_eq!(bound.file(path).unwrap_err(), StorageError::InvalidPath);
    }
    assert!(bound.file(&"x".repeat(256)).is_err());
    let mut loc = location("NATIVE-STORE");
    loc.dataset = "NATIVE-STORE";
    assert_eq!(bindings().resolve(loc), Err(StorageError::IdentityMismatch));
}
#[test]
fn binding_aliases_cannot_silently_replace_a_native_share() {
    let share = ShareBinding {
        id: "1".into(),
        resource: "main".into(),
        relative_prefix: "".into(),
    };
    assert!(
        StoreBindings::new(vec![StoreBinding {
            code: "DSS1".into(),
            uuid: "native".into(),
            shares: vec![share.clone(), share]
        }])
        .is_err()
    );
}
