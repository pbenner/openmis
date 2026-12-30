use crate::{
    app::Context,
    browser,
    components::receipt::{Mutation, Receipt},
    processes,
    transport::{Client, UiError},
};
use leptos::prelude::*;
use openmis_contracts::{dto, values::Presence};
use std::{future::Future, pin::Pin};
#[derive(Clone)]
pub enum Intent {
    Create(dto::ProcessDraftRequest),
    Update {
        id: String,
        revision: String,
        input: dto::ProcessDraftRequest,
    },
    Publish {
        id: String,
        revision: String,
        input: dto::ProcessDraftRequest,
    },
}
impl Intent {
    fn operation(&self) -> &'static str {
        match self {
            Self::Create(_) => "create_process",
            Self::Update { .. } => "update_process",
            Self::Publish { .. } => "publish_process",
        }
    }
    fn input(&self) -> &dto::ProcessDraftRequest {
        match self {
            Self::Create(input) | Self::Update { input, .. } | Self::Publish { input, .. } => input,
        }
    }
    fn matches(&self, value: &dto::ProcessDefinition) -> bool {
        processes::draft(value) == *self.input()
            && match self {
                Self::Create(_) => value.state == dto::ProcessDefinitionState::Draft,
                Self::Update { id, .. } => {
                    value.id.0 == *id && value.state == dto::ProcessDefinitionState::Draft
                }
                Self::Publish { id, .. } => {
                    value.id.0 == *id && value.state == dto::ProcessDefinitionState::Published
                }
            }
    }
}

impl Mutation for Intent {
    type Output = dto::ProcessDefinition;
    fn operation(&self) -> &'static str {
        self.operation()
    }
    fn send(
        &self,
        client: Client,
        key: String,
    ) -> Pin<Box<dyn Future<Output = Result<dto::Operation, UiError>>>> {
        let intent = self.clone();
        Box::pin(async move {
            match intent {
                Self::Create(input) => client.create_process(&key, &input).await,
                Self::Update {
                    id,
                    revision,
                    input,
                } => client.update_process(&id, &key, &revision, &input).await,
                Self::Publish { id, revision, .. } => {
                    client.publish_process(&id, &key, &revision).await
                }
            }
        })
    }
    fn accepted(&self, operation: &dto::Operation) -> Option<Self::Output> {
        match &operation.result {
            Presence::Present(dto::OperationResult::Process { value }) if self.matches(value) => {
                Some((**value).clone())
            }
            _ => None,
        }
    }
    fn message(&self, value: &Self::Output) -> String {
        if value.state == dto::ProcessDefinitionState::Published {
            "Process published."
        } else {
            "Draft saved."
        }
        .into()
    }
}
#[derive(Clone)]
pub(super) struct Save {
    receipt: Receipt<Intent>,
    record: RwSignal<Option<dto::ProcessDefinition>>,
}
impl Save {
    pub fn new(record: RwSignal<Option<dto::ProcessDefinition>>) -> Self {
        let receipt = Receipt::new(move |value: dto::ProcessDefinition| {
            if record.with_untracked(|r| r.is_none()) {
                let _ = browser::replace_path(&processes::link(&value.id.0, None));
            }
            record.set(Some(value));
        });
        Self { receipt, record }
    }
    pub fn locked(&self) -> bool {
        self.receipt.locked()
    }
    pub fn submit(
        &self,
        context: Context,
        generation: u64,
        input: dto::ProcessDraftRequest,
        publish: bool,
    ) {
        if self.locked() {
            return;
        }
        if let Some(message) = processes::validation_message(&input) {
            self.receipt.error.set(Some(message.into()));
            return;
        }
        let intent = match self.record.get_untracked() {
            Some(record) if publish => {
                if !processes::publication_ready(Some(&record), &input) {
                    self.receipt.error.set(Some(
                        "Save a draft using approved definitions before publishing.".into(),
                    ));
                    return;
                }
                Intent::Publish {
                    id: record.id.0,
                    revision: record.revision.0,
                    input,
                }
            }
            Some(record) => Intent::Update {
                id: record.id.0,
                revision: record.revision.0,
                input,
            },
            None if !publish => Intent::Create(input),
            None => return,
        };
        self.receipt.submit(context, generation, intent);
    }
}
#[component]
pub(super) fn Feedback(
    form: Save,
    context: Context,
    generation: u64,
    dirty: Signal<bool>,
) -> impl IntoView {
    view! {<crate::components::receipt::Feedback form=form.receipt context=context generation=generation dirty=dirty/>}
}
