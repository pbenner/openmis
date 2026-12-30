use super::PlacementPicker;
use crate::{
    app::Context,
    components::receipt::{Mutation, Receipt},
    records,
    transport::{Client, UiError},
};
use leptos::prelude::*;
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
use std::{future::Future, pin::Pin};
#[derive(Clone)]
struct Create {
    kind: dto::EntityKind,
    input: dto::CreateEntityRequest,
}
impl Mutation for Create {
    type Output = dto::Entity;
    fn operation(&self) -> &'static str {
        "create_entity"
    }
    fn send(
        &self,
        client: Client,
        key: String,
    ) -> Pin<Box<dyn Future<Output = Result<dto::Operation, UiError>>>> {
        let saved = self.clone();
        Box::pin(async move { client.create_entity(&saved.kind, &key, &saved.input).await })
    }
    fn accepted(&self, operation: &dto::Operation) -> Option<dto::Entity> {
        match &operation.result {
            Presence::Present(dto::OperationResult::Entity { value })
                if value.kind == self.kind
                    && self.input.code == Presence::Present(value.code.clone()) =>
            {
                Some((**value).clone())
            }
            _ => None,
        }
    }
    fn message(&self, _: &dto::Entity) -> String {
        "Workspace created.".into()
    }
}
#[component]
pub(super) fn CreateWorkspace(
    context: Context,
    generation: u64,
    refreshed: Callback<()>,
) -> impl IntoView {
    let kind = RwSignal::new(dto::EntityKind::Spaces);
    let code = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let placement = RwSignal::new(None::<dto::Placement>);
    let created = RwSignal::new(None::<dto::Entity>);
    let receipt = Receipt::<Create>::new(move |record| {
        created.set(Some(record));
        refreshed.run(());
    });
    let locked = receipt.clone();
    let disabled = Signal::derive(move || locked.locked());
    let submit = receipt.clone();
    let submit_context = context.clone();
    let error = receipt.error;
    let creating = context.clone();
    view! {<section class="panel"><h2>"Create a space or project"</h2><p>"A space holds projects and shared research within that space. A project belongs to one space. Your permissions are checked when saving."</p>
        <form on:submit=move|event|{
            event.prevent_default();if submit.locked(){return;}
            if code.get_untracked().is_empty(){error.set(Some("Enter a workspace code.".into()));return;}
            if kind.get_untracked()==dto::EntityKind::Projects && placement.get_untracked().is_none(){error.set(Some("Choose a space for the project.".into()));return;}
            let input=dto::CreateEntityRequest{code:Presence::Present(code.get_untracked()),type_code:Presence::Missing,description:Presence::Present(Nullable::Value(description.get_untracked())),placement:if kind.get_untracked()==dto::EntityKind::Projects{placement.get_untracked().map(Presence::Present).unwrap_or_default()}else{Presence::Missing},properties:Presence::Missing,metadata:Presence::Missing,process_context:Presence::Missing};
            submit.submit(submit_context.clone(),generation,Create{kind:kind.get_untracked(),input});
        }><fieldset disabled=move||disabled.get()><div class="management-form">
            <label for="workspace-create-kind">"Workspace kind"</label><select id="workspace-create-kind" prop:value=move||crate::transport::records::entity_kind(&kind.get()) on:change=move|e|{match event_target_value(&e).as_str(){"spaces"=>kind.set(dto::EntityKind::Spaces),"projects"=>kind.set(dto::EntityKind::Projects),_=>{}}}>
                <option value="spaces">"Space"</option><option value="projects">"Project"</option>
            </select>
            <label for="workspace-create-code">"Workspace code"</label><input id="workspace-create-code" prop:value=move||code.get() on:input=move|e|code.set(event_target_value(&e)) required/>
            <label for="workspace-create-description">"Workspace description"</label><textarea id="workspace-create-description" prop:value=move||description.get() on:input=move|e|description.set(event_target_value(&e))></textarea>
        </div><Show when=move||kind.get()==dto::EntityKind::Projects><PlacementPicker options=vec![dto::PlacementKind::Space] value=placement disabled=disabled context=creating.clone() generation=generation/></Show>
            <button type="submit">"Create workspace"</button></fieldset></form>
        <crate::components::receipt::Feedback form=receipt context=context generation=generation dirty=Signal::derive(move||created.with(|r|r.as_ref().is_some_and(|r|r.code!=code.get())))/>
        {move||created.get().map(|record|view!{<p><a href=records::link(&record.kind,&record.id.0)>"View created workspace"</a></p>})}
    </section>}
}
