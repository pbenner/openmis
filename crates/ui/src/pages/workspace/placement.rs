use crate::{app::Context, components::load::Load, records, transport::records::EntityQuery};
use leptos::prelude::*;
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};

#[component]
pub fn PlacementPicker(
    options: Vec<dto::PlacementKind>,
    value: RwSignal<Option<dto::Placement>>,
    disabled: Signal<bool>,
    context: Context,
    generation: u64,
) -> impl IntoView {
    let initial = value
        .with_untracked(|p| p.as_ref().map(|p| p.kind.clone()))
        .or_else(|| options.first().cloned());
    let kind = RwSignal::new(initial);
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let load = Load::<dto::EntityPage>::new();
    let data = load.data;
    Effect::new(move || {
        let parent = kind.get().and_then(|k| records::parent_kind(&k));
        let current = cursor.get();
        let _ = refresh.get();
        match parent {
            Some(kind) => {
                let client = context.client.clone();
                load.fetch(context.clone(), generation, async move {
                    client
                        .list_entities(
                            &kind,
                            EntityQuery {
                                cursor: current.as_deref(),
                                ..Default::default()
                            },
                        )
                        .await
                });
            }
            None => {
                data.set(None);
                if kind.get() == Some(dto::PlacementKind::Shared) {
                    value.set(Some(dto::Placement {
                        kind: dto::PlacementKind::Shared,
                        parent_id: Presence::Missing,
                    }));
                }
            }
        }
    });
    let options = StoredValue::new(options);
    view! {<fieldset class="record-placement" disabled=move||disabled.get()><legend>"Destination"</legend>
        <label for="record-placement-kind">"Place record in"</label><select id="record-placement-kind" prop:value=move||kind.get().as_ref().map(records::placement_name).unwrap_or("") on:change=move|e|{if let Some(k)=records::placement_kind(&event_target_value(&e))&&options.with_value(|o|o.contains(&k)){kind.set(Some(k));cursor.set(None);value.set(None);}}>{options.get_value().into_iter().map(|k|view!{<option value=records::placement_name(&k)>{records::placement_label(&k)}</option>}).collect_view()}</select>
        <p class="muted">{move||value.get().map(|p|match p.parent_id{Presence::Present(id)=>format!("Selected {}: {}",records::placement_label(&p.kind),id.0),Presence::Missing=>"Shared placement".into()}).unwrap_or_else(||"No destination selected".into())}</p>
        <Show when=move||kind.get().is_some_and(|k|k!=dto::PlacementKind::Shared)>
            <div class="toolbar"><button type="button" class="secondary" on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Reload destinations"</button></div>
            <label for="record-placement">"Accessible destination"</label><select id="record-placement" disabled=move||disabled.get()||!data.with(|d|matches!(d,Some(Ok(page)) if records::listing_readiness_notice(&page.page).is_none())) prop:value=move||value.with(|p|p.as_ref().and_then(|p|match &p.parent_id{Presence::Present(id)=>Some(id.0.clone()),_=>None}).unwrap_or_default()) on:change=move|e|{
                let selected=event_target_value(&e);if data.with_untracked(|p|matches!(p,Some(Ok(page)) if page.items.iter().any(|e|e.id.0==selected)))&&let Some(kind)=kind.get_untracked(){value.set(Some(dto::Placement{kind,parent_id:Presence::Present(dto::Id(selected))}));}
            }><option value="">"Choose a destination"</option>{move||data.get().and_then(Result::ok).filter(|page|records::listing_readiness_notice(&page.page).is_none()).map(|page|page.items.iter().map(|e|view!{<option value=e.id.0.clone() selected=value.with(|p|p.as_ref().is_some_and(|p|matches!(&p.parent_id,Presence::Present(id) if id==&e.id)))>{format!("{} · {}",e.code,e.id.0)}</option>}).collect_view())}</select>
            {move||match data.get(){None=>view!{<p role="status">"Loading destinations…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(page))=>{
                let readiness=records::listing_readiness_notice(&page.page);
                let next=match &page.page.next_cursor{Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None};
                view!{{readiness.map(|message|view!{<p class="notice" role="status">{message}" Use Reload destinations to check again."</p>})}{(readiness.is_none()&&page.items.is_empty()).then(||view!{<p role="status">"No destinations on this page. Ask for access or create a workspace."</p>})}<button type="button" class="secondary" disabled=next.is_none()||readiness.is_some() on:click=move|_|cursor.set(next.clone())>"Next destinations"</button>}.into_any()
            }}}
            <a href="/workspace" target="_blank" rel="noopener">"Manage spaces and projects (opens in a new tab)"</a>
        </Show>
    </fieldset>}
}
