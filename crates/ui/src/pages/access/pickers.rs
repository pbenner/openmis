use crate::{
    app::Context,
    components::{load::Load, receipt::AccessRefresh},
    transport::UiError,
};
use leptos::prelude::*;
use openmis_contracts::{dto, values::Nullable};
#[derive(Clone)]
struct Choices {
    items: Vec<(String, String)>,
    next: Option<String>,
}
#[component]
pub(super) fn SubjectPicker(
    context: Context,
    generation: u64,
    kind: dto::SubjectKind,
    value: RwSignal<String>,
    disabled: Signal<bool>,
    label: &'static str,
) -> impl IntoView {
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let load = Load::<Choices>::new();
    let data = load.data;
    let invalidate = use_context::<AccessRefresh>();
    Effect::new(move || {
        let client = context.client.clone();
        let kind = kind.clone();
        let cursor = cursor.get();
        let _ = refresh.get();
        load.fetch(context.clone(), generation, async move {
            let (items, next) = match kind {
                dto::SubjectKind::Identity => {
                    let page = client.list_identities(cursor.as_deref()).await?;
                    (
                        page.items
                            .into_iter()
                            .map(|v| (v.id.0, format!("{} · {}", v.display_name, v.user_name)))
                            .collect(),
                        page.page.next_cursor,
                    )
                }
                dto::SubjectKind::Group => {
                    let page = client.list_groups(cursor.as_deref()).await?;
                    (
                        page.items.into_iter().map(|v| (v.id.0, v.code)).collect(),
                        page.page.next_cursor,
                    )
                }
            };
            Ok(Choices {
                items,
                next: match next {
                    Nullable::Value(v) => Some(v),
                    Nullable::Null => None,
                },
            })
        });
    });
    Effect::new(move || {
        if data.with(|value| matches!(value, Some(Err(UiError::Problem(p))) if matches!(p.status.as_u64(), Some(403 | 404)))) && let Some(callback) = invalidate {
            callback.0.run(());
        }
    });
    let id = format!("access-{}", label.to_lowercase().replace(' ', "-"));
    view! {<fieldset disabled=move||disabled.get()><legend>{label}</legend><label for=id.clone()>{label}</label><select id=id prop:value=move||value.get() on:change=move|event|{let choice=event_target_value(&event);if choice.is_empty()||data.with_untracked(|d|matches!(d,Some(Ok(d)) if d.items.iter().any(|(id,_)|id==&choice))){value.set(choice);}}><option value="">"Choose an entry"</option>{move||data.get().and_then(Result::ok).map(|d|d.items.clone().into_iter().map(|(id,label)|view!{<option value=id.clone() selected=move||value.get()==id>{label}</option>}).collect_view())}</select>
        <p class="muted">{move||if value.get().is_empty(){"No entry selected".into()}else{format!("Selected identifier: {}",value.get())}}</p>
        <button type="button" class="quiet" on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Reload choices"</button>
        {move||match data.get(){None=>view!{<p role="status">"Loading choices…"</p>}.into_any(),Some(Err(e))=>view!{<p role="alert" class="error">{e.message().to_owned()}</p>}.into_any(),Some(Ok(d))=>{let next=d.next.clone();view!{<button type="button" class="quiet" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next choices"</button>}.into_any()}}}
    </fieldset>}
}
