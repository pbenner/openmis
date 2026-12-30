use crate::{
    app::Context,
    components::{load::Load, navigation::RecordLink, receipt::Receipt},
    files::command::Command,
    state::ReadySession,
};
use leptos::prelude::*;
use openmis_contracts::{dto, values::Presence};
#[component]
pub(super) fn Detail(
    id: String,
    owner: dto::EntityRef,
    ready: ReadySession,
    context: Context,
    generation: u64,
    refresh: RwSignal<u64>,
    receipt: Receipt<Command>,
) -> impl IntoView {
    let load = Load::<dto::EntityFile>::new();
    let data = load.data;
    let reload = RwSignal::new(0_u64);
    let loading = context.clone();
    Effect::new(move || {
        let _ = refresh.get();
        let _ = reload.get();
        let id = id.clone();
        let client = loading.client.clone();
        load.fetch(loading.clone(), generation, async move {
            client.get_entity_file(&id).await
        });
    });
    let pending = receipt.clone();
    view! {<section class="file-detail" aria-label="Selected file"><h3>"Selected content"</h3>
        <button class="secondary" disabled=move||pending.locked() on:click=move|_|reload.update(|n|*n+=1)>"Reload file and discard unsaved edits"</button>
        {move||match data.get(){
            None=>view!{<p role="status">"Loading selected content…"</p>}.into_any(),
            Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),
            Some(Ok(file)) if file.owner!=owner=>view!{<p>"This content now belongs to another record. Open that record to continue."</p><RecordLink kind=file.owner.kind.clone() id=file.owner.id.0.clone() label=file.owner.id.0.clone()/>}.into_any(),
            Some(Ok(file))=>view! {
                <h4 class="file-path">{file.logical_path.clone()}</h4><dl class="definition-fields"><dt>"Identifier"</dt><dd class="record-id">{file.id.0.clone()}</dd><dt>"State"</dt><dd>{match file.state{dto::EntityFileState::Active=>"Active",dto::EntityFileState::Trashed=>"Trashed",dto::EntityFileState::Unavailable=>"Unavailable"}}</dd><dt>"Content version"</dt><dd class="record-id">{file.version.0.clone()}</dd><dt>"Size"</dt><dd>{match &file.size_bytes{Presence::Present(n)=>format!("{} bytes",n.0),Presence::Missing=>"Not recorded".into()}}</dd><dt>"Native file attribution"</dt><dd>{match &file.modified{Presence::Present(a)=>super::attribution(a),Presence::Missing=>"Not recorded".into()}}</dd></dl>
                {(file.kind==dto::EntityFileKind::File&&file.state==dto::EntityFileState::Active).then(||view!{
                    {(ready.supports("download_entity_file")).then(||match &file.size_bytes{Presence::Present(size)=>view!{<crate::components::download::Download source=crate::transport::transfers::Download::EntityFile{file:file.id.0.clone(),version:file.version.0.clone()} size=size.0.clone() name=file.name.clone() context=context.clone() generation=generation/>}.into_any(),_=>().into_any()})}
                    {(ready.supports("create_transfer")&&ready.capabilities.write_mode==dto::CapabilitiesWriteMode::Enabled).then(||view!{<a class="button secondary" href=crate::transfers::replacement_link(&file)>"Replace file content"</a>})}
                })}
                <h4>"OpenMIS annotations"</h4><p>"Descriptions and annotation metadata are visible only in OpenMIS. They do not change the file content or native file history."</p>
                <p class="record-description">{match &file.description{Presence::Present(d) if !d.is_empty()=>d.clone(),_=>"No OpenMIS description.".into()}}</p>
                {match &file.metadata{Presence::Present(m)=>Some(view!{<details><summary>"OpenMIS annotation metadata"</summary><pre class="record-property-value">{m.0.clone()}</pre></details>}),Presence::Missing=>None}}
                <p>"Annotation attribution: "{match &file.annotation_modified{Presence::Present(a)=>super::attribution(a),Presence::Missing=>"Not recorded".into()}}</p>
                {(file.state==dto::EntityFileState::Unavailable).then(||view!{<p class="notice">"Content is unavailable. Refresh the file or contact your administrator before changing or retrieving it."</p>})}
                <super::editor::Editor file=(*file).clone() ready=ready.clone() context=context.clone() generation=generation receipt=receipt.clone()/>
            }.into_any()
        }}
    </section>}
}
