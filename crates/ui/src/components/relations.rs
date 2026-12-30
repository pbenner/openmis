//! Authorized relation browsing and explicit metadata-reference/parent-child changes.
use super::navigation::RecordLink;
use crate::{
    app::Context,
    components::{
        load::Load,
        receipt::{Feedback, Mutation, Receipt},
    },
    forms::model::FormModel,
    records, relations,
    state::ReadySession,
    transport::{Client, UiError},
};
use leptos::prelude::*;
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
use std::{future::Future, pin::Pin};
mod editor;
#[derive(Clone)]
struct Add(dto::CreateRelationRequest);
impl Mutation for Add {
    type Output = dto::Relation;
    fn operation(&self) -> &'static str {
        "create_relation"
    }
    fn send(
        &self,
        client: Client,
        key: String,
    ) -> Pin<Box<dyn Future<Output = Result<dto::Operation, UiError>>>> {
        let input = self.0.clone();
        Box::pin(async move { client.create_relation(&key, &input).await })
    }
    fn accepted(&self, op: &dto::Operation) -> Option<dto::Relation> {
        match &op.result {
            Presence::Present(dto::OperationResult::Relation { value })
                if value.kind == self.0.kind
                    && value.source == self.0.source
                    && value.target == self.0.target
                    && value.property_code == self.0.property_code =>
            {
                Some((**value).clone())
            }
            _ => None,
        }
    }
    fn message(&self, _: &dto::Relation) -> String {
        "Relationship saved.".into()
    }
}
#[component]
pub fn Relations(
    record: dto::Entity,
    ready: ReadySession,
    context: Context,
    generation: u64,
) -> impl IntoView {
    if !ready.supports("list_relations")
        || !matches!(
            record.kind,
            dto::EntityKind::Collections | dto::EntityKind::Objects | dto::EntityKind::Datasets
        )
    {
        return ().into_any();
    }
    let source = dto::EntityRef {
        kind: record.kind.clone(),
        id: record.id.clone(),
    };
    let source = StoredValue::new(source);
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let load = Load::<dto::RelationPage>::new();
    let data = load.data;
    let loading = context.clone();
    Effect::new(move || {
        let cursor = cursor.get();
        let _ = refresh.get();
        let source = source.get_value();
        let client = loading.client.clone();
        load.fetch(loading.clone(), generation, async move {
            client
                .list_relations(&source.kind, &source.id.0, cursor.as_deref())
                .await
        });
    });
    let can_link = ready.supports("create_relation")
        && ready.capabilities.write_mode == dto::CapabilitiesWriteMode::Enabled;
    view!{<section class="panel"><h2>"Relationships"</h2><p>"Metadata references are values of named properties. Parent/child links record provenance between research records."</p>
        <button class="secondary" on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh relationships"</button>
        {move||match data.get(){None=>view!{<p role="status">"Loading authorized relationships…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(page))=>{
            let next=match &page.page.next_cursor{Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None};
            view!{{page.items.is_empty().then(||view!{<p>"No accessible relationships on this page."</p>})}<ul>{page.items.iter().map(|r|{
                view!{<li class="relation-row"><strong>{relations::label(&r.kind)}</strong>{match &r.property_code{Presence::Present(p)=>format!(" · {p}"),_=>String::new()}}<p><RecordLink kind=r.source.kind.clone() id=r.source.id.0.clone() label=r.source.id.0.clone()/>{" → "}<RecordLink kind=r.target.kind.clone() id=r.target.id.0.clone() label=r.target.id.0.clone()/></p></li>}
            }).collect_view()}</ul><button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next relationships"</button>}.into_any()
        }}}
        {can_link.then(||view!{<editor::Editor record=record context=context generation=generation refreshed=Callback::new(move|_|refresh.update(|n|*n+=1))/>})}
    </section>}.into_any()
}
