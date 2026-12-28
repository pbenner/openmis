use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    definitions::DefinitionQuery,
    records::{ReadSettings, RecordKind},
    relations::Direction,
};
use openmis_contracts::{Wire, dto, values::Nullable};
use openmis_coordination::{
    control::ControlStore,
    publication::{Publication, ReadLimits},
};
use openmis_domain::{metadata::definitions::EntityKind, relations::Endpoint};
use openmis_server::services::{
    definitions::DefinitionServices,
    records::{PageRequest, RecordServices},
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::time::Duration;
fn next(page: dto::PageInfo) -> Option<String> {
    match page.next_cursor {
        Nullable::Null => None,
        Nullable::Value(v) => Some(v),
    }
}
fn request(cursor: Option<String>) -> PageRequest {
    PageRequest { limit: 200, cursor }
}
async fn definitions<T: Wire + Serialize>(
    service: &DefinitionServices,
    actor: &str,
    query: DefinitionQuery,
) -> Result<Value, String> {
    let mut cursor = None;
    let mut all = vec![];
    for _ in 0..64 {
        let data = service
            .list::<T>(actor, 0, query.clone(), request(cursor))
            .await
            .map_err(|e| format!("Native definitions: {e:?}"))?;
        let value = serde_json::to_value(data.value).map_err(|_| "Cannot serialize definitions")?;
        all.extend(
            value["items"]
                .as_array()
                .ok_or("Invalid definition page")?
                .iter()
                .cloned(),
        );
        cursor = value["page"]["next_cursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            return Ok(Value::Array(all));
        }
    }
    Err("Definition snapshot exceeds page budget".into())
}
async fn services(
    pool: PgPool,
    store: ControlStore,
    name: &str,
    project_authorization: bool,
) -> Result<(String, RecordServices, DefinitionServices), String> {
    let access = AccessDirectory::new(pool.clone(), project_authorization);
    let actor = access
        .by_name(name)
        .await
        .map_err(|_| "Native principal lookup failed")?
        .ok_or("Native principal missing")?
        .identity
        .id;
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
    let settings = ReadSettings {
        max_page_size: 200,
        max_scan: 65536,
        max_native_bytes: 16_777_216,
        deadline: Duration::from_secs(10),
    };
    let records = RecordServices::new(
        pool.clone(),
        access.clone(),
        publication.clone(),
        store.clone(),
        settings,
    )
    .map_err(|e| format!("Native reads: {e:?}"))?;
    let catalog = DefinitionServices::new(pool, access, publication, store, settings)
        .map_err(|e| format!("Native definitions: {e:?}"))?;
    Ok((actor, records, catalog))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AccessRequest {
    kind: RecordKind,
    id: String,
    #[serde(default)]
    definition_write: bool,
    #[serde(default)]
    definition_read: bool,
}

pub(super) async fn authorization(
    pool: PgPool,
    store: ControlStore,
    name: &str,
    project_authorization: bool,
    request: &AccessRequest,
) -> Result<Value, String> {
    let (actor, records, catalog) =
        services(pool.clone(), store, name, project_authorization).await?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| "Fixture clock predates the epoch")?
        .as_secs();
    if request.definition_read {
        let rows =
            definitions::<dto::TypePage>(&catalog, &actor, DefinitionQuery::Types(request.kind))
                .await?;
        let found = rows
            .as_array()
            .ok_or("Invalid type page")?
            .iter()
            .find(|row| row["code"] == request.id);
        return Ok(json!({"allowed":found.is_some(),"definition":found,"principal":actor}));
    }
    if request.definition_write {
        use openmis_domain::authorization::{Action, authorize_definition};
        if request.kind != RecordKind::Datasets {
            return Err("The definition policy probe requires a dataset type".into());
        }
        let access = AccessDirectory::new(pool.clone(), project_authorization);
        let mut tx = pool
            .begin()
            .await
            .map_err(|_| "Cannot begin native policy read")?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| "Cannot protect native policy read")?;
        let context = access
            .current_in(&mut tx, &actor)
            .await
            .map_err(|_| "Native policy principal lookup failed")?
            .ok_or("Native policy principal missing")?;
        let definition = openmis_compatibility::openbis_7_0::definitions::entity_type_in(
            &mut tx,
            EntityKind::Dataset,
            &request.id,
        )
        .await
        .map_err(|_| "Native policy definition lookup failed")?
        .ok_or("Native policy definition missing")?;
        let allowed = authorize_definition(
            &context,
            Action::Write,
            definition.entity.internal,
            now.try_into().map_err(|_| "Fixture clock overflow")?,
        )
        .is_ok();
        tx.commit()
            .await
            .map_err(|_| "Cannot finish native policy read")?;
        return Ok(
            json!({"allowed":allowed,"principal":actor,"internal":definition.entity.internal,"scope":"definition authorization policy; no metadata mutation dispatched"}),
        );
    }
    let result = records
        .detail(
            &actor,
            now.try_into().map_err(|_| "Fixture clock overflow")?,
            request.kind,
            &request.id,
        )
        .await;
    match result {
        Ok(record) => Ok(json!({"allowed":true,"record":record,"principal":actor})),
        Err(openmis_compatibility::openbis_7_0::records::ReadError::NotFound) => {
            Ok(json!({"allowed":false,"principal":actor,"reason":"not_found_or_not_authorized"}))
        }
        Err(error) => Err(format!("Native authorization read failed: {error}")),
    }
}

