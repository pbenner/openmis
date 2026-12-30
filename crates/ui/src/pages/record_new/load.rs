use crate::{
    forms::{model::FormModel, save::Draft},
    transport::{Client, UiError},
};
use openmis_contracts::dto;
pub(crate) async fn form(
    client: Client,
    kind: dto::EntityKind,
    code: String,
    initial: Option<dto::Entity>,
) -> Result<Draft, UiError> {
    guided_form(client, kind, code, initial, None).await
}
pub(crate) async fn guided_form(
    client: Client,
    kind: dto::EntityKind,
    code: String,
    initial: Option<dto::Entity>,
    context: Option<dto::ProcessSubmissionContext>,
) -> Result<Draft, UiError> {
    let definition = client.get_entity_type(&kind, &code).await?;
    if definition.kind != kind || definition.code != code {
        return Err(UiError::Protocol);
    }
    let mut properties = Vec::with_capacity(definition.assignments.len());
    for assignment in &definition.assignments {
        let property = client
            .get_property_definition(&assignment.property_code)
            .await?;
        if property.code != assignment.property_code {
            return Err(UiError::Protocol);
        }
        properties.push(property);
    }
    let latest = client.get_entity_type(&kind, &code).await?;
    if latest != definition {
        return Err(UiError::Problem(Box::new(dto::Problem{r#type:"about:blank".into(),title:"Definition changed".into(),status:409.into(),detail:"The type changed while the form was loading. Reload it to use the current definition.".into(),code:"definition_changed".into(),trace_id:"client-observation".into(),field_errors:vec![],operation_id:Default::default(),current_revision:Default::default(),retryable:Default::default()})));
    }
    let mut metadata = crate::processes::Metadata::default();
    let process = if let Some(context) = &context {
        let process = client
            .get_process(&context.process_id.0, Some(&context.process_revision.0))
            .await?;
        openmis_contracts::process_context::select(&process, context, kind.clone(), &code)
            .map_err(|_| UiError::Protocol)?;
        for id in &process.schema_release_ids {
            let release = client.get_schema_release(&id.0).await?;
            if release.entry.id != *id {
                return Err(UiError::Protocol);
            }
            metadata
                .insert(std::sync::Arc::new(release))
                .map_err(|_| UiError::Protocol)?;
        }
        Some(process)
    } else {
        None
    };
    let guidance = process
        .as_ref()
        .zip(context.as_ref())
        .map(|(process, context)| crate::forms::model::Guidance {
            process,
            context,
            metadata: &metadata,
        });
    let model = FormModel::derive(&definition, &properties, guidance).map_err(|message| {
        UiError::Problem(Box::new(dto::Problem {
            r#type: "about:blank".into(),
            title: "Form unavailable".into(),
            status: 422.into(),
            detail: message.into(),
            code: "form_definition_unavailable".into(),
            trace_id: "client-observation".into(),
            field_errors: vec![],
            operation_id: Default::default(),
            current_revision: Default::default(),
            retryable: Default::default(),
        }))
    })?;
    Draft::new(model, initial).map_err(|_| UiError::Protocol)
}
