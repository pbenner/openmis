//! Actual durable native command dispatch inside an isolated fixture generation.
//! This is an operator test process, not an authenticated public request boundary.
use super::Connection;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    mutations::NativeMutationRules,
    records::ReadSettings,
    storage::{AuxiliaryIdentity, AuxiliaryKind},
};
use openmis_coordination::{
    control::ControlStore,
    coordinator::{Coordinator, CoordinatorLimits},
    jobs::{JobLimits, JobQueue, Submission},
    operation::{OperationLimits, OperationRecord, OperationRequest, RequestIdentity},
    participant::{PgInventory, PgParticipantSettings},
    publication::{Publication, ReadLimits},
    storage_participant::StorageInventory,
};
use openmis_server::{
    services::native::{MessagesSettings, NativeDispatcher, NativeServices, NativeSettings},
    worker::{DispatchOutcome, JobDispatcher},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    epoch: i64,
    request: PathBuf,
    participants: Vec<Participant>,
    main_resource: String,
    messages_resource: String,
    messages: Connection,
    messages_system_identifier: String,
    default_datastore: String,
    project_level_authorization: bool,
    continuous_sample_codes: Option<bool>,
    datasets_without_collection: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Participant {
    resource: String,
    connection: Connection,
    system_identifier: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    actor: String,
    idempotency_key: String,
    operation: String,
    target: String,
    payload: Value,
    if_match: Option<String>,
}

fn receipt(record: OperationRecord, replayed: bool) -> Result<Value, String> {
    let body = record
        .result_body
        .as_deref()
        .map(serde_json::from_str::<Value>)
        .transpose()
        .map_err(|_| "Invalid stored fixture result")?;
    Ok(
        json!({"format":"openmis.native-command-observation/1","compatibility_certified":false,"operation_id":record.id,"principal":record.principal,"state":record.state,"result":body,"error_code":record.error_code,"allocated_ids":record.allocated_ids,"replayed":replayed}),
    )
}

pub(super) async fn execute(
    store: ControlStore,
    main: &Connection,
    settings: &Settings,
    base: &Path,
) -> Result<Value, String> {
    let request = crate::fencing::path(base, &settings.request)?;
    let request: Request =
        serde_json::from_str(&crate::fencing::private_text(&request, 1_048_576)?)
            .map_err(|_| "Invalid fixture command")?;
    let main = main.pool(base).await?;
    let access = AccessDirectory::new(main.clone(), settings.project_level_authorization);
    let actor = access
        .by_name(&request.actor)
        .await
        .map_err(|_| "Native principal lookup failed")?
        .ok_or("Native command principal missing")?
        .identity
        .id;
    let request = OperationRequest {
        principal: actor.clone(),
        idempotency_key: request.idempotency_key,
        identity: RequestIdentity {
            operation_id: request.operation,
            target: request.target,
            payload: request.payload,
            preconditions: request
                .if_match
                .map(|r| BTreeMap::from([("if-match".into(), format!("\"{r}\""))]))
                .unwrap_or_default(),
        },
    };
    let queue = JobQueue::new(
        store.clone(),
        JobLimits {
            max_pending: 64,
            max_running: 4,
            max_request_bytes: 1_048_576,
            lease_seconds: 120,
        },
    )
    .map_err(|e| e.to_string())?;
    if let Some(Submission::ExistingOperation(record)) = queue
        .lookup_request(&request)
        .await
        .map_err(|e| e.to_string())?
    {
        return receipt(*record, true);
    }
    let mut participants = vec![];
    for participant in &settings.participants {
        participants.push(PgParticipantSettings {
            resource: participant.resource.clone(),
            database_url: participant.connection.endpoint(base)?,
            database: participant.connection.database.clone(),
            role: participant.connection.role.clone(),
            system_identifier: participant.system_identifier.clone(),
            prepare_budget: 56,
            max_connections: 4,
            statement_timeout_seconds: 10,
        });
    }
    let coordinator = Coordinator::open(
        store.clone(),
        settings.epoch,
        PgInventory::connect(participants)
            .await
            .map_err(|e| e.to_string())?,
        StorageInventory::open(store.clone(), vec![], None)
            .await
            .map_err(|e| e.to_string())?,
        CoordinatorLimits {
            operations: OperationLimits {
                max_pending: 64,
                max_request_bytes: 1_048_576,
                max_targets: 64,
            },
            max_active: 4,
            max_result_bytes: 1_048_576,
        },
        None,
    )
    .await
    .map_err(|e| e.to_string())?;
    let publication = Publication::new(
        store.clone(),
        ReadLimits {
            max_resources: 4096,
            max_response_bytes: 8_388_608,
            max_active_reads: 8,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(10),
        },
    )
    .map_err(|e| e.to_string())?;
    let messages = settings.messages.pool(base).await?;
    let services = NativeServices::new(
        main.clone(),
        access,
        publication,
        NativeSettings {
            main_resource: settings.main_resource.clone(),
            messages: Some(MessagesSettings {
                resource: settings.messages_resource.clone(),
                identity: AuxiliaryIdentity {
                    kind: AuxiliaryKind::Messages,
                    database: settings.messages.database.clone(),
                    system_identifier: settings.messages_system_identifier.clone(),
                },
                pool: messages.clone(),
            }),
            default_datastore: Some(settings.default_datastore.clone()),
            rules: NativeMutationRules::from_native_settings(
                settings.continuous_sample_codes,
                settings.datasets_without_collection.as_deref(),
            ),
            reads: ReadSettings {
                max_page_size: 200,
                max_scan: 65536,
                max_native_bytes: 16_777_216,
                deadline: Duration::from_secs(10),
            },
        },
    )
    .map_err(|e| e.to_string())?;
    let dispatcher = NativeDispatcher::new(Arc::new(coordinator), services);
    let job = match queue.submit(request).await.map_err(|e| e.to_string())? {
        Submission::ExistingOperation(record) => return receipt(*record, true),
        Submission::Job(job) => job,
    };
    let claim = Arc::new(
        queue
            .claim(settings.epoch, "compatibility-fixture", dispatcher.kinds())
            .await
            .map_err(|e| e.to_string())?
            .ok_or("Fixture command was not claimed")?,
    );
    if claim.id() != job.id {
        return Err("Fixture command queue contains an unexpected pending job".into());
    }
    let outcome = dispatcher
        .dispatch(queue.clone(), claim.clone())
        .await
        .map_err(|e| e.to_string())?;
    let output = match outcome {
        DispatchOutcome::Completed => {
            queue.finish(&claim).await.map_err(|e| e.to_string())?;
            let record = store
                .operation_for(&actor, &job.id)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("Completed fixture operation missing")?;
            receipt(record, false)?
        }
        DispatchOutcome::Rejected(code) => {
            queue
                .reject(&claim, &code)
                .await
                .map_err(|e| e.to_string())?;
            json!({"format":"openmis.native-command-observation/1","compatibility_certified":false,"operation_id":job.id,"principal":actor,"state":"rejected","error_code":code,"result":null,"replayed":false})
        }
        DispatchOutcome::Recovering => {
            return Err(
                "Fixture command requires recovery; no successful observation was produced".into(),
            );
        }
    };
    main.close().await;
    messages.close().await;
    Ok(output)
}
