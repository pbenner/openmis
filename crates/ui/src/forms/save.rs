//! Editing intent is separate from network receipts; recoverable errors never clear input.
use super::model::{FormModel, Input, InputMode};
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
use std::collections::BTreeMap;
#[cfg(target_arch = "wasm32")]
mod receipt;
#[cfg(target_arch = "wasm32")]
pub use receipt::{Feedback, Save};

pub type FieldErrors = BTreeMap<String, String>;
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    Create {
        kind: dto::EntityKind,
        input: dto::CreateEntityRequest,
    },
    Update {
        kind: dto::EntityKind,
        id: String,
        revision: String,
        input: dto::UpdateEntityRequest,
    },
}
impl Intent {
    pub fn operation(&self) -> &'static str {
        match self {
            Self::Create { .. } => "create_entity",
            Self::Update { .. } => "update_entity",
        }
    }
    pub fn result(&self, operation: &dto::Operation) -> Option<dto::Entity> {
        if operation.operation_id != self.operation()
            || operation.state != dto::OperationState::Completed
        {
            return None;
        }
        let Presence::Present(dto::OperationResult::Entity { value }) = &operation.result else {
            return None;
        };
        let valid = match self {
            Self::Create { kind, input } => {
                value.kind == *kind
                    && matches!((&input.type_code,&value.type_code),(Presence::Present(a),Presence::Present(Nullable::Value(b))) if a==b)
                    && match &input.code {
                        Presence::Present(code) => value.code == *code,
                        Presence::Missing => true,
                    }
            }
            Self::Update { kind, id, .. } => value.kind == *kind && value.id.0 == *id,
        };
        valid.then(|| (**value).clone())
    }
}
#[derive(Clone)]
pub struct Draft {
    pub model: FormModel,
    pub original: Option<dto::Entity>,
    pub code: String,
    pub placement: Option<dto::Placement>,
    pub inputs: BTreeMap<String, Input>,
}
impl Draft {
    pub fn new(model: FormModel, original: Option<dto::Entity>) -> Result<Self, &'static str> {
        if original.as_ref().is_some_and(|e| e.kind!=model.kind || !matches!(&e.type_code,Presence::Present(Nullable::Value(code)) if code==&model.type_code)) {
            return Err("This record does not match the selected type.");
        }
        let mut inputs = BTreeMap::new();
        for field in &model.fields {
            let value = original
                .as_ref()
                .and_then(|e| e.properties.0.get(&field.code))
                .cloned()
                .map(Presence::Present)
                .unwrap_or_default();
            let mut input = field.format_value(&value)?;
            if field.editable {
                input.mode = if original.is_none() && field.required {
                    InputMode::Value
                } else {
                    InputMode::Unchanged
                };
            }
            inputs.insert(field.code.clone(), input);
        }
        let placement = original.as_ref().and_then(|e| match &e.placement {
            Presence::Present(Nullable::Value(p)) => Some(p.clone()),
            _ => None,
        });
        let code = original
            .as_ref()
            .map(|e| e.code.clone())
            .unwrap_or_default();
        Ok(Self {
            model,
            original,
            code,
            placement,
            inputs,
        })
    }
    fn validated_properties(
        &self,
        errors: &mut FieldErrors,
    ) -> BTreeMap<String, Nullable<dto::PropertyValue>> {
        let mut properties = BTreeMap::new();
        for field in &self.model.fields {
            let original = self
                .original
                .as_ref()
                .and_then(|e| e.properties.0.get(&field.code));
            if !field.editable {
                continue;
            }
            let Some(input) = self.inputs.get(&field.code) else {
                errors.insert(
                    field.code.clone(),
                    "The field input is unavailable. Reload the form.".into(),
                );
                continue;
            };
            match field.parse_input(input) {
                Ok(value) => {
                    let resulting = match &value {
                        Presence::Missing => original,
                        Presence::Present(value) => Some(value),
                    };
                    if field.required && !matches!(resulting, Some(Nullable::Value(_))) {
                        errors.insert(field.code.clone(), "Enter the required information.".into());
                    }
                    if let Presence::Present(value) = value
                        && original != Some(&value)
                    {
                        properties.insert(field.code.clone(), value);
                    }
                }
                Err(message) => {
                    errors.insert(field.code.clone(), message.into());
                }
            }
        }
        properties
    }
    pub fn registration_target(
        &self,
        owner: dto::EntityRef,
        guided_supported: bool,
    ) -> Result<dto::TransferTarget, FieldErrors> {
        let mut errors = FieldErrors::new();
        let placement = match owner.kind {
            dto::EntityKind::Objects => Some(dto::PlacementKind::Object),
            dto::EntityKind::Collections => Some(dto::PlacementKind::Collection),
            _ => None,
        };
        if self.original.is_some()
            || self.model.kind != dto::EntityKind::Datasets
            || !placement.is_some_and(|p| self.model.placements.contains(&p))
        {
            errors.insert(
                "_form".into(),
                "Choose an allowed dataset owner and type.".into(),
            );
        }
        if self.model.process_context.is_some() && !guided_supported {
            errors.insert(
                "_form".into(),
                "This server does not yet support guided dataset submissions.".into(),
            );
        }
        let properties = self.validated_properties(&mut errors);
        if !errors.is_empty() {
            return Err(errors);
        }
        Ok(dto::TransferTarget::DatasetRegistration {
            owner,
            type_code: self.model.type_code.clone(),
            properties: dto::Properties(properties),
            process_context: self
                .model
                .process_context
                .clone()
                .map(Presence::Present)
                .unwrap_or_default(),
        })
    }
    pub fn intent(&self, guided_supported: bool) -> Result<Intent, FieldErrors> {
        let mut errors = FieldErrors::new();
        if self.model.process_context.is_some() && !guided_supported {
            errors.insert(
                "_form".into(),
                "This server does not yet support guided record submissions.".into(),
            );
        }
        if self.original.is_none() && !self.model.generated_code && self.code.is_empty() {
            errors.insert("_code".into(), "Enter a record code.".into());
        }
        if self.original.as_ref().is_some_and(|e| e.code != self.code) {
            errors.insert(
                "_code".into(),
                "The code of this record cannot be changed here.".into(),
            );
        }
        let placement = self.placement.as_ref().filter(|p| {
            self.model.placements.contains(&p.kind)
                && if p.kind == dto::PlacementKind::Shared {
                    p.parent_id.is_missing()
                } else {
                    matches!(&p.parent_id,Presence::Present(id) if !id.0.is_empty())
                }
        });
        if placement.is_none() {
            errors.insert(
                "_placement".into(),
                "Choose an accessible destination for this record.".into(),
            );
        }
        let properties = self.validated_properties(&mut errors);
        if !errors.is_empty() {
            return Err(errors);
        }
        let context = self
            .model
            .process_context
            .clone()
            .map(Presence::Present)
            .unwrap_or_default();
        match &self.original {
            None => Ok(Intent::Create {
                kind: self.model.kind.clone(),
                input: dto::CreateEntityRequest {
                    code: if self.model.generated_code && self.code.is_empty() {
                        Presence::Missing
                    } else {
                        Presence::Present(self.code.clone())
                    },
                    type_code: Presence::Present(self.model.type_code.clone()),
                    description: Presence::Missing,
                    placement: self
                        .placement
                        .clone()
                        .map(Presence::Present)
                        .unwrap_or_default(),
                    properties: Presence::Present(dto::Properties(properties)),
                    metadata: Presence::Missing,
                    process_context: context,
                },
            }),
            Some(original) => {
                let unchanged = matches!(&original.placement,Presence::Present(Nullable::Value(p)) if Some(p)==self.placement.as_ref());
                if unchanged && properties.is_empty() {
                    return Err(BTreeMap::from([(
                        "_form".into(),
                        "There are no record changes to save.".into(),
                    )]));
                }
                Ok(Intent::Update {
                    kind: self.model.kind.clone(),
                    id: original.id.0.clone(),
                    revision: original.revision.0.clone(),
                    input: dto::UpdateEntityRequest {
                        code: Presence::Missing,
                        description: Presence::Missing,
                        placement: if unchanged {
                            Presence::Missing
                        } else {
                            self.placement
                                .clone()
                                .map(Presence::Present)
                                .unwrap_or_default()
                        },
                        properties: if properties.is_empty() {
                            Presence::Missing
                        } else {
                            Presence::Present(dto::Properties(properties))
                        },
                        metadata: Presence::Missing,
                        process_context: context,
                    },
                })
            }
        }
    }
}
/// Display only known authorized field targets; every other error remains in the summary.
pub fn problem_fields(problem: &dto::Problem, model: &FormModel) -> FieldErrors {
    let mut errors = FieldErrors::new();
    for field in &problem.field_errors {
        let code = field
            .path
            .strip_prefix("/properties/")
            .map(|s| s.replace("~1", "/").replace("~0", "~"));
        let key = code
            .filter(|code| model.field(code).is_some_and(|f| f.visible))
            .unwrap_or_else(|| match field.path.as_str() {
                "/code" => "_code".into(),
                "/placement" => "_placement".into(),
                _ => "_form".into(),
            });
        errors
            .entry(key)
            .and_modify(|message: &mut String| {
                message.push(' ');
                message.push_str(&field.message);
            })
            .or_insert_with(|| field.message.clone());
    }
    errors
}
