use crate::{
    app::Context,
    components::receipt::{Feedback, Mutation, Receipt},
    lifecycle::{Action, Command, Outcome},
    state::ReadySession,
    transport::{Client, UiError},
};
use leptos::prelude::*;
use openmis_contracts::dto;
use std::{future::Future, pin::Pin};

impl Mutation for Command {
    type Output = Outcome;
    fn pending_label(&self) -> &'static str {
        "Lifecycle request"
    }
    fn operation(&self) -> &'static str {
        Command::operation(self)
    }
    fn send(
        &self,
        client: Client,
        key: String,
    ) -> Pin<Box<dyn Future<Output = Result<dto::Operation, UiError>>>> {
        let intent = self.clone();
        Box::pin(async move { Command::send(&intent, &client, &key).await })
    }
    fn accepted(&self, operation: &dto::Operation) -> Option<Outcome> {
        Command::accepted(self, operation)
    }
    fn message(&self, value: &Outcome) -> String {
        value.message()
    }
}

#[component]
pub fn Lifecycle(
    record: dto::Entity,
    ready: ReadySession,
    context: Context,
    generation: u64,
    completed: Callback<String>,
) -> impl IntoView {
    if ready.capabilities.write_mode != dto::CapabilitiesWriteMode::Enabled {
        return ().into_any();
    }
    let actions: Vec<_> = [
        Action::Delete,
        Action::Restore,
        Action::Archive,
        Action::Unarchive,
    ]
    .into_iter()
    .filter(|action| {
        ready.supports(action.operation()) && Command::new(record.clone(), *action).is_ok()
    })
    .collect();
    if actions.is_empty() {
        return ().into_any();
    }
    let action = RwSignal::new(actions[0]);
    let confirmed = RwSignal::new(false);
    let record = StoredValue::new(record);
    let receipt = Receipt::<Command>::new(move |result| completed.run(result.message()));
    let locked = receipt.clone();
    let disabled = Signal::derive(move || locked.locked());
    let submit = receipt.clone();
    let sending = context.clone();
    let choices = StoredValue::new(actions.clone());
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if disabled.get_untracked() || !confirmed.get_untracked() {
            return;
        }
        let action = action.get_untracked();
        if !choices.with_value(|choices| choices.contains(&action)) {
            return;
        }
        if let Ok(command) = Command::new(record.get_value(), action) {
            submit.submit(sending.clone(), generation, command);
        }
    };
    view! {<section class="panel record-lifecycle"><h2>"Record lifecycle"</h2><form on:submit=submit><fieldset disabled=move||disabled.get()><legend>"Choose an action"</legend>
        {actions.into_iter().map(|choice|view!{<label><input type="radio" name="record-lifecycle-action" checked=move||action.get()==choice on:change=move|_|{action.set(choice);confirmed.set(false);}/>{choice.label()}</label>}).collect_view()}
        <p class="notice">{move||Command::new(record.get_value(),action.get()).map(|command|command.consequences()).unwrap_or("Reload this record before choosing an action.")}</p>
        <label><input type="checkbox" checked=move||confirmed.get() on:change=move|event|confirmed.set(event_target_checked(&event))/>"I have reviewed the consequences for this record and its related records."</label>
        <button type="submit" disabled=move||disabled.get()||!confirmed.get()>{move||action.get().label()}</button>
        </fieldset></form><Feedback form=receipt context=context generation=generation dirty=Signal::derive(||false) status_label="Refresh lifecycle status"/>
    </section>}.into_any()
}
