use crate::{app::Context, forms::model::Field, transport::UiError};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Clone)]
struct Choice {
    value: String,
    label: String,
}
#[component]
pub(super) fn Choices(
    field: Field,
    id: String,
    describedby: String,
    value: Signal<String>,
    change: Callback<String>,
    disabled: Signal<bool>,
    context: Context,
    generation: u64,
) -> impl IntoView {
    let rows = RwSignal::new(Vec::<Choice>::new());
    let cursor = RwSignal::new(None::<String>);
    let loading = RwSignal::new(false);
    let loaded = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let query = RwSignal::new(String::new());
    let applied = RwSignal::new(String::new());
    let serial = Arc::new(AtomicU64::new(0));
    let stopped = serial.clone();
    on_cleanup(move || {
        stopped.fetch_add(1, Ordering::SeqCst);
    });
    let reference = field.scalar_kind == "object";
    let load = Callback::new(move |next: bool| {
        if loading.get_untracked() || disabled.get_untracked() {
            return;
        }
        let current = if next { cursor.get_untracked() } else { None };
        let q = if next {
            applied.get_untracked()
        } else {
            query.get_untracked()
        };
        let context = context.clone();
        let field = field.clone();
        let serial = serial.clone();
        let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
        loading.set(true);
        error.set(None);
        spawn_local(async move {
            let result: Result<(Vec<Choice>, dto::PageInfo), UiError> =
                if let Some(vocabulary) = &field.vocabulary {
                    context
                        .client
                        .list_vocabulary_terms(vocabulary, current.as_deref())
                        .await
                        .and_then(|page| {
                            if page.items.iter().any(|t| t.vocabulary_code != *vocabulary) {
                                return Err(UiError::Protocol);
                            }
                            Ok((
                                page.items
                                    .into_iter()
                                    .map(|t| Choice {
                                        value: t.code.clone(),
                                        label: format!("{} · {}", t.label, t.code),
                                    })
                                    .collect(),
                                page.page,
                            ))
                        })
                } else {
                    crate::forms::fields::reference_choices(
                        &context.client,
                        field.reference_type.as_deref(),
                        (!q.is_empty()).then_some(q.as_str()),
                        current.as_deref(),
                    )
                    .await
                    .map(|page| {
                        (
                            page.items
                                .into_iter()
                                .map(|e| Choice {
                                    value: e.id.0,
                                    label: match e.display_name {
                                        Presence::Present(name) => format!("{name} · {}", e.code),
                                        _ => e.code,
                                    },
                                })
                                .collect(),
                            page.page,
                        )
                    })
                };
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            loading.set(false);
            match result {
                Ok((items, page)) => {
                    let next = match page.next_cursor {
                        Nullable::Value(c) if page.has_more && !c.is_empty() => Some(c),
                        Nullable::Null if !page.has_more => None,
                        _ => {
                            error.set(Some(UiError::Protocol.message().into()));
                            return;
                        }
                    };
                    if next.is_some() && next == current {
                        error.set(Some(
                            "Choice paging did not advance. Reload the choices.".into(),
                        ));
                        return;
                    }
                    rows.set(items);
                    cursor.set(next);
                    loaded.set(true);
                    applied.set(q);
                }
                Err(e) if e.unauthenticated() => context.expired(),
                Err(e) => error.set(Some(e.message().into())),
            }
        });
    });
    let search_id = format!("{id}-search");
    let selection_id = id.clone();
    view! {<div class="record-choices" aria-busy=move||loading.get()>
        <p class="muted">{move||if value.get().is_empty(){"No value selected".into()}else{format!("Selected: {}",value.get())}}</p>
        {reference.then(||view!{<label for=search_id.clone()>"Record identifier (optional)"</label><input id=search_id type="search" disabled=move||disabled.get() prop:value=move||query.get() on:input=move|e|query.set(event_target_value(&e))/>})}
        <p class="muted">{if reference {"Enter an exact identifier, or leave it empty to browse accessible records. Only matching types on each page are offered."} else {"Browse terms from the selected vocabulary."}}</p><button type="button" class="secondary" disabled=move||disabled.get()||loading.get() on:click=move|_|load.run(false)>"Browse choices"</button>
        <select id=selection_id aria-describedby=describedby disabled=move||disabled.get()||loading.get()||!loaded.get() prop:value=move||value.get() on:change=move|e|{let v=event_target_value(&e);if rows.with_untracked(|r|r.iter().any(|r|r.value==v)){change.run(v);}}>
            <option value="">"Choose a value"</option>
            {move||rows.get().into_iter().map(|r|view!{<option selected=value.get()==r.value value=r.value>{r.label}</option>}).collect_view()}
        </select>
        <Show when=move||loading.get()><p role="status">"Loading authorized choices…"</p></Show>
        <Show when=move||loaded.get()&&!loading.get()&&rows.with(|r|r.is_empty())><p role="status">"No matching choices on this page. Continue to the next page, look up an identifier, or ask a data steward about the available definitions."</p></Show>
        <Show when=move||cursor.get().is_some()><button type="button" class="secondary" disabled=move||disabled.get()||loading.get() on:click=move|_|load.run(true)>"Next choices"</button></Show>
        {move||error.get().map(|e|view!{<p class="error" role="alert">{e}</p>})}
    </div>}
}
