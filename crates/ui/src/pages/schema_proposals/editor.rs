use super::{additions, definitions, review, save::Intent};
use crate::{app::Context, browser, components::receipt::Receipt, proposals, state::ReadySession};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{bundle as b, dto, values::Nullable};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Copy)]
pub(super) struct Candidate {
    pub bundle: RwSignal<Option<Arc<b::ModelBundle>>>,
    pub disabled: Signal<bool>,
    pub error: RwSignal<Option<String>>,
    pub editing: RwSignal<bool>,
}
impl Candidate {
    pub fn edit(&self, update: impl FnOnce(&mut b::ModelBundle) -> Result<(), &'static str>) {
        if self.disabled.get_untracked() {
            return;
        }
        let Some(current) = self.bundle.get_untracked() else {
            return;
        };
        let mut candidate = (*current).clone();
        match update(&mut candidate) {
            Ok(()) => {
                self.error.set(None);
                if candidate != *current {
                    self.bundle.set(Some(Arc::new(candidate)));
                }
            }
            Err(message) => self.error.set(Some(message.into())),
        }
    }
}
#[component]
pub(super) fn Editor(
    initial: Option<Arc<dto::SchemaProposal>>,
    readonly: bool,
    ready: ReadySession,
    context: Context,
    generation: u64,
) -> impl IntoView {
    let title = RwSignal::new(
        initial
            .as_ref()
            .map(|p| p.title.clone())
            .unwrap_or_default(),
    );
    let rationale = RwSignal::new(
        initial
            .as_ref()
            .map(|p| p.rationale.clone())
            .unwrap_or_default(),
    );
    let bases = RwSignal::new(
        initial
            .as_ref()
            .map(|p| p.base_schema_release_ids.clone())
            .unwrap_or_default(),
    );
    let bundle = RwSignal::new(
        initial
            .as_ref()
            .map(|p| Arc::new(p.candidate_bundle.0.clone())),
    );
    let record = RwSignal::new(initial);
    let history = RwSignal::new(Vec::<String>::new());
    let error = RwSignal::new(None::<String>);
    let receipt = Receipt::<Intent>::new(move |value: Arc<dto::SchemaProposal>| {
        if record.with_untracked(|r| r.is_none())
            && let Err(e) = browser::replace_path(&proposals::link(&value.id.0, None))
        {
            error.set(Some(e.message().into()));
        }
        if let Some(prior) = record.get_untracked() {
            history.update(|h| {
                if !h.contains(&prior.revision.0) {
                    h.push(prior.revision.0.clone());
                }
            });
        }
        record.set(Some(value));
    });
    let lock = receipt.clone();
    let can_create = ready.supports("create_schema_proposal");
    let can_update = ready.supports("update_schema_proposal");
    let disabled = Signal::derive(move || {
        readonly
            || lock.locked()
            || record.with(|r| {
                if r.is_some() {
                    !can_update
                } else {
                    !can_create
                }
            })
    });
    let editing = RwSignal::new(false);
    let candidate = Candidate {
        bundle,
        disabled,
        error,
        editing,
    };
    let dirty = Signal::derive(move || {
        if editing.get() {
            return true;
        }
        record.with(|r| match r {
            None => true,
            Some(r) => {
                title.get() != r.title
                    || rationale.get() != r.rationale
                    || bases.get() != r.base_schema_release_ids
                    || bundle.with(|b| b.as_ref().is_none_or(|b| **b != r.candidate_bundle.0))
            }
        })
    });
    let save = receipt.clone();
    let save_context = context.clone();
    let submit = move |_| {
        if disabled.get_untracked() || editing.get_untracked() {
            return;
        }
        let Some(bundle) = bundle.get_untracked() else {
            error.set(Some("Choose a base metadata model.".into()));
            return;
        };
        let input = dto::SchemaProposalDraftRequest {
            title: title.get_untracked(),
            rationale: rationale.get_untracked(),
            base_schema_release_ids: bases.get_untracked(),
            candidate_bundle: dto::ModelBundle((*bundle).clone()),
        };
        if let Err(message) = proposals::validate_draft(&input) {
            error.set(Some(message.into()));
            return;
        }
        error.set(None);
        save.submit(
            save_context.clone(),
            generation,
            Intent::Save {
                prior: record.get_untracked(),
                input: Arc::new(input),
            },
        );
    };
    let feedback_context = context.clone();
    let discover = ready.supports("list_schema_catalog") && ready.supports("get_schema_release");
    view! {<div class="proposal-editor"><div class="page-heading"><p class="eyebrow">"METADATA EXTENSION"</p><h1>{if readonly{"Metadata proposal revision"}else{"Metadata proposal"}}</h1><p>"Extend supplied metadata definitions for review by their source maintainers."</p></div>
        <p class="notice"><strong>"Inactive definitions"</strong>" — saving or checking a proposal does not activate it. Every affected source authority must approve the exact candidate. Technical validation and activation are separate steps."</p>
        {readonly.then(||view!{<p class="notice">"Historical audit revision — read only"</p>})}
        <section class="panel"><h2>"Purpose of the change"</h2><fieldset disabled=move||disabled.get()><div class="management-form">
            <label for="proposal-title">"Title"</label><input id="proposal-title" maxlength="512" prop:value=move||title.get() on:input=move|e|title.set(event_target_value(&e))/>
            <label for="proposal-rationale">"Rationale"</label><textarea id="proposal-rationale" maxlength="65536" prop:value=move||rationale.get() on:input=move|e|rationale.set(event_target_value(&e))></textarea>
        </div></fieldset></section>
        {move||record.with(|r|r.is_none()).then(||view!{<Base candidate=candidate bases=bases context=context.clone() generation=generation enabled=discover/>})}
        <section class="panel"><h2>"Pinned source releases"</h2>{move||bases.get().into_iter().map(|id|view!{<p><a href=crate::catalog::release_link(&id.0) target="_blank" rel="noopener">{id.0.clone()}</a></p>}).collect_view()}<p class="muted">"The complete baseline is retained. Changes apply to this candidate only; source labels, constraints and behavior references remain attached to untouched definitions."</p></section>
        <Show when=move||bundle.with(|b|b.is_some())><definitions::Definitions candidate=candidate/>{(!readonly).then(||view!{<additions::Additions candidate=candidate/>})}</Show>
        {move||error.get().map(|message|view!{<p class="error" role="alert">{message}</p>})}
        {(!readonly).then(||view!{<div class="toolbar"><button disabled=move||disabled.get()||editing.get()||bundle.with(|b|b.is_none()) on:click=submit>"Save metadata proposal"</button><Show when=move||dirty.get()><span role="status">"Unsaved proposal changes"</span></Show></div>})}
        <crate::components::receipt::Feedback form=receipt.clone() context=feedback_context generation=generation dirty=dirty/>
        <review::Review record=record history=history dirty=dirty receipt=receipt readonly=readonly ready=ready generation=generation/></div>
    }
}
#[component]
fn Base(
    candidate: Candidate,
    bases: RwSignal<Vec<dto::Id>>,
    context: Context,
    generation: u64,
    enabled: bool,
) -> impl IntoView {
    let catalog = RwSignal::new(Vec::<dto::SchemaCatalogEntry>::new());
    let cursor = RwSignal::new(None::<String>);
    let more = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let loading = RwSignal::new(false);
    let selected = RwSignal::new(String::new());
    let serial = Arc::new(AtomicU64::new(0));
    let stopped = serial.clone();
    on_cleanup(move || {
        stopped.fetch_add(1, Ordering::SeqCst);
    });
    let list_context = context.clone();
    let list_serial = serial.clone();
    Effect::new(move || {
        let cursor = cursor.get();
        let _ = refresh.get();
        if !enabled {
            return;
        }
        let context = list_context.clone();
        let serial = list_serial.clone();
        let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
        loading.set(true);
        catalog.set(vec![]);
        more.set(None);
        selected.set(String::new());
        spawn_local(async move {
            let result = context.client.list_schema_catalog(cursor.as_deref()).await;
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            loading.set(false);
            match result {
                Ok(page) => {
                    catalog.set(page.items);
                    more.set(match page.page.next_cursor {
                        Nullable::Null => None,
                        Nullable::Value(v) => Some(v),
                    });
                }
                Err(e) if e.unauthenticated() => context.expired(),
                Err(e) => candidate.error.set(Some(e.message().into())),
            }
        });
    });
    let choose = move |_| {
        if candidate.disabled.get_untracked()
            || loading.get_untracked()
            || candidate.bundle.with_untracked(|b| b.is_some())
        {
            return;
        }
        let id = selected.get_untracked();
        if id.is_empty() {
            return;
        }
        let context = context.clone();
        let serial = serial.clone();
        let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
        loading.set(true);
        candidate.error.set(None);
        spawn_local(async move {
            let result = context.client.get_schema_release(&id).await;
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            loading.set(false);
            match result {
                Ok(release)
                    if release.entry.id.0 == id
                        && !matches!(
                            release.entry.availability,
                            dto::SchemaCatalogEntryAvailability::Blocked
                                | dto::SchemaCatalogEntryAvailability::Withdrawn
                        ) =>
                {
                    bases.set(vec![release.entry.id]);
                    candidate.bundle.set(Some(Arc::new(release.bundle.0)));
                }
                Ok(_) => candidate
                    .error
                    .set(Some("The selected source release is unavailable.".into())),
                Err(e) if e.unauthenticated() => context.expired(),
                Err(e) => candidate.error.set(Some(e.message().into())),
            }
        });
    };
    view! {<Show when=move||candidate.bundle.with(|b|b.is_none())><section class="panel"><h2>"Choose a supplied baseline"</h2>
        {(!enabled).then(||view!{<p>"This server does not provide catalog inspection."</p>})}
        <fieldset disabled=move||candidate.disabled.get()||loading.get()><label for="proposal-base">"Base metadata model"</label><select id="proposal-base" prop:value=move||selected.get() on:change=move|e|selected.set(event_target_value(&e))><option value="">"Select a supplied release"</option>{move||catalog.get().into_iter().map(|entry|view!{<option value=entry.id.0 disabled=matches!(entry.availability,dto::SchemaCatalogEntryAvailability::Blocked|dto::SchemaCatalogEntryAvailability::Withdrawn)>{format!("{} · {} · {}",entry.package_id,entry.generation,entry.version)}</option>}).collect_view()}</select><button disabled=move||selected.get().is_empty() on:click=choose.clone()>"Use this baseline"</button><button class="quiet" disabled=move||more.get().is_none() on:click=move|_|cursor.set(more.get_untracked())>"More source releases"</button><button class="quiet" on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh source releases"</button></fieldset>
        <Show when=move||loading.get()><p role="status">"Loading source definitions…"</p></Show>
    </section></Show>}
}
