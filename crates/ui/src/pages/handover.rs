use super::management::{Form, Intent, RequestFeedback};
use crate::{
    app::Context,
    browser,
    management::{check_label, handover_guidance, handover_label, handover_terminal},
    transport::UiError,
};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{dto, values::Presence};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
type Data = RwSignal<Option<Result<dto::Handover, UiError>>>;
fn poll(context: Context, id: String, generation: u64, serial: Arc<AtomicU64>, data: Data) {
    let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
    spawn_local(async move {
        let deadline = js_sys::Date::now() + 30.0 * 60.0 * 1000.0;
        for _ in 0..900 {
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            let result = context.client.get_handover(&id).await;
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            if result.as_ref().is_err_and(UiError::unauthenticated) {
                context.expired();
                return;
            }
            let stop = !result.as_ref().is_ok_and(|h| !handover_terminal(&h.state));
            data.set(Some(result));
            if stop || js_sys::Date::now() >= deadline {
                return;
            }
            if browser::delay(2000).await.is_err() {
                return;
            }
        }
    });
}
#[component]
pub fn Handover(id: String, can_update: bool) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let data: Data = RwSignal::new(None);
    let serial = Arc::new(AtomicU64::new(0));
    let cleanup = serial.clone();
    on_cleanup(move || {
        cleanup.fetch_add(1, Ordering::SeqCst);
    });
    let form = Form::new();
    poll(
        context.clone(),
        id.clone(),
        generation,
        serial.clone(),
        data,
    );
    let reload = context.clone();
    let reload_id = id.clone();
    view! {
        <div class="page-heading"><a class="back-link" href="/compatibility">"← Compatibility"</a><p class="eyebrow">"APPLICATION OWNERSHIP"</p><h1>"Handover"</h1><p class="record-id">{id}</p></div>
        <div class="toolbar"><button class="secondary" disabled=move||form.busy.get() on:click=move|_|poll(reload.clone(),reload_id.clone(),generation,serial.clone(),data)>"Refresh handover"</button><a href="/operations">"View operations"</a></div>
        {move||match data.get(){None=>view!{<section class="panel" role="status">"Loading handover…"</section>}.into_any(),Some(Err(e))=>view!{<section class="panel error" role="alert"><h2>"Handover status unavailable"</h2><p>{e.message().to_owned()}</p><p>"A lost connection does not establish failure or activation. Keep the existing writer restrictions in place and refresh the recorded status."</p></section>}.into_any(),Some(Ok(record))=>view!{<HandoverView record=record/>}.into_any()}}
        <RequestFeedback form=form context=context.clone() generation=generation/>
        <Actions data=data can_update=can_update form=form context=context generation=generation/>
    }
}
#[component]
fn HandoverView(record: dto::Handover) -> impl IntoView {
    let state = handover_label(&record.state);
    let guidance = handover_guidance(&record.state);
    let target = match record.target_family {
        dto::HandoverTargetFamily::Openbis => "openBIS",
        dto::HandoverTargetFamily::Openmis => "OpenMIS",
    };
    let completed = record.completed_checks;
    view! {<section class="panel"><div role="status" aria-live="polite"><span class="status-pill">{state}</span><h2>{format!("Transfer to {target}")}</h2></div><p>{guidance}</p>
        <dl class="details"><dt>"Ownership epoch"</dt><dd>{record.epoch.0}</dd><dt>"Last recorded change"</dt><dd><time>{record.updated_at.0}</time></dd></dl>
        <h3>"Recorded verification checks"</h3><p class="muted">"Operator notes do not satisfy these checks. The local controller repeats verification before activation."</p>
        <ul class="verification-list">{record.required_checks.into_iter().map(|check|{let done=completed.contains(&check);view!{<li><span class="status-pill">{if done{"Recorded"}else{"Pending"}}</span><span>{check_label(&check).to_owned()}</span></li>}}).collect_view()}</ul>
        {if record.blocking_reasons.is_empty(){view!{<p>"No blockers are recorded at this transition."</p>}.into_any()}else{view!{<div class="notice"><h3>"What needs attention"</h3><ul>{record.blocking_reasons.into_iter().map(|reason|view!{<li>{reason}</li>}).collect_view()}</ul></div>}.into_any()}}
        <p class="muted">"Pending status refreshes automatically for up to 30 minutes. Use Refresh handover if polling stops."</p>
    </section>}
}
#[component]
fn Actions(
    data: Data,
    can_update: bool,
    form: Form,
    context: Context,
    generation: u64,
) -> impl IntoView {
    let reason = RwSignal::new(String::new());
    let check = RwSignal::new(String::new());
    let observed = RwSignal::new(String::new());
    let reference = RwSignal::new(String::new());
    Effect::new(move || {
        if let Some(Ok(h)) = data.get()
            && check.get_untracked().is_empty()
        {
            check.set(h.required_checks.first().cloned().unwrap_or_default());
        }
    });
    let enabled = move || {
        can_update
            && !form.disabled()
            && data
                .get()
                .is_some_and(|h| h.is_ok_and(|h| !handover_terminal(&h.state)))
    };
    let advance = context.clone();
    let abort = context.clone();
    let evidence = context;
    view! {<Show when=move||can_update&&data.get().is_some_and(|h|h.is_ok_and(|h|!handover_terminal(&h.state)))>
        <section class="panel"><h2>"Operator actions"</h2><p>"These requests coordinate the transfer. Host actions and physical verification remain with the installation’s local operator."</p>
            <button disabled=move||!enabled() on:click={let context=advance.clone();move|_|if let Some(Ok(h))=data.get_untracked(){form.submit(context.clone(),generation,Intent::Update{id:h.id.0,revision:h.revision.0,input:dto::UpdateHandoverRequest{action:dto::UpdateHandoverRequestAction::Advance,evidence:Presence::Missing,reason:Presence::Missing}});}}>"Request next operator step"</button>
            <p class="muted">"A saved request does not mean that either writer has been enabled."</p>
        </section>
        <section class="panel"><h2>"Record an operator note"</h2><p>"Provide an evidence reference for independent verification. Do not enter credentials or commands. Notes never mark a check as passed."</p>
            <div class="management-form"><label for="evidence-check">"Check"</label><select id="evidence-check" prop:value=move||check.get() disabled=move||!enabled() on:change=move|e|check.set(event_target_value(&e))>{move||data.get().and_then(Result::ok).map(|h|h.required_checks).unwrap_or_default().into_iter().map(|c|view!{<option value=c.clone()>{check_label(&c).to_owned()}</option>}).collect_view()}</select>
                <label for="evidence-observation">"Observed result"</label><textarea id="evidence-observation" maxlength="2048" rows="3" prop:value=move||observed.get() disabled=move||!enabled() on:input=move|e|observed.set(event_target_value(&e))></textarea>
                <label for="evidence-reference">"Evidence reference"</label><input id="evidence-reference" maxlength="2048" prop:value=move||reference.get() disabled=move||!enabled() on:input=move|e|reference.set(event_target_value(&e))/>
                <button disabled=move||!enabled()||check.get().is_empty()||observed.get().trim().is_empty()||reference.get().trim().is_empty() on:click={let context=evidence.clone();move|_|if let Some(Ok(h))=data.get_untracked(){
                    let observed_at=js_sys::Date::new_0().to_iso_string().as_string().unwrap_or_default();
                    form.submit(context.clone(),generation,Intent::Update{id:h.id.0,revision:h.revision.0,input:dto::UpdateHandoverRequest{action:dto::UpdateHandoverRequestAction::RecordEvidence,evidence:Presence::Present(vec![dto::HandoverEvidence{check:check.get_untracked(),observed_value:observed.get_untracked(),evidence_ref:reference.get_untracked(),observed_at:dto::Timestamp(observed_at)}]),reason:Presence::Missing}});
                }}>"Save operator note"</button>
            </div>
        </section>
        <section class="panel"><h2>"Stop this transfer"</h2><p>"Aborting keeps writes closed. Restoring the previous application requires a fresh, verified transfer."</p>
            <div class="management-form"><label for="abort-reason">"Reason for stopping"</label><textarea id="abort-reason" maxlength="2048" rows="2" prop:value=move||reason.get() disabled=move||!enabled() on:input=move|e|reason.set(event_target_value(&e))></textarea>
                <button class="danger-outline" disabled=move||!enabled()||reason.get().trim().is_empty() on:click={let context=abort.clone();move|_|if let Some(Ok(h))=data.get_untracked(){form.submit(context.clone(),generation,Intent::Update{id:h.id.0,revision:h.revision.0,input:dto::UpdateHandoverRequest{action:dto::UpdateHandoverRequestAction::AbortBeforeActivation,evidence:Presence::Missing,reason:Presence::Present(reason.get_untracked())}});}}>"Abort before activation"</button>
            </div>
        </section>
    </Show>}
}
