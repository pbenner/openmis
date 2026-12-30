//! Read-only fixture observations from the production query parser and evaluator.
use super::settings::{Action, Settings};
use openmis_contracts::{Wire, dto};
use openmis_domain::search::{Field, Record, Schema, ValueType};
use openmis_server::search::{PreparedQuery, wire};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Case {
    request: Value,
    properties: BTreeMap<String, Value>,
}

pub(super) async fn evaluate(settings: &Settings, base: &Path) -> Result<Value, String> {
    let Action::SearchEvaluate { schema, cases } = &settings.action else {
        return Err("Search evaluation settings required".into());
    };
    if schema.is_empty() || schema.len() > 64 || cases.is_empty() || cases.len() > 64 {
        return Err("Bounded search evaluation inputs required".into());
    }
    let store = settings.core.store(base).await?;
    store.close().await;
    let schema = Schema::new(schema.clone()).map_err(|_| "Invalid fixture schema")?;
    let mut observations = BTreeMap::new();
    for (name, case) in cases {
        let query = dto::SearchRequest::from_json(&case.request.to_string())
            .map_err(|_| "Invalid fixture wire request")?;
        let input = json!({"schema":schema.properties(),"request":case.request,"properties":case.properties});
        let query = match PreparedQuery::new(&query, &schema) {
            Ok(query) => query,
            Err(error) => {
                observations.insert(name, json!({"input":input,"status":422,"query_executed":false,"validation_error":format!("{error:?}")}));
                continue;
            }
        };
        let fields = case
            .properties
            .iter()
            .map(|(code, value)| {
                let value = if value.is_null() {
                    openmis_domain::search::Value::Null
                } else {
                    let property = dto::PropertyValue::from_json(&value.to_string())
                        .map_err(|_| "Invalid fixture property value")?;
                    wire::property(&property).map_err(|_| "Invalid fixture property conversion")?
                };
                Ok((Field::Property(code.clone()), value))
            })
            .collect::<Result<BTreeMap<_, _>, String>>()?;
        let record = Record::new("search-fixture".into(), "objects".into(), fields)
            .map_err(|_| "Invalid fixture search record")?;
        let matched = query
            .matches(&record)
            .map_err(|_| "Fixture evaluation failed")?;
        observations.insert(name, json!({"input":input,"matched":matched}));
    }
    Ok(json!({"predicate_origin":"rust-domain","cases":observations}))
}

pub(super) type Definitions = BTreeMap<String, ValueType>;

pub(super) async fn foreign_cursor(settings: &Settings, base: &Path) -> Result<Value, String> {
    use openmis_server::search::cursor::{CursorError, Cursors};
    let Action::SearchForeignCursor { request, token } = &settings.action else {
        return Err("Foreign cursor settings required".into());
    };
    let context = super::services::Context::open(&settings.core, base).await?;
    let actor = context
        .access
        .by_name("fixture_admin")
        .await
        .map_err(|_| "Fixture principal lookup failed")?
        .ok_or("Fixture principal missing")?;
    let request = dto::SearchRequest::from_json(&request.to_string())
        .map_err(|_| "Invalid fixture cursor request")?;
    let binding =
        PreparedQuery::request_binding(&request).map_err(|_| "Invalid fixture cursor binding")?;
    let generation = context
        .store
        .search_generation()
        .await
        .map_err(|_| "Fixture search generation unavailable")?
        .ok_or("Fixture search generation missing")?;
    let local = Cursors::new(context.store.clone(), settings.core.installation.clone())
        .map_err(|_| "Invalid fixture installation")?;
    local
        .restore_binding(&actor.identity.id, &binding, &generation, token)
        .await
        .map_err(|_| "Original cursor must resolve in its own installation")?;
    let foreign = Cursors::new(
        context.store.clone(),
        format!("{}-foreign", settings.core.installation),
    )
    .map_err(|_| "Invalid alternate fixture installation")?;
    let result = foreign
        .restore_binding(&actor.identity.id, &binding, &generation, token)
        .await;
    if result != Err(CursorError::Invalid) {
        return Err("Foreign installation did not reject the otherwise valid cursor".into());
    }
    Ok(
        json!({"origin":"rust-control-cursor-validator","original_scope_valid":true,"validation_error":"Invalid","status":400,"items":[]}),
    )
}
