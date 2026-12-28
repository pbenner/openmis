use super::Connection;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    records::ReadSettings,
    storage::{
        AuxiliaryCatalog, AuxiliaryIdentity, AuxiliaryKind, FileBrowse, NativeDownload,
        ShareBinding, StorageAvailability, StorageReader, StoreBinding, StoreBindings,
    },
};
use openmis_coordination::{
    control::ControlStore,
    publication::{
        CommittedFiles, FileReadSettings, NativeCommittedFiles, Publication, ReadLimits,
    },
    storage_participant::{StorageInventory, StorageSettings},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    resource: String,
    committed_root: PathBuf,
    state_root: PathBuf,
    staging_root: PathBuf,
    stores: Vec<Store>,
    pathinfo: Connection,
    system_identifier: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Store {
    code: String,
    uuid: String,
    share: String,
    relative_prefix: String,
}

pub(super) async fn bind(
    store: &ControlStore,
    installation: &str,
    epoch: i64,
    settings: &Settings,
) -> Result<(), String> {
    let identity = std::fs::metadata(&settings.state_root)
        .map_err(|_| "Storage fixture state is unavailable")?;
    StorageInventory::open(
        store.clone(),
        vec![StorageSettings {
            resource: settings.resource.clone(),
            installation: installation.into(),
            epoch,
            committed_root: settings.committed_root.clone(),
            state_root: settings.state_root.clone(),
            staging_root: settings.staging_root.clone(),
            max_file_bytes: 1_048_576,
            max_changes: 32,
            max_concurrency: 4,
            owner_uid: identity.uid(),
            owner_gid: identity.gid(),
            new_file_mode: 0o640,
            new_directory_mode: 0o750,
        }],
        None,
    )
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}
pub(super) async fn snapshot(
    pool: PgPool,
    store: ControlStore,
    actor: &str,
    settings: &Settings,
    base: &Path,
    project_authorization: bool,
) -> Result<Value, String> {
    let access = AccessDirectory::new(pool.clone(), project_authorization);
    let actor = access
        .by_name(actor)
        .await
        .map_err(|_| "File principal lookup failed")?
        .ok_or("File principal missing")?
        .identity
        .id;
    let publication = Publication::new(
        store.clone(),
        ReadLimits {
            max_resources: 4096,
            max_response_bytes: 8_388_608,
            max_active_reads: 4,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(10),
        },
    )
    .map_err(|e| e.to_string())?;
    let files = CommittedFiles::open(
        store,
        FileReadSettings {
            resource: settings.resource.clone(),
            root: settings.committed_root.clone(),
            max_file_bytes: 1_048_576,
            max_open_files: 4,
            max_lifetime: Duration::from_secs(30),
            chunk_deadline: Duration::from_secs(5),
        },
    )
    .await
    .map_err(|e| e.to_string())?;
    let bindings = StoreBindings::new(
        settings
            .stores
            .iter()
            .map(|s| StoreBinding {
                code: s.code.clone(),
                uuid: s.uuid.clone(),
                shares: vec![ShareBinding {
                    id: s.share.clone(),
                    resource: settings.resource.clone(),
                    relative_prefix: s.relative_prefix.clone(),
                }],
            })
            .collect(),
    )
    .map_err(|e| e.to_string())?;
    let pathinfo_pool = settings.pathinfo.pool(base).await?;
    let pathinfo = AuxiliaryCatalog::new(
        pathinfo_pool.clone(),
        AuxiliaryIdentity {
            kind: AuxiliaryKind::PathInfo,
            database: settings.pathinfo.database.clone(),
            system_identifier: settings.system_identifier.clone(),
        },
    )
    .await
    .map_err(|e| e.to_string())?;
    let registry =
        NativeCommittedFiles::new(publication.clone(), vec![files]).map_err(|e| e.to_string())?;
    let reader = StorageReader::new(
        pool.clone(),
        access,
        publication,
        registry,
        bindings,
        Some(pathinfo),
        ReadSettings {
            max_page_size: 200,
            max_scan: 65536,
            max_native_bytes: 16_777_216,
            deadline: Duration::from_secs(10),
        },
    )
    .map_err(|e| e.to_string())?;
    // Independent bounded identity inventory; each public read still checks authorization.
    let identities: Vec<String> =
        sqlx::query_scalar("SELECT code FROM data_all ORDER BY code LIMIT 4097")
            .fetch_all(&pool)
            .await
            .map_err(|_| "File identity inventory failed")?;
    if identities.len() > 4096 {
        return Err("File identity budget exceeded".into());
    }
    let mut output = json!({});
    let mut total_bytes = 0;
    for id in identities {
        let mut browse = FileBrowse::first(200);
        let mut items = vec![];
        let mut complete = false;
        let mut availability = StorageAvailability::Unavailable;
        for _ in 0..64 {
            let page = reader
                .list(&actor, 0, &id, browse)
                .await
                .map_err(|e| e.to_string())?;
            availability = page.availability;
            for entry in page.items {
                let mut value = json!({"path":entry.path,"directory":entry.directory,"size":entry.size,"crc32":entry.crc32,"opaque_checksum":entry.checksum});
                if !entry.directory && availability == StorageAvailability::Available {
                    let mut file = reader
                        .download(&actor, 0, &id, &entry.path)
                        .await
                        .map_err(|e| e.to_string())?;
                    total_bytes += file.len();
                    if total_bytes > 1_048_576 {
                        return Err("File observation byte budget exceeded".into());
                    }
                    let mut bytes = vec![];
                    while (bytes.len() as u64) < file.len() {
                        reader
                            .check_download(&actor, 0, &id)
                            .await
                            .map_err(|e| e.to_string())?;
                        let chunk = file
                            .read_chunk(bytes.len() as u64, 65536)
                            .await
                            .map_err(|e| e.to_string())?;
                        if chunk.is_empty() {
                            return Err("File observation ended prematurely".into());
                        }
                        bytes.extend(chunk);
                    }
                    value["bytes"] = json!(bytes);
                    value["sha256"] = json!(file.sha256());
                }
                items.push(value);
            }
            if page.next.is_none() {
                complete = true;
                break;
            }
            browse = FileBrowse {
                limit: 200,
                after: page.next,
            };
        }
        if !complete {
            return Err("File snapshot exceeds page budget".into());
        }
        let availability = match availability {
            StorageAvailability::Available => "available",
            StorageAvailability::Unavailable => "unavailable",
            StorageAvailability::Archived => "archived",
            StorageAvailability::External => "external",
            StorageAvailability::Container => "container",
        };
        output[id] = json!({"availability":availability,"items":items});
    }
    pathinfo_pool.close().await;
    Ok(output)
}
