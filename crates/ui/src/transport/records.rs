//! Public native record and definition operations; no direct native-storage access.
use super::*;

pub fn entity_kind(kind: &dto::EntityKind) -> &'static str {
    match kind {
        dto::EntityKind::Spaces => "spaces",
        dto::EntityKind::Projects => "projects",
        dto::EntityKind::Collections => "collections",
        dto::EntityKind::Objects => "objects",
        dto::EntityKind::Datasets => "datasets",
    }
}
#[derive(Default)]
pub struct EntityQuery<'a> {
    pub cursor: Option<&'a str>,
    pub query: Option<&'a str>,
    pub type_code: Option<&'a str>,
    pub location: Option<&'a str>,
}
impl Client {
    pub async fn delete_entity(
        &self,
        kind: &dto::EntityKind,
        id: &str,
        key: &str,
        revision: &str,
    ) -> Result<dto::Operation, UiError> {
        self.management_body(
            "DELETE",
            &["entities", entity_kind(kind), id],
            key,
            Some(revision),
            None,
        )
        .await
    }
    pub async fn restore_entity(
        &self,
        kind: &dto::EntityKind,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::RestoreEntityRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request(
            "POST",
            &["entities", entity_kind(kind), id, "restore"],
            key,
            Some(revision),
            input,
        )
        .await
    }
    pub async fn change_entity_lifecycle(
        &self,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::LifecycleRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request(
            "POST",
            &["entities", "datasets", id, "lifecycle"],
            key,
            Some(revision),
            input,
        )
        .await
    }
    pub async fn list_entities(
        &self,
        kind: &dto::EntityKind,
        query: EntityQuery<'_>,
    ) -> Result<dto::EntityPage, UiError> {
        let mut params = vec![("limit", "25")];
        for (name, value) in [
            ("cursor", query.cursor),
            ("query", query.query),
            ("type_code", query.type_code),
            ("location", query.location),
        ] {
            if let Some(value) = value {
                params.push((name, value));
            }
        }
        self.get(&["entities", entity_kind(kind)], &params).await
    }
    pub async fn get_entity(
        &self,
        kind: &dto::EntityKind,
        id: &str,
    ) -> Result<dto::Entity, UiError> {
        self.get(&["entities", entity_kind(kind), id], &[]).await
    }
    pub async fn list_entity_types(
        &self,
        kind: &dto::EntityKind,
        cursor: Option<&str>,
    ) -> Result<dto::TypePage, UiError> {
        let mut query = vec![("limit", "25")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        self.get(&["types", entity_kind(kind)], &query).await
    }
    pub async fn get_entity_type(
        &self,
        kind: &dto::EntityKind,
        code: &str,
    ) -> Result<dto::EntityType, UiError> {
        self.get(&["types", entity_kind(kind), code], &[]).await
    }
    pub async fn get_property_definition(
        &self,
        code: &str,
    ) -> Result<dto::PropertyDefinition, UiError> {
        self.get(&["property-definitions", code], &[]).await
    }
    pub async fn list_vocabulary_terms(
        &self,
        code: &str,
        cursor: Option<&str>,
    ) -> Result<dto::VocabularyTermPage, UiError> {
        let mut query = vec![("limit", "25")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        self.get(&["vocabularies", code, "terms"], &query).await
    }
    pub async fn create_entity(
        &self,
        kind: &dto::EntityKind,
        key: &str,
        input: &dto::CreateEntityRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("POST", &["entities", entity_kind(kind)], key, None, input)
            .await
    }
    pub async fn update_entity(
        &self,
        kind: &dto::EntityKind,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::UpdateEntityRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request(
            "PATCH",
            &["entities", entity_kind(kind), id],
            key,
            Some(revision),
            input,
        )
        .await
    }
}

impl Client {
    pub async fn list_relations(
        &self,
        kind: &dto::EntityKind,
        id: &str,
        cursor: Option<&str>,
    ) -> Result<dto::RelationPage, UiError> {
        let mut query = vec![("limit", "25"), ("direction", "both")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        self.get(&["entities", entity_kind(kind), id, "relations"], &query)
            .await
    }
    pub async fn create_relation(
        &self,
        key: &str,
        input: &dto::CreateRelationRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("POST", &["relations"], key, None, input)
            .await
    }
}
