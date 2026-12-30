use super::{ContainerFenceSettings, FenceError, WorkerKind, verify_exclusive_roots};
use serde_json::json;
use std::{collections::BTreeMap, fs, path::PathBuf, time::SystemTime};

struct Runtime {
    root: PathBuf,
    worker: ContainerFenceSettings,
}

impl Runtime {
    fn new(exists_status: u8, overlapping: bool) -> Self {
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("openmis-runtime-race-{unique}"));
        fs::create_dir(&root).unwrap();
        let owned = "a".repeat(64);
        let removed = "b".repeat(64);
        let remaining = "c".repeat(64);
        let mut ids = format!("{owned}\n{removed}\n");
        if overlapping {
            ids.push_str(&format!("{remaining}\n"));
        }
        fs::write(root.join("ids"), ids).unwrap();
        fs::write(
            root.join("inspection.json"),
            serde_json::to_vec(&json!([{"Mounts":[{"RW":true,"Source":root}]}])).unwrap(),
        )
        .unwrap();
        let script = root.join("engine.sh");
        fs::write(
            &script,
            r#"case "$1:$2" in
  ps:*) cat "$FIXTURE_ROOT/ids" ;;
  container:inspect)
    if test "$3" = "$REMOVED_ID"; then exit 125; fi
    cat "$FIXTURE_ROOT/inspection.json" ;;
  container:exists) exit "$EXISTS_STATUS" ;;
  *) exit 126 ;;
esac
"#,
        )
        .unwrap();
        let worker = ContainerFenceSettings {
            engine: vec!["/bin/sh".into(), script.display().to_string()],
            environment: BTreeMap::from([
                ("FIXTURE_ROOT".into(), root.display().to_string()),
                ("REMOVED_ID".into(), removed),
                ("EXISTS_STATUS".into(), exists_status.to_string()),
            ]),
            container_id: owned,
            installation: "isolated-runtime-race".into(),
            epoch: 1,
            kind: WorkerKind::Storage,
            writable_roots: vec![root.clone()],
            readonly_files: vec![],
            timeout_seconds: 5,
        };
        Self { root, worker }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

#[tokio::test]
async fn unrelated_container_removed_between_listing_and_inspection_is_absent() {
    let runtime = Runtime::new(1, false);
    assert_eq!(
        verify_exclusive_roots(std::slice::from_ref(&runtime.worker)).await,
        Ok(())
    );
}

#[tokio::test]
async fn inspection_failure_with_present_or_unobservable_container_stays_closed() {
    for exists_status in [0, 125] {
        let runtime = Runtime::new(exists_status, false);
        assert_eq!(
            verify_exclusive_roots(std::slice::from_ref(&runtime.worker)).await,
            Err(FenceError::Unavailable)
        );
    }
}

#[tokio::test]
async fn a_disappearing_container_does_not_hide_another_overlapping_writer() {
    let runtime = Runtime::new(1, true);
    assert_eq!(
        verify_exclusive_roots(std::slice::from_ref(&runtime.worker)).await,
        Err(FenceError::UnaccountedRole)
    );
}
