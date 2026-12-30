use crate::{app::Context, components::load::Load, search::property_label};
use leptos::prelude::*;
use openmis_contracts::{dto, values::Nullable};
#[component]
pub fn History(owner: dto::EntityRef, context: Context, generation: u64) -> impl IntoView {
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let load = Load::<dto::HistoryPage>::new();
    let data = load.data;
    let access = use_context::<crate::components::receipt::AccessRefresh>();
    Effect::new(move || {
        if data.with(|d|matches!(d,Some(Err(crate::transport::UiError::Problem(p))) if matches!(p.status.as_u64(),Some(403|404))))
            && let Some(access)=access {access.0.run(());}
    });
    Effect::new(move || {
        let cursor = cursor.get();
        let _ = refresh.get();
        let owner = owner.clone();
        let client = context.client.clone();
        load.fetch(context.clone(), generation, async move {
            client.list_history(&owner, cursor.as_deref()).await
        });
    });
    view! {<section class="panel file-history"><h2>"Record history"</h2><p>"Native history is preserved as recorded. A validity interval describes a stored value during that period, rather than a complete before-and-after event. Individual mutable-file edits may have no record-history entry."</p>
        <button class="secondary" on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh record history"</button>
        {move||match data.get() {
            None=>view! {<p role="status">"Loading record history…"</p>}.into_any(),
            Some(Err(e))=>view! {<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),
            Some(Ok(page))=>{
                let next=match &page.page.next_cursor { Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None };
                view! {{page.items.is_empty().then(||view!{<p>"No available record history on this page."</p>})}<ol>{page.items.iter().map(|entry|view!{<li><strong>{entry.action.clone()}</strong><p>{entry.at.0.clone()}{" · "}{match &entry.actor_id{Nullable::Value(id)=>id.0.clone(),Nullable::Null=>"Actor not recorded".into()}}</p><NativeDetails entry=entry.clone()/><dl>{entry.changes.iter().map(|change|view!{<dt>{change.path.clone()}</dt><dd><span>"Before: "{value(&change.before)}</span><br/><span>"After: "{value(&change.after)}</span></dd>}).collect_view()}</dl></li>}).collect_view()}</ol><button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next history entries"</button>}.into_any()
            }
        }}
    </section>}
}
#[component]
fn NativeDetails(entry: dto::HistoryEntry) -> impl IntoView {
    match crate::history::details(&entry) {
        Ok(Some(details))=>view! {<p>{details.label}</p>{details.interval.map(|(from,until)|view!{<p>"Valid from: "{from}<br/>"Valid until: "{until.unwrap_or_else(||"No end recorded".into())}</p>})}<dl class="definition-fields">{details.values.into_iter().map(|(label,value)|view!{<dt>{label}</dt><dd><pre class="record-property-value">{value}</pre></dd>}).collect_view()}</dl>}.into_any(),
        Ok(None)=>().into_any(),
        Err(message)=>view!{<p class="error" role="alert">{message}</p>}.into_any(),
    }
}
fn value(value: &Nullable<dto::PropertyValue>) -> String {
    match value {
        Nullable::Null => "Unset".into(),
        Nullable::Value(v) => property_label(v),
    }
}
