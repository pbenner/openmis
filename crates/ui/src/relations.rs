//! Relationship presentation/preflight; the server rechecks native authorization and graph rules.
use crate::forms::model::FormModel;
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
pub fn request(
    source: &dto::Entity,
    target: &dto::Entity,
    kind: dto::RelationKind,
    property: Option<&str>,
    model: Option<&FormModel>,
) -> Result<dto::CreateRelationRequest, &'static str> {
    if !matches!(
        source.kind,
        dto::EntityKind::Collections | dto::EntityKind::Objects | dto::EntityKind::Datasets
    ) {
        return Err("This record kind does not support research relationships.");
    }
    match kind {
        dto::RelationKind::ParentChild => {
            if property.is_some()
                || source.kind != target.kind
                || !matches!(
                    source.kind,
                    dto::EntityKind::Objects | dto::EntityKind::Datasets
                )
            {
                return Err(
                    "Parent and child must be objects of the same kind or datasets of the same kind.",
                );
            }
            if source.id == target.id {
                return Err("A record cannot be its own parent.");
            }
        }
        dto::RelationKind::SemanticReference => {
            let model =
                model.ok_or("Load the record's metadata definition before linking a property.")?;
            if model.kind != source.kind
                || !matches!(&source.type_code,Presence::Present(Nullable::Value(code)) if code==&model.type_code)
            {
                return Err("The reference definition differs from this record.");
            }
            let field = property
                .and_then(|code| model.field(code))
                .filter(|f| f.editable && f.visible && f.scalar_kind == "object")
                .ok_or("Choose an editable reference property.")?;
            if target.kind!=dto::EntityKind::Objects||field.reference_type.as_ref().is_some_and(|code|!matches!(&target.type_code,Presence::Present(Nullable::Value(actual)) if actual==code)){return Err("Choose an object of the property's declared target type.");}
        }
    }
    Ok(dto::CreateRelationRequest {
        kind,
        source: dto::EntityRef {
            kind: source.kind.clone(),
            id: source.id.clone(),
        },
        target: dto::EntityRef {
            kind: target.kind.clone(),
            id: target.id.clone(),
        },
        property_code: property
            .map(|p| Presence::Present(p.into()))
            .unwrap_or_default(),
    })
}
pub fn label(kind: &dto::RelationKind) -> &'static str {
    match kind {
        dto::RelationKind::SemanticReference => "Metadata reference",
        dto::RelationKind::ParentChild => "Parent / child",
    }
}
pub fn with_return(href: &str, source: &dto::EntityRef) -> String {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair(
            "from_kind",
            crate::transport::records::entity_kind(&source.kind),
        )
        .append_pair("from_id", &source.id.0)
        .finish();
    format!("{href}?{query}")
}
pub fn return_link(query: &str) -> Option<String> {
    if query.len() > 2048 {
        return None;
    }
    let mut kind = None;
    let mut id = None;
    for (name, value) in url::form_urlencoded::parse(query.trim_start_matches('?').as_bytes()) {
        match name.as_ref() {
            "from_kind" if kind.is_none() => kind = crate::records::kind(&value),
            "from_id"
                if id.is_none()
                    && !value.is_empty()
                    && value.len() <= 512
                    && !value.contains('\0') =>
            {
                id = Some(value.into_owned())
            }
            _ => return None,
        }
    }
    Some(crate::records::link(&kind?, &id?))
}
