use super::save::Intent;
use crate::{
    app::Context, browser, catalog, components::receipt::Receipt, proposals, state::ReadySession,
};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{Wire, dto, values::Nullable};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
#[component]
pub(super) fn Review(
    record: RwSignal<Option<Arc<dto::SchemaProposal>>>,
    history: RwSignal<Vec<String>>,
    dirty: Signal<bool>,
    receipt: Receipt<Intent>,
    readonly: bool,
    ready: ReadySession,
    generation: u64,
) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let evidence = RwSignal::new(String::new());
    let revision = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let downloading = RwSignal::new(false);
    let serial = Arc::new(AtomicU64::new(0));
    let stopped = serial.clone();
    on_cleanup(move || {
        stopped.fetch_add(1, Ordering::SeqCst);
    });
    let lock = receipt.clone();
    let disabled =
        Signal::derive(move || readonly || dirty.get() || lock.locked() || downloading.get());
    let export_context = context.clone();
    let download = move |_| {
        if disabled.get_untracked() {
            return;
        }
        let Some(prior) = record.get_untracked() else {
            return;
        };
        let context = export_context.clone();
        let serial = serial.clone();
        let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
        downloading.set(true);
        error.set(None);
        spawn_local(async move {
            let result = context
                .client
                .export_schema_review_package(&prior.id.0)
                .await;
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            let result = match result {
                Ok(package)
                    if package.proposal == *prior
                        && package.contribution_artifact == prior.candidate_bundle =>
                {
                    match package.to_json() {
                        Ok(json) => {
                            browser::download_metadata(
                                &context,
                                generation,
                                &json,
                                crate::artifacts::MetadataSource::SchemaReviewPackage {
                                    proposal_id: prior.id.0.clone(),
                                },
                            )
                            .await
                        }
                        Err(_) => Err(crate::transport::UiError::Protocol),
                    }
                }
                Ok(_) => Err(crate::transport::UiError::Protocol),
                Err(e) => Err(e),
            };
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            downloading.set(false);
            if let Err(e) = result {
                if e.unauthenticated() {
                    context.expired();
                } else {
                    error.set(Some(format!(
                        "{} Inspect the latest saved proposal before trying again.",
                        e.message()
                    )));
                }
            }
        });
    };
    let check = move |_| {
        if disabled.get_untracked() {
            return;
        }
        let Some(prior) = record.get_untracked() else {
            return;
        };
        match proposals::evidence_uris(&evidence.get_untracked()) {
            Ok(evidence_uris) => {
                error.set(None);
                let input = dto::CheckSchemaReviewRequest {
                    candidate_revision: prior.candidate_revision.clone(),
                    evidence_uris,
                };
                receipt.submit(context.clone(), generation, Intent::Review { prior, input });
            }
            Err(message) => error.set(Some(message.into())),
        }
    };
    view! {<Show when=move||record.with(|r|r.is_some())><section class="panel proposal-review"><h2>"Source review and revision history"</h2>
        {move||record.get().map(|p|{
            let latest=proposals::link(&p.id.0,None);let current=proposals::link(&p.id.0,Some(&p.revision.0));let id=p.id.0.clone();
            view!{<span class="status-pill">{proposals::state_label(&p.state)}</span><dl class="definition-fields"><dt>"Audit revision"</dt><dd><a href=current target="_blank" rel="noopener">{p.revision.0.clone()}</a></dd><dt>"Candidate revision"</dt><dd>{p.candidate_revision.0.clone()}</dd><dt>"Candidate digest"</dt><dd class="record-id">{p.candidate_digest.clone()}</dd><dt>"Proposed by"</dt><dd>{p.proposer_id.0.clone()}</dd></dl>
                <p>"Review decisions cover the exact candidate and pinned baselines. Editing definitions invalidates earlier candidate approval."</p>
                <h3>"Required source authorities"</h3><ul>{p.authority_ids.iter().map(|a|view!{<li>{a.0.clone()}</li>}).collect_view()}</ul>
                <a href=latest target="_blank" rel="noopener">"Inspect latest proposal in a new tab"</a>
                <div class="revision-picker"><label for="proposal-revision">"Audit revision to inspect"</label><input id="proposal-revision" maxlength="512" prop:value=move||revision.get() on:input=move|e|revision.set(event_target_value(&e))/><button class="secondary" disabled=move||revision.get().is_empty() on:click=move|_|{if let Err(e)=browser::navigate(&proposals::link(&id,Some(&revision.get_untracked()))){error.set(Some(e.message().into()));}}>"Inspect proposal revision"</button></div>
                {p.review_evidence.is_empty().then(||view!{<p>"No source review evidence has been recorded."</p>})}
                <div class="review-evidence">{p.review_evidence.iter().map(|e|{
                    let exact=e.candidate_revision==p.candidate_revision&&e.candidate_digest==p.candidate_digest&&e.base_schema_release_ids==p.base_schema_release_ids;
                    view!{<article class="panel"><h3>{e.authority_id.0.clone()}</h3><p><strong>{proposals::decision_label(&e.decision)}</strong>" · "{proposals::verification_label(&e.verification_state)}</p><p>{if exact{"Evidence names this candidate and these baselines."}else{"Evidence is for a different candidate or baseline; it does not approve this candidate."}}</p><dl class="definition-fields"><dt>"Source repository"</dt><dd><SourceLink uri=e.source_repository.clone()/></dd><dt>"Evidence"</dt><dd><SourceLink uri=e.evidence_uri.clone()/></dd><dt>"Reviewer"</dt><dd>{e.reviewer_id.clone()}</dd><dt>"Policy revision"</dt><dd>{e.policy_revision.0.clone()}</dd><dt>"Candidate revision"</dt><dd>{e.candidate_revision.0.clone()}</dd><dt>"Candidate digest"</dt><dd class="record-id">{e.candidate_digest.clone()}</dd><dt>"Last verified"</dt><dd>{match &e.verified_at{Nullable::Null=>"Not verified".into(),Nullable::Value(t)=>t.0.clone()}}</dd><dt>"Reviewed baselines"</dt><dd>{e.base_schema_release_ids.iter().map(|id|view!{<p>{id.0.clone()}</p>}).collect_view()}</dd></dl></article>}
                }).collect_view()}</div>
            }
        })}
        <Show when=move||!history.get().is_empty()><h3>"Earlier revisions seen in this session"</h3><ul>{move||record.get().map(|r|history.get().into_iter().map(|revision|view!{<li><a href=proposals::link(&r.id.0,Some(&revision)) target="_blank" rel="noopener">{revision.clone()}</a></li>}).collect_view())}</ul></Show>
        {(!readonly&&ready.supports("export_schema_review_package")).then(||view!{<h3>"Download the source review package"</h3><p>"The package contains the exact saved candidate, its diff and source submission instructions. Submit it through each source repository’s contribution process."</p><button class="secondary" disabled=move||disabled.get() on:click=download.clone()>"Download review package"</button><Show when=move||downloading.get()><p role="status">"Preparing review package download…"</p></Show>})}
        {(!readonly&&ready.supports("check_schema_proposal_review")).then(||view!{<h3>"Verify source review evidence"</h3><p>"Provide evidence from the source maintainers. OpenMIS verifies repository authority, policy, reviewer decisions and the exact candidate. A local administrator cannot supply approval here."</p><fieldset disabled=move||disabled.get()><label for="proposal-evidence">"Source review links (one per line)"</label><textarea id="proposal-evidence" prop:value=move||evidence.get() on:input=move|e|evidence.set(event_target_value(&e))></textarea><button disabled=move||evidence.get().trim().is_empty() on:click=check.clone()>"Check source review"</button></fieldset>})}
        <Show when=move||dirty.get()><p class="muted">"Save your changes before exporting or checking review evidence."</p></Show>
        {move||error.get().map(|message|view!{<p class="error" role="alert">{message}</p>})}
    </section></Show>}
}
#[component]
fn SourceLink(uri: String) -> impl IntoView {
    match catalog::source_link(&uri) {
        Some(href) => {
            view! {<a href=href target="_blank" rel="noopener noreferrer">{uri}</a>}.into_any()
        }
        None => view! {<span>{uri}</span>}.into_any(),
    }
}
