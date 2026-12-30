use super::*;
use crate::{app::Context, components::load::Load};
use leptos::prelude::*;
#[component]
pub fn ProcessBinding(
    kind: dto::EntityKind,
    generation: u64,
    type_code: Signal<Option<String>>,
    selected: RwSignal<Option<dto::ProcessSubmissionContext>>,
    on_select: Callback<Option<dto::ProcessSubmissionContext>>,
) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let page = Load::<dto::ProcessPage>::new();
    let data = page.data;
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    Effect::new(move || {
        let after = cursor.get();
        let _ = refresh.get();
        let client = context.client.clone();
        page.fetch(context.clone(), generation, async move {
            client.list_processes(after.as_deref()).await
        });
    });
    let kind = StoredValue::new(kind);
    view! {<details class="panel"><summary>"Process guidance (optional)"</summary><p>"Choose a published process before entering values. Changing guidance reloads the form."</p>
        {move||selected.get().map(|c|view!{<p role="status">{format!("Selected process {} · revision {} · node {} · {}",c.process_id.0,c.process_revision.0,c.node_id.0,c.binding.type_code)}</p><button class="quiet" on:click=move|_|on_select.run(None)>"Use ordinary record form"</button>})}
        {move||match data.get(){None=>view!{<p role="status">"Loading published processes…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p><button class="secondary" on:click=move|_|refresh.update(|n|*n+=1)>"Retry processes"</button>}.into_any(),Some(Ok(page))=>{
            let entries:Vec<_>=page.items.iter().flat_map(|p|choices(p,&kind.get_value(),type_code.get().as_deref()).into_iter().map(|(label,c)|(format!("{} · {label}",p.name),c))).collect();
            let next=match &page.page.next_cursor{Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None};
            view!{{entries.is_empty().then(||view!{<p>"No published process bindings match this record on this page."</p>})}<ul>{entries.into_iter().map(|(label,c)|view!{<li><button class="secondary" on:click=move|_|on_select.run(Some(c.clone()))>{label}</button></li>}).collect_view()}</ul><button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next processes"</button>}.into_any()
        }}}
    </details>}
}
