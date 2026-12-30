//! Immutable logical inventories and bounded arithmetic, without storage I/O.
use openmis_domain::transfer::{CHUNK_BYTES, Error, Event, FileInput, Limits, Manifest, State};
fn input(key: &str, path: &str, size: u64) -> FileInput {
    FileInput {
        file_key: key.into(),
        logical_path: path.into(),
        size_bytes: size,
    }
}
fn limits() -> Limits {
    Limits {
        max_files: 10_000,
        max_total_bytes: u64::MAX,
        max_manifest_bytes: 8_388_608,
    }
}
#[test]
fn multifile_global_map_preserves_order_unicode_and_empty_files() {
    let manifest = Manifest::build(
        vec![
            input("a", "Größe/測定.txt", 0),
            input("b", "large.bin", CHUNK_BYTES + 1),
            input("c", "empty", 0),
            input("d", "tail", CHUNK_BYTES),
        ],
        limits(),
    )
    .unwrap();
    let map: Vec<_> = manifest
        .files()
        .iter()
        .map(|f| (f.first_chunk_index, f.chunk_count))
        .collect();
    assert_eq!(map, [(0, 0), (0, 2), (2, 0), (2, 1)]);
    assert_eq!(manifest.total_bytes(), CHUNK_BYTES * 2 + 1);
    assert_eq!(manifest.chunk_count(), 3);
    let last = manifest.chunk(1).unwrap();
    assert_eq!(
        (
            last.file_key.as_str(),
            last.file_offset_bytes,
            last.size_bytes
        ),
        ("b", CHUNK_BYTES, 1)
    );
    assert_eq!(manifest.chunk(2).unwrap().file_key, "d");
    assert_eq!(manifest.chunk(3), Err(Error::InvalidChunk));
    assert_eq!(manifest.files()[0].logical_path, "Größe/測定.txt");
}
#[test]
fn dangerous_ambiguous_and_overlapping_paths_fail_before_staging() {
    for path in [
        "",
        "/root",
        "../a",
        "a/../b",
        "a//b",
        "a/./b",
        "a/",
        "a\\b",
        "C:/absolute",
        "C:relative",
        "a\0b",
    ] {
        assert_eq!(
            Manifest::build(vec![input("f", path, 1)], limits()).unwrap_err(),
            Error::InvalidPath,
            "{path:?}"
        );
    }
    for files in [
        vec![input("a", "same", 0), input("b", "same", 1)],
        vec![input("a", "x", 0), input("b", "x/y", 1)],
        vec![input("a", "x/y", 1), input("b", "x", 0)],
        vec![input("a", "x", 1), input("a", "y", 1)],
    ] {
        assert_eq!(
            Manifest::build(files, limits()).unwrap_err(),
            Error::Duplicate
        );
    }
    assert!(Manifest::build(vec![input("a", "sample:1/measurement", 1)], limits()).is_ok());
    // Native paths preserve codepoints; distinct composed/decomposed names stay distinct.
    assert!(
        Manifest::build(
            vec![input("a", "é", 1), input("b", "e\u{301}", 1)],
            limits()
        )
        .is_ok()
    );
}
#[test]
fn arithmetic_and_manifest_limits_do_not_allocate_per_chunk() {
    let manifest = Manifest::build(vec![input("huge", "huge", u64::MAX)], limits()).unwrap();
    assert_eq!(manifest.files().len(), 1);
    assert_eq!(manifest.chunk_count(), u64::MAX.div_ceil(CHUNK_BYTES));
    assert_eq!(
        manifest
            .chunk(manifest.chunk_count() - 1)
            .unwrap()
            .size_bytes,
        CHUNK_BYTES - 1
    );
    assert_eq!(
        Manifest::build(
            vec![input("a", "a", u64::MAX), input("b", "b", 1)],
            limits()
        )
        .unwrap_err(),
        Error::Capacity
    );
    let mut bounded = limits();
    bounded.max_total_bytes = 10;
    assert_eq!(
        Manifest::build(vec![input("a", "a", 11)], bounded).unwrap_err(),
        Error::Capacity
    );
    bounded = limits();
    bounded.max_files = 1;
    assert_eq!(
        Manifest::build(vec![input("a", "a", 0), input("b", "b", 0)], bounded).unwrap_err(),
        Error::Capacity
    );
    assert_eq!(
        Manifest::build(vec![], limits()).unwrap_err(),
        Error::Invalid
    );
}
#[test]
fn lifecycle_requires_verification_and_cannot_reverse_a_commit() {
    use Event::*;
    let mut state = State::Created;
    for (event, expected) in [
        (ChunkAccepted, State::Uploading),
        (ChunkAccepted, State::Uploading),
        (Verified, State::Staged),
        (PublicationStarted, State::Publishing),
        (Published, State::Committed),
    ] {
        state = state.apply(event).unwrap();
        assert_eq!(state, expected);
    }
    for event in [
        ChunkAccepted,
        Verified,
        Cancel,
        Expire,
        Fail,
        PublicationCancelled,
        PublicationExpired,
    ] {
        assert_eq!(state.apply(event), Err(Error::InvalidState));
    }
    assert_eq!(State::Created.apply(Published), Err(Error::InvalidState));
    assert_eq!(State::Created.apply(Verified), Ok(State::Staged)); // only empty manifests
    assert_eq!(State::Publishing.apply(Cancel), Err(Error::InvalidState));
    assert_eq!(State::Publishing.apply(Expire), Err(Error::InvalidState));
    assert_eq!(
        State::Publishing.apply(PublicationCancelled),
        Ok(State::Cancelled)
    );
    assert_eq!(
        State::Publishing.apply(PublicationExpired),
        Ok(State::Expired)
    );
    assert_eq!(
        State::Publishing.apply(PublicationAborted),
        Ok(State::Failed)
    );
    for state in [State::Created, State::Uploading, State::Staged] {
        assert_eq!(state.apply(Cancel), Ok(State::Cancelled));
        assert_eq!(state.apply(Expire), Ok(State::Expired));
    }
}
