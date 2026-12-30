use crate::{app::Context, browser, records, transport::UiError};
use openmis_contracts::{dto, values::Nullable};
use std::collections::BTreeMap;
#[derive(Clone)]
pub(super) struct Target {
    pub initial: Option<dto::TransferTarget>,
    pub owner: dto::EntityRef,
    pub label: String,
    pub dataset: bool,
}
pub(super) async fn load(context: Context) -> Result<Target, UiError> {
    let page = browser::window()?
        .location()
        .href()
        .map_err(|_| UiError::Configuration)?;
    let url = url::Url::parse(&page).map_err(|_| UiError::Configuration)?;
    let mut query = BTreeMap::new();
    for (key, value) in url.query_pairs() {
        if !matches!(
            key.as_ref(),
            "mode" | "kind" | "owner" | "parent" | "file" | "revision"
        ) || value.is_empty()
            || value.len() > 512
            || query.insert(key.into_owned(), value.into_owned()).is_some()
        {
            return Err(UiError::Configuration);
        }
    }
    let get = |key: &str| {
        query
            .get(key)
            .map(String::as_str)
            .ok_or(UiError::Configuration)
    };
    if get("mode")? == "replace" {
        if query.len() != 3 {
            return Err(UiError::Configuration);
        }
        let file = context.client.get_entity_file(get("file")?).await?;
        if file.state != dto::EntityFileState::Active
            || file.kind != dto::EntityFileKind::File
            || file.revision.0 != get("revision")?
        {
            return Err(UiError::Protocol);
        }
        return Ok(Target {
            initial: Some(dto::TransferTarget::EntityFileReplacement {
                file_id: file.id,
                expected_revision: file.revision,
            }),
            owner: file.owner,
            label: format!("Replace content of {}", file.logical_path),
            dataset: false,
        });
    }
    let mode = get("mode")?;
    if !matches!(mode, "attach" | "dataset")
        || query.len() != 3 + usize::from(query.contains_key("parent"))
        || (mode == "dataset" && query.contains_key("parent"))
    {
        return Err(UiError::Configuration);
    }
    let kind = records::kind(get("kind")?)
        .filter(|k| matches!(k, dto::EntityKind::Objects | dto::EntityKind::Collections))
        .ok_or(UiError::Configuration)?;
    let record = context.client.get_entity(&kind, get("owner")?).await?;
    let owner = dto::EntityRef {
        kind,
        id: record.id,
    };
    let mut label = format!("{} · {}", record.code, owner.id.0);
    let parent = if let Some(id) = query.get("parent") {
        let file = context.client.get_entity_file(id).await?;
        if file.owner != owner
            || file.kind != dto::EntityFileKind::Directory
            || file.state != dto::EntityFileState::Active
        {
            return Err(UiError::Protocol);
        }
        label.push_str(&format!(" / {}", file.logical_path));
        Nullable::Value(file.id)
    } else {
        Nullable::Null
    };
    Ok(Target {
        initial: (mode == "attach").then(|| dto::TransferTarget::EntityFiles {
            owner: owner.clone(),
            parent_id: parent,
        }),
        owner,
        label,
        dataset: mode == "dataset",
    })
}
