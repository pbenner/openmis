//! Shared durable-form state. Uncertain replies retain the exact key and payload.
use crate::{
    app::Context,
    browser,
    management::{operation_link, uncertain},
};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::dto;
#[derive(Clone)]
pub(super) enum Intent {
    Assessment(dto::CompatibilityAssessmentRequest),
    Create(dto::CreateHandoverRequest),
    Update {
        id: String,
        revision: String,
        input: dto::UpdateHandoverRequest,
    },
}
#[derive(Clone)]
pub(super) struct Saved {
    key: String,
    intent: Intent,
}
#[derive(Clone, Copy)]
pub(super) struct Form {
    pub busy: RwSignal<bool>,
    pub pending: RwSignal<Option<Saved>>,
    pub message: RwSignal<Option<String>>,
}
impl Form {
    pub fn new() -> Self {
        Self {
            busy: RwSignal::new(false),
            pending: RwSignal::new(None),
            message: RwSignal::new(None),
        }
    }
    pub fn disabled(self) -> bool {
        self.busy.get() || self.pending.get().is_some()
    }
    pub fn submit(self, context: Context, generation: u64, intent: Intent) {
        if self.busy.get_untracked() || self.pending.get_untracked().is_some() {
            return;
        }
        let key = match browser::random_key() {
            Ok(key) => key,
            Err(e) => {
                self.message.set(Some(e.message().into()));
                return;
            }
        };
        let saved = Saved { key, intent };
        self.pending.set(Some(saved.clone()));
        self.send(context, generation, saved);
    }
    fn send(self, context: Context, generation: u64, saved: Saved) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.message.set(None);
        spawn_local(async move {
            let result = match &saved.intent {
                Intent::Assessment(input) => {
                    context
                        .client
                        .create_compatibility_assessment(&saved.key, input)
                        .await
                }
                Intent::Create(input) => context.client.create_handover(&saved.key, input).await,
                Intent::Update {
                    id,
                    revision,
                    input,
                } => {
                    context
                        .client
                        .update_handover(id, &saved.key, revision, input)
                        .await
                }
            };
            if !context.current(generation) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(operation) => {
                    self.pending.set(None);
                    if let Err(error) = browser::navigate(&operation_link(&operation.id.0)) {
                        self.message.set(Some(error.message().into()));
                    }
                }
                Err(error) if error.unauthenticated() => context.expired(),
                Err(error) => {
                    if uncertain(&error) {
                        self.message.set(Some(format!("{} Request status is unknown. Retry the same request, or check Operations before submitting anything else.",error.message())));
                    } else {
                        self.pending.set(None);
                        self.message.set(Some(format!(
                            "{} Refresh the current state before trying again.",
                            error.message()
                        )));
                    }
                }
            }
        });
    }
}
#[component]
pub(super) fn RequestFeedback(form: Form, context: Context, generation: u64) -> impl IntoView {
    view! {
        {move||form.message.get().map(|message|view!{<p class="notice" role="status" aria-live="polite">{message}</p>})}
        <Show when=move||form.pending.get().is_some()&&!form.busy.get()>
            <div class="toolbar"><button on:click={let context=context.clone();move|_|if let Some(saved)=form.pending.get_untracked(){form.send(context.clone(),generation,saved);}}>"Retry the same request"</button><a href="/operations">"Check operations"</a></div>
        </Show>
        <Show when=move||form.busy.get()><p role="status" aria-live="polite">"Saving request…"</p></Show>
    }
}
