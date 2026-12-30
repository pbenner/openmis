use crate::{
    app::Context, components::load::Load, forms::save::Draft, records, state::ReadySession,
};
use leptos::prelude::*;
use openmis_contracts::{dto, values::Nullable};
pub(crate) mod editor;
pub(crate) mod load;
#[component]
pub fn NewRecord(kind: dto::EntityKind, ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    if matches!(kind, dto::EntityKind::Spaces | dto::EntityKind::Projects) {
        return view!{<h1>"New workspace"</h1><a href="/workspace">"Create a space or project"</a>}.into_any();
    }
    let guidance = RwSignal::new(None::<dto::ProcessSubmissionContext>);
    let can_guide = ready
        .capabilities
        .features
        .iter()
        .any(|f| f == "process_submission_context/1");
    let picker_kind = kind.clone();
    let selected = RwSignal::new(None::<String>);
    let typed = RwSignal::new(String::new());
    let filter = RwSignal::new(String::new());
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let types = Load::<dto::TypePage>::new();
    let type_data = types.data;
    let loading = context.clone();
    let loading_kind = kind.clone();
    Effect::new(move || {
        let cursor = cursor.get();
        let _ = refresh.get();
        let client = loading.client.clone();
        let kind = loading_kind.clone();
        types.fetch(loading.clone(), generation, async move {
            client.list_entity_types(&kind, cursor.as_deref()).await
        });
    });
    let form = Load::<Draft>::new();
    let form_data = form.data;
    let clearing = form.clone();
    let denied =
        Callback::new(move |()| clearing.replace(Err(crate::transport::UiError::access_changed())));
    let loading = context.clone();
    let loading_kind = kind.clone();
    Effect::new(move || {
        let _ = refresh.get();
        let guided = guidance.get();
        if let Some(code) = selected.get() {
            form.fetch(
                loading.clone(),
                generation,
                load::guided_form(
                    loading.client.clone(),
                    loading_kind.clone(),
                    code,
                    None,
                    guided,
                ),
            );
        }
    });
    let context = StoredValue::new(context);
    let ready = StoredValue::new(ready);
    view!{<a class="back-link" href="/workspace">"← Workspace"</a><div class="page-heading"><h1>{format!("New {}",records::label(&kind).to_lowercase().trim_end_matches('s'))}</h1><p>"Choose an available native type to load its metadata fields."</p></div>
        {can_guide.then(||view!{<crate::forms::process_binding::ProcessBinding generation=generation kind=picker_kind type_code=Signal::derive(||None) selected=guidance on_select=Callback::new(move|chosen:Option<dto::ProcessSubmissionContext>|{if let Some(c)=&chosen{selected.set(Some(c.binding.type_code.clone()));}guidance.set(chosen);})/>})}
        {move||if selected.get().is_none(){view!{<section class="panel"><h2>"Choose a record type"</h2><label for="type-page-filter">"Filter types on this page"</label><input id="type-page-filter" type="search" prop:value=move||filter.get() on:input=move|e|filter.set(event_target_value(&e))/><form on:submit=move|e|{e.prevent_default();if !typed.get_untracked().is_empty(){selected.set(Some(typed.get_untracked()));}}><label for="new-record-type-code">"Exact type code"</label><input id="new-record-type-code" prop:value=move||typed.get() on:input=move|e|typed.set(event_target_value(&e))/><button type="submit" disabled=move||typed.get().is_empty()>"Load type"</button></form>
            {move||match type_data.get(){None=>view!{<p role="status">"Loading available types…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p><button class="secondary" on:click=move|_|refresh.update(|n|*n+=1)>"Retry types"</button>}.into_any(),Some(Ok(page))=>{
                let next=match &page.page.next_cursor{Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None};
                let needle=filter.get().to_lowercase();let items=page.items.iter().filter(|t|t.code.to_lowercase().contains(&needle)||t.label.to_lowercase().contains(&needle)).collect::<Vec<_>>();
                view!{{items.is_empty().then(||view!{<p role="status">{if page.items.is_empty(){"No available types on this page. Ask a data steward about the approved metadata models."}else{"No types match this page filter. Clear the filter, try the next page, or inspect metadata models."}}</p><a href="/schemata">"Inspect metadata models"</a>})}<ul>{items.into_iter().map(|t|{let code=t.code.clone();view!{<li><button class="secondary" on:click=move|_|selected.set(Some(code.clone()))>{format!("{} · {}",t.label,t.code)}</button></li>}}).collect_view()}</ul><button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next types"</button>}.into_any()
            }}}
        </section>}.into_any()}else{view!{<button class="quiet" on:click=move|_|selected.set(None)>"Choose another type"</button>
            {move||match form_data.get(){None=>view!{<p role="status">"Loading metadata fields…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p><button class="secondary" on:click=move|_|refresh.update(|n|*n+=1)>"Reload definition"</button>}.into_any(),Some(Ok(draft))=>view!{<editor::Editor initial=(*draft).clone() ready=ready.get_value() context=context.get_value() generation=generation denied=denied/>}.into_any()}}
        }.into_any()}}
    }.into_any()
}
