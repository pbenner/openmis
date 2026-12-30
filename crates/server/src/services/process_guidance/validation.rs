use super::*;
use openmis_compatibility::openbis_7_0::{model_inspection, mutations::MutationError};
use openmis_domain::entities::values::Properties;

pub(super) fn workspace_error(error: MutationError) -> CoordinatorError {
    match error {
        MutationError::NotFound | MutationError::Forbidden => unavailable(),
        MutationError::Busy => CoordinatorError::Busy,
        _ => CoordinatorError::Unavailable,
    }
}
fn scope_matches(workspace: &process::Workspace, scope: &Resource, record: &Resource) -> bool {
    !record.is_internal
        && match workspace.kind.as_str() {
            "spaces" => scope.space_id.is_some() && scope.space_id == record.space_id,
            "projects" => {
                scope.project_id.is_some()
                    && scope.project_id == record.project_id
                    && scope.space_id == record.space_id
            }
            _ => false,
        }
}
fn required_missing<'a>(
    required: &'a BTreeMap<String, bool>,
    properties: &Properties,
) -> Vec<&'a str> {
    required
        .keys()
        .filter(|code| !properties.contains_key(*code))
        .map(String::as_str)
        .collect()
}
impl Observation {
    pub(crate) fn validate_staging(
        &self,
        scope: &Resource,
        properties: &Properties,
    ) -> Result<(), CoordinatorError> {
        if !scope_matches(&self.process.draft.workspace, &self.scopes[0], scope) {
            return Err(business("invalid_process_context"));
        }
        if !required_missing(&self.required, properties).is_empty() {
            return Err(business("validation_failed"));
        }
        Ok(())
    }
    pub(crate) async fn recheck(
        &self,
        c: &mut PgConnection,
        access: &AccessDirectory,
        actor: &str,
        max_bytes: usize,
    ) -> Result<(), CoordinatorError> {
        self.recheck_inner(c, access, actor, max_bytes, None).await
    }
    pub(crate) async fn recheck_staging(
        &self,
        c: &mut PgConnection,
        access: &AccessDirectory,
        actor: &str,
        max_bytes: usize,
        now: i64,
    ) -> Result<(), CoordinatorError> {
        self.recheck_inner(c, access, actor, max_bytes, Some(now))
            .await
    }
    async fn recheck_inner(
        &self,
        c: &mut PgConnection,
        access: &AccessDirectory,
        actor: &str,
        max_bytes: usize,
        staging: Option<i64>,
    ) -> Result<(), CoordinatorError> {
        for (workspace, scope) in [&self.process.draft.workspace, &self.head.draft.workspace]
            .into_iter()
            .zip(&self.scopes)
        {
            let kind = commands::kind(&workspace.kind).map_err(|_| unavailable())?;
            let actual = workspace_scope(c, access, actor, kind, &workspace.id, staging)
                .await
                .map_err(workspace_error)?;
            if &actual != scope {
                return Err(unavailable());
            }
        }
        if !model_inspection::guidance::compatible_in(c, &self.desired, max_bytes)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?
        {
            return Err(incompatible());
        }
        Ok(())
    }
    pub(crate) async fn restrict_field_feedback(
        &mut self,
        c: &mut PgConnection,
    ) -> Result<(), CoordinatorError> {
        let kind = match self.context.binding.kind {
            process::TypeKind::Objects => openmis_domain::metadata::definitions::EntityKind::Object,
            process::TypeKind::Collections => {
                openmis_domain::metadata::definitions::EntityKind::Collection
            }
            process::TypeKind::Datasets => {
                openmis_domain::metadata::definitions::EntityKind::Dataset
            }
        };
        let definition = openmis_compatibility::openbis_7_0::definitions::entity_type_in(
            c,
            kind,
            &self.context.binding.type_code,
        )
        .await
        .map_err(|_| CoordinatorError::Unavailable)?
        .ok_or_else(incompatible)?;
        for (code, visible) in &mut self.required {
            *visible &= definition
                .entity
                .assignments
                .iter()
                .find(|a| &a.definition.code == code)
                .is_some_and(|a| a.visible && a.editable);
        }
        Ok(())
    }
    pub(crate) fn missing_fields(
        &self,
        record: &CanonicalRecord,
    ) -> Result<Vec<openmis_coordination::process_submission::ValidationField>, CoordinatorError>
    {
        let properties = match record {
            CanonicalRecord::Object(r) => &r.entity.properties,
            CanonicalRecord::Collection(r) => &r.entity.properties,
            CanonicalRecord::Dataset(r) => &r.entity.properties,
            _ => return Err(business("invalid_process_context")),
        };
        Ok(required_missing(&self.required, properties)
            .into_iter()
            .map(
                |code| openmis_coordination::process_submission::ValidationField {
                    path: format!("/properties/{}", code.replace('~', "~0").replace('/', "~1")),
                    code: "required".into(),
                    message: "This field is required by the selected process.".into(),
                },
            )
            .collect())
    }
    pub(crate) fn field_visible(&self, path: &str) -> bool {
        let Some(code) = path.strip_prefix("/properties/") else {
            return false;
        };
        self.required
            .get(&code.replace("~1", "/").replace("~0", "~"))
            .copied()
            .unwrap_or(false)
    }
    pub(crate) fn validate_result(&self, record: &CanonicalRecord) -> Result<(), CoordinatorError> {
        let scope = match record {
            CanonicalRecord::Object(r) => &r.scope,
            CanonicalRecord::Collection(r) => &r.scope,
            CanonicalRecord::Dataset(r) => &r.scope,
            _ => return Err(business("invalid_process_context")),
        };
        if !scope_matches(&self.process.draft.workspace, &self.scopes[0], scope) {
            return Err(business("invalid_process_context"));
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use openmis_domain::entities::values::{Multiplicity, PropertyValue, ScalarValue};
    #[test]
    fn requirements_apply_to_resulting_values_including_unchanged_and_generated_values() {
        let required = BTreeMap::from([
            ("SOURCE".into(), true),
            ("NODE".into(), true),
            ("GENERATED".into(), false),
        ]);
        let integer = |value: &str| PropertyValue {
            native_datatype: "INTEGER".into(),
            multiplicity: Multiplicity::Single,
            values: vec![ScalarValue::Integer(value.into())],
        };
        let mut merged = Properties::from([
            ("SOURCE".into(), integer("9007199254740993")),
            ("NODE".into(), integer("0")),
            ("GENERATED".into(), integer("1")),
        ]);
        assert!(required_missing(&required, &merged).is_empty());
        merged.remove("NODE");
        assert_eq!(required_missing(&required, &merged), ["NODE"]);
        merged.remove("GENERATED");
        assert_eq!(required_missing(&required, &merged), ["GENERATED", "NODE"]);
    }
    #[test]
    fn workspace_scope_covers_nested_records_but_never_shared_or_sibling_placements() {
        let space = Resource {
            space_id: Some("11".into()),
            project_id: None,
            is_internal: false,
        };
        let project = Resource {
            space_id: Some("11".into()),
            project_id: Some("21".into()),
            is_internal: false,
        };
        let sibling = Resource {
            space_id: Some("11".into()),
            project_id: Some("22".into()),
            is_internal: false,
        };
        let shared = Resource {
            space_id: None,
            project_id: None,
            is_internal: false,
        };
        let space_workspace = process::Workspace {
            kind: "spaces".into(),
            id: "LAB".into(),
        };
        let project_workspace = process::Workspace {
            kind: "projects".into(),
            id: "opaque-project".into(),
        };
        assert!(scope_matches(&space_workspace, &space, &project));
        assert!(scope_matches(&space_workspace, &space, &sibling));
        assert!(!scope_matches(&space_workspace, &space, &shared));
        assert!(scope_matches(&project_workspace, &project, &project));
        assert!(!scope_matches(&project_workspace, &project, &sibling));
        assert!(!scope_matches(&project_workspace, &project, &space));
    }
}