pub(super) async fn snapshot(
    pool: PgPool,
    store: ControlStore,
    name: &str,
    project_authorization: bool,
) -> Result<Value, String> {
    let (actor, records, catalog) = services(pool, store, name, project_authorization).await?;
    let mut output = json!({"format":"openmis.native-adapter-observation/1","compatibility_certified":false,"records":{},"history":{},"relations":{},"definitions":{}});
    for kind in [
        RecordKind::Spaces,
        RecordKind::Projects,
        RecordKind::Collections,
        RecordKind::Objects,
        RecordKind::Datasets,
    ] {
        let mut cursor = None;
        let mut all = vec![];
        let mut complete = false;
        for _ in 0..64 {
            let page = records
                .entities(&actor, 0, kind, request(cursor))
                .await
                .map_err(|e| format!("Native {}: {e:?}", kind.name()))?;
            cursor = next(page.value.page);
            all.extend(page.value.items);
            if cursor.is_none() {
                complete = true;
                break;
            }
        }
        if !complete {
            return Err("Record snapshot exceeds page budget".into());
        }
        for entity in &all {
            let mut cursor = None;
            let mut history = vec![];
            let mut done = false;
            for _ in 0..64 {
                let page = records
                    .history(&actor, 0, kind, &entity.id.0, request(cursor))
                    .await
                    .map_err(|e| format!("Native history: {e:?}"))?;
                cursor = next(page.value.page);
                history.extend(page.value.items);
                if cursor.is_none() {
                    done = true;
                    break;
                }
            }
            if !done {
                return Err("History snapshot exceeds page budget".into());
            }
            output["history"][format!("{}:{}", kind.name(), entity.id.0)] =
                serde_json::to_value(history).map_err(|_| "Cannot encode history")?;
            let relation_kind = match kind {
                RecordKind::Objects => Some(EntityKind::Object),
                RecordKind::Collections => Some(EntityKind::Collection),
                RecordKind::Datasets => Some(EntityKind::Dataset),
                _ => None,
            };
            if let Some(relation_kind) = relation_kind {
                let mut cursor = None;
                let mut edges = vec![];
                let mut done = false;
                for _ in 0..64 {
                    let page = records
                        .relations(
                            &actor,
                            0,
                            Endpoint {
                                kind: relation_kind,
                                id: entity.id.0.clone(),
                            },
                            Direction::Both,
                            None,
                            request(cursor),
                        )
                        .await
                        .map_err(|e| format!("Native relations: {e:?}"))?;
                    cursor = next(page.value.page);
                    edges.extend(page.value.items);
                    if cursor.is_none() {
                        done = true;
                        break;
                    }
                }
                if !done {
                    return Err("Relation snapshot exceeds page budget".into());
                }
                output["relations"][format!("{}:{}", kind.name(), entity.id.0)] =
                    serde_json::to_value(edges).map_err(|_| "Cannot encode relations")?;
            }
        }
        output["records"][kind.name()] =
            serde_json::to_value(all).map_err(|_| "Cannot encode records")?;
    }
    for kind in [
        RecordKind::Collections,
        RecordKind::Objects,
        RecordKind::Datasets,
    ] {
        output["definitions"][kind.name()] =
            definitions::<dto::TypePage>(&catalog, &actor, DefinitionQuery::Types(kind)).await?;
    }
    output["definitions"]["properties"] =
        definitions::<dto::PropertyDefinitionPage>(&catalog, &actor, DefinitionQuery::Properties)
            .await?;
    let vocabularies =
        definitions::<dto::VocabularyPage>(&catalog, &actor, DefinitionQuery::Vocabularies).await?;
    for v in vocabularies.as_array().ok_or("Invalid vocabularies")? {
        let code = v["code"].as_str().ok_or("Invalid vocabulary code")?;
        if output["definitions"]["terms"].is_null() {
            output["definitions"]["terms"] = json!({});
        }
        output["definitions"]["terms"][code] = definitions::<dto::VocabularyTermPage>(
            &catalog,
            &actor,
            DefinitionQuery::Terms(code.into()),
        )
        .await?;
    }
    output["definitions"]["vocabularies"] = vocabularies;
    Ok(output)
}
