//! Hold an actual read-only descriptor across a different process's publication.
use super::{Config, evidence::Evidence, publication};
use openmis_coordination::{
    control::ControlStore,
    publication::{CommittedFiles, FileReadSettings, FileSelection, PublicationError, ReadKind},
};
use serde_json::json;
use std::{
    error::Error,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
async fn wait(path: &Path) -> Result<(), Box<dyn Error>> {
    tokio::time::timeout(Duration::from_secs(90), async {
        while !path.is_file() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    Ok(())
}
pub async fn run(
    config: &Config,
    store: ControlStore,
    evidence: &Evidence,
) -> Result<(), Box<dyn Error>> {
    let files = CommittedFiles::open(
        store.clone(),
        FileReadSettings {
            resource: "storage-main".into(),
            root: config.root.join("native"),
            max_file_bytes: 4096,
            max_open_files: 4,
            max_lifetime: Duration::from_secs(120),
            chunk_deadline: Duration::from_secs(2),
        },
    )
    .await?;
    let publication = publication(store)?;
    let version = files.inspect("existing").await?;
    let mut download = publication
        .pin_download(vec![config.principal.clone()], &files, || async {
            Ok(FileSelection {
                path: "existing".into(),
                version: version.clone(),
            })
        })
        .await?;
    let mut bytes = download.read_chunk(0, 3).await?;
    if bytes != b"ori" {
        return Err("Reader did not pin the original fixture file".into());
    }
    evidence.report(
        "reader-ready.json",
        &json!({"first_chunk_bytes":bytes.len()}),
    )?;
    wait(&config.root.join("evidence/start-readers")).await?;
    let calls = AtomicUsize::new(0);
    let mut reads = Vec::new();
    for (name, kind) in [
        ("record", ReadKind::Record),
        ("history", ReadKind::History),
        ("relationship", ReadKind::Relationships),
        ("search", ReadKind::Search),
    ] {
        let resources = if kind == ReadKind::Search {
            vec!["fixture:all".into()]
        } else {
            vec![config.principal.clone()]
        };
        let result = publication
            .read_json(kind, resources, || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(json!({"unexpected":"native read bypassed barrier"}))
            })
            .await;
        if !matches!(result, Err(PublicationError::Unavailable)) {
            return Err("Partial publication escaped a reader barrier".into());
        }
        reads.push(json!({"kind":name,"status":503,"outcome":"unavailable","boundary":"publication-read-permit"}));
    }
    let result = publication
        .pin_download(vec![config.principal.clone()], &files, || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(FileSelection {
                path: "existing".into(),
                version: version.clone(),
            })
        })
        .await;
    if !matches!(result, Err(PublicationError::Unavailable)) || calls.load(Ordering::SeqCst) != 0 {
        return Err("Partial publication escaped file-read barrier".into());
    }
    reads.push(json!({"kind":"download","status":503,"outcome":"unavailable","boundary":"publication-read-permit"}));
    evidence.report("readers-during.json", &json!(reads))?;
    wait(&config.root.join("evidence/finish-readers")).await?;
    bytes.extend(download.read_chunk(3, 64).await?);
    if bytes != b"original" {
        return Err("Pinned download switched file versions".into());
    }
    let current = files.inspect("existing").await?;
    let mut next = publication
        .pin_download(vec![config.principal.clone()], &files, || async {
            Ok(FileSelection {
                path: "existing".into(),
                version: current,
            })
        })
        .await?;
    let replacement = next.read_chunk(0, 64).await?;
    if replacement != b"replacement" {
        return Err("Fresh download missed the published version".into());
    }
    evidence.report("reader-finished.json",&json!({"mixed_chunks":bytes!=b"original","pinned_version_preserved":bytes==b"original","fresh_version":String::from_utf8(replacement)?}))?;
    Ok(())
}
