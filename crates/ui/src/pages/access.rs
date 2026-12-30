//! Shared graphical administration over the public API, with durable receipts.
use crate::{
    access::{Directory, Entry, Section},
    app::Context,
    components::{load::Load, receipt::AccessRefresh},
    state::ReadySession,
    transport::UiError,
};
use leptos::prelude::*;
use openmis_contracts::{dto, values::Nullable};
mod editor;
mod grant;
mod identity;
mod mutation;
mod pickers;

#[component]
pub fn Access(ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let section = RwSignal::new(Section::Identities);
    let group = RwSignal::new(String::new());
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let selected = RwSignal::new(None::<Entry>);
    let blocked = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    let load = Load::<Directory>::new();
    let data = load.data;
    let invalidated = load.clone();
    let invalidate = Callback::new(move |_| {
        if blocked.get_untracked() {
            return;
        }
        blocked.set(true);
        selected.set(None);
        group.set(String::new());
        // Invalidate pending responses as well as visible data. A later refresh
        // must not briefly restore a former group's identifier or an old page.
        invalidated.replace(Err(UiError::access_changed()));
        message.set(None);
    });
    provide_context(AccessRefresh(invalidate));
    let loading = context.clone();
    Effect::new(move || {
        let section = section.get();
        let group = group.get();
        let cursor = cursor.get();
        let _ = refresh.get();
        if blocked.get() || section == Section::Memberships && group.is_empty() {
            data.set(None);
            return;
        }
        let client = loading.client.clone();
        load.fetch(loading.clone(), generation, async move {
            client
                .access_directory(section, &group, cursor.as_deref())
                .await
        });
    });
    Effect::new(move || {
        if data.with(|value| matches!(value, Some(Err(UiError::Problem(p))) if matches!(p.status.as_u64(), Some(403 | 404)))) {
            invalidate.run(());
        }
    });
    let completed = Callback::new(move |_: Option<Entry>| {
        selected.set(None);
        cursor.set(None);
        refresh.update(|n| *n += 1);
        message.set(Some(
            "Access change completed. The directory is being refreshed.".into(),
        ));
    });
    let ready = StoredValue::new(ready);
    let editing = StoredValue::new(context.clone());
    let group_context = context.clone();
    view! {<div class="page-heading"><p class="eyebrow">"ADMINISTRATION"</p><h1>"Access administration"</h1><p>"Manage identities, groups and scoped permissions. Each action checks your current access."</p></div>
        <section class="panel"><div class="toolbar" aria-label="Access directory">{[Section::Identities,Section::Groups,Section::Memberships,Section::Roles,Section::Grants].into_iter().filter(|s|ready.with_value(|r|r.supports(s.operation()))).map(|s|view!{<button class="secondary" aria-pressed=move||section.get()==s on:click=move|_|{selected.set(None);cursor.set(None);blocked.set(false);message.set(None);section.set(s);}>{s.label()}</button>}).collect_view()}</div>
        <button class="quiet" on:click=move|_|{blocked.set(false);cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh access"</button><button class="quiet" disabled=move||cursor.get().is_none() on:click=move|_|cursor.set(None)>"First page"</button>
        <Show when=move||section.get()==Section::Memberships&&!blocked.get()><pickers::SubjectPicker context=group_context.clone() generation=generation kind=dto::SubjectKind::Group value=group disabled=Signal::derive(move||blocked.get()) label="Membership group"/></Show>
        </section>
        {move||message.get().map(|message|view!{<p class="notice" role="status">{message}</p>})}
        <Show when=move||blocked.get()><p class="error" role="alert">"Access was denied or changed. Cached administration information has been cleared. Choose another directory or refresh to check your access."</p></Show>
        <Show when=move||!blocked.get()>
        {move||if section.get()==Section::Memberships&&group.get().is_empty(){view!{<p>"Choose a group to view its members."</p>}.into_any()}else{match data.get(){None=>view!{<p role="status">"Loading access directory…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(page))=>{
            let next=match &page.page.next_cursor{Nullable::Value(v)=>Some(v.clone()),Nullable::Null=>None};
            view!{<section class="panel"><h2>{section.get().label()}</h2>{page.items.is_empty().then(||view!{<p>"No entries on this page."</p>})}<ul class="access-list">{page.items.iter().cloned().map(|entry|{let label=entry.label();view!{<li><button class="quiet" on:click=move|_|{selected.set(Some(entry.clone()));message.set(None);}>{label}</button></li>}}).collect_view()}</ul><button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next access entries"</button></section>}.into_any()
        }}}}
        {move||{
            let value=selected.get();let section=section.get();let context=editing.get_value();
            view!{<editor::Editor entry=value section=section group=group.get() context=context generation=generation ready=ready.get_value() completed=completed selected=selected/>}
        }}
        </Show>
    }
}
