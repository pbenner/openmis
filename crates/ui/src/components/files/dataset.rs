use crate::{
    app::Context,
    components::load::Load,
    files::{DatasetState, file_availability},
};
use leptos::prelude::*;
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
#[component]
pub(super) fn Dataset(
    id: String,
    context: Context,
    generation: u64,
    can_download: bool,
) -> impl IntoView {
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let load = Load::<dto::DatasetFilePage>::new();
    let data = load.data;
    let downloading = context.clone();
    Effect::new(move || {
        let cursor = cursor.get();
        let _ = refresh.get();
        let id = id.clone();
        let client = context.client.clone();
        load.fetch(context.clone(), generation, async move {
            client.list_dataset_files(&id, cursor.as_deref()).await
        });
    });
    view! {<section class="panel file-panel" aria-label="Dataset files"><h2>"Dataset files"</h2><p>"Registered dataset files are immutable. Register a new dataset to publish different content."</p>
        <button class="secondary" on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh dataset files"</button>
        {move||match data.get() {
            None=>view! {<p role="status">"Loading registered files…"</p>}.into_any(),
            Some(Err(error))=>view! {<p class="error" role="alert">{error.message().to_owned()}</p>}.into_any(),
            Some(Ok(page))=>{
                let state=DatasetState::from_storage(&page.storage);
                let next=match &page.page.next_cursor { Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None };
                view! {<p role="status" class=if state.complete(){"muted"}else{"notice"}>{state.message()}</p>
                    {(state.complete()&&page.items.is_empty()).then(||view!{<p>"No registered files on this page."</p>})}
                    <ul class="file-list">{page.items.iter().map(|file|view! {<li><strong class="file-path">{file.logical_path.clone()}</strong><p>{if matches!(file.directory,Presence::Present(true)){"Directory"}else{"File"}}{" · "}{file_availability(&file.availability)}{" · "}{match &file.size_bytes{Nullable::Value(n)=>format!("{} bytes",n.0),Nullable::Null=>"Size unavailable".into()}}</p>{(can_download&&file.availability==dto::DatasetFileAvailability::Available&&!matches!(file.directory,Presence::Present(true))).then(||match &file.size_bytes{Nullable::Value(size)=>view!{<crate::components::download::Download source=crate::transport::transfers::Download::Dataset{dataset:file.dataset_id.0.clone(),file:file.id.0.clone()} size=size.0.clone() name=file.logical_path.clone() context=downloading.clone() generation=generation/>}.into_any(),_=>().into_any()})}</li>}).collect_view()}</ul>
                    <button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next dataset files"</button>
                }.into_any()
            }
        }}
    </section>}
}
