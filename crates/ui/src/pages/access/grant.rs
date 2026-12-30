use super::{mutation::Change, pickers::SubjectPicker};
use crate::{
    access::{Entry, grant_request},
    app::Context,
    components::{
        load::Load,
        receipt::{AccessRefresh, Feedback, Receipt},
    },
};
use leptos::prelude::*;
use openmis_contracts::{dto, values::Presence};
#[component]
pub(super) fn GrantForm(
    context: Context,
    generation: u64,
    completed: Callback<Option<Entry>>,
) -> impl IntoView {
    let receipt = Receipt::<Change>::new(move |v| completed.run(v));
    let error = receipt.error;
    let locked = receipt.clone();
    let disabled = Signal::derive(move || locked.locked());
    let submit = receipt.clone();
    let submitting = context.clone();
    let kind = RwSignal::new(dto::SubjectKind::Identity);
    let subject = RwSignal::new(String::new());
    let role = RwSignal::new(String::new());
    let scope = RwSignal::new(String::new());
    let placement = RwSignal::new(None::<dto::Placement>);
    let load = Load::<dto::RolePage>::new();
    let roles = load.data;
    let loading = context.clone();
    let cursor = RwSignal::new(None::<String>);
    let invalidate = use_context::<AccessRefresh>();
    Effect::new(move || {
        let client = loading.client.clone();
        let cursor = cursor.get();
        load.fetch(loading.clone(), generation, async move {
            client.list_roles(cursor.as_deref()).await
        });
    });
    Effect::new(move || {
        if roles.with(|value| matches!(value, Some(Err(crate::transport::UiError::Problem(p))) if matches!(p.status.as_u64(), Some(403 | 404)))) && let Some(callback) = invalidate {
            callback.0.run(());
        }
    });
    let subjects = context.clone();
    let destinations = context.clone();
    view! {<section class="panel"><h2>"Grant access"</h2><p>"Choose who receives the role and exactly where it applies. Installation-wide access includes every space and project."</p>
        <form on:submit=move|event|{event.prevent_default();if submit.locked(){return;}
            let selected=roles.get_untracked().and_then(Result::ok).and_then(|p|p.items.iter().find(|r|r.code==role.get_untracked()).cloned());
            let Some(selected)=selected else{error.set(Some("Choose a role from the available definitions.".into()));return;};
            let destination=placement.get_untracked().and_then(|p|match p.parent_id{Presence::Present(id)=>Some(id.0),Presence::Missing=>None}).unwrap_or_default();
            let request=match grant_request(dto::Subject{kind:kind.get_untracked(),id:dto::Id(subject.get_untracked())},&selected,&scope.get_untracked(),&destination){Ok(v)=>v,Err(e)=>{error.set(Some(e.into()));return;}};
            submit.submit(submitting.clone(),generation,Change::CreateGrant(request));
        }><fieldset disabled=move||disabled.get()><label for="access-subject-kind">"Grant recipient type"</label><select id="access-subject-kind" prop:value=move||if kind.get()==dto::SubjectKind::Identity{"identity"}else{"group"} on:change=move|e|{kind.set(if event_target_value(&e)=="group"{dto::SubjectKind::Group}else{dto::SubjectKind::Identity});subject.set(String::new());}><option value="identity">"Identity"</option><option value="group">"Group"</option></select>
        {move||view!{<SubjectPicker context=subjects.clone() generation=generation kind=kind.get() value=subject disabled=disabled label="Grant recipient"/>}}
        <label for="access-role">"Role"</label><select id="access-role" prop:value=move||role.get() on:change=move|e|{role.set(event_target_value(&e));scope.set(String::new());placement.set(None);} required><option value="">"Choose a role"</option>{move||roles.get().and_then(Result::ok).map(|p|p.items.iter().map(|r|view!{<option value=r.code.clone()>{format!("{} · {}",r.code,r.description)}</option>}).collect_view())}</select>
        {move||match roles.get(){None=>view!{<p role="status">"Loading roles…"</p>}.into_any(),Some(Err(e))=>view!{<p role="alert" class="error">{e.message().to_owned()}</p>}.into_any(),Some(Ok(p))=>{let next=match &p.page.next_cursor{openmis_contracts::values::Nullable::Value(v)=>Some(v.clone()),_=>None};view!{<button class="quiet" type="button" disabled=next.is_none() on:click=move|_|{cursor.set(next.clone());role.set(String::new());scope.set(String::new());placement.set(None);}>"Next role definitions"</button>}.into_any()}}}
        <label for="access-scope">"Grant scope"</label><select id="access-scope" prop:value=move||scope.get() on:change=move|e|{scope.set(event_target_value(&e));placement.set(None);} required><option value="">"Choose a scope"</option>{move||roles.get().and_then(Result::ok).and_then(|p|p.items.iter().find(|r|r.code==role.get()).cloned()).map(|r|r.supported_scopes.iter().map(|s|{let (value,label)=match s{dto::RoleDefinitionSupportedScopesItem::Instance=>("instance","Entire installation"),dto::RoleDefinitionSupportedScopesItem::Space=>("space","Selected space"),dto::RoleDefinitionSupportedScopesItem::Project=>("project","Selected project")};view!{<option value=value>{label}</option>}}).collect_view())}</select>
        {move||match scope.get().as_str(){"space"=>view!{<crate::pages::workspace::PlacementPicker context=destinations.clone() generation=generation options=vec![dto::PlacementKind::Space] value=placement disabled=disabled/>}.into_any(),"project"=>view!{<crate::pages::workspace::PlacementPicker context=destinations.clone() generation=generation options=vec![dto::PlacementKind::Project] value=placement disabled=disabled/>}.into_any(),"instance"=>view!{<p class="notice">"This grant applies to the entire installation."</p>}.into_any(),_=>().into_any()}}
        <button type="submit">"Grant access"</button></fieldset></form><Feedback form=receipt context=context generation=generation dirty=Signal::derive(||false)/>
    </section>}
}
