use super::management::{Form, Intent, RequestFeedback};
use crate::{app::Context, state::ReadySession, transport::UiError};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{dto, values::Presence};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
fn supports(caps: &dto::Capabilities, operation: &str) -> bool {
    caps.operations.iter().any(|o| o == operation)
}
fn profiles(caps: &dto::Capabilities) -> Vec<dto::CompatibilityProfileSummary> {
    match &caps.compatibility_profiles {
        Presence::Present(p) => p.clone(),
        Presence::Missing => vec![],
    }
}
#[component]
pub fn Compatibility(ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let caps = RwSignal::new(ready.capabilities);
    let selected = RwSignal::new(
        profiles(&caps.get_untracked())
            .first()
            .map(|p| p.id.clone())
            .unwrap_or_default(),
    );
    let report = RwSignal::new(None::<Result<dto::CompatibilityReport, UiError>>);
    let refresh = RwSignal::new(0_u64);
    let form = Form::new();
    let serial = Arc::new(AtomicU64::new(0));
    let cleanup = serial.clone();
    on_cleanup(move || {
        cleanup.fetch_add(1, Ordering::SeqCst);
    });
    let load = context.clone();
    Effect::new(move || {
        let _ = refresh.get();
        let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
        let serial = serial.clone();
        let context = load.clone();
        report.set(None);
        spawn_local(async move {
            let capabilities = context.client.get_capabilities().await;
            let result = match &capabilities {
                Ok(c) if c.api_version == "1" => context.client.get_compatibility().await,
                Ok(_) => Err(UiError::Incompatible),
                Err(e) => Err(e.clone()),
            };
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            if result.as_ref().is_err_and(UiError::unauthenticated) {
                context.expired();
                return;
            }
            if let Ok(value) = capabilities {
                let choices = profiles(&value);
                if !choices.iter().any(|p| p.id == selected.get_untracked()) {
                    selected.set(choices.first().map(|p| p.id.clone()).unwrap_or_default());
                }
                caps.set(value);
            }
            report.set(Some(result));
        });
    });
    let assess = context.clone();
    let handover = context.clone();
    view! {
        <div class="page-heading"><p class="eyebrow">"INSTALLATION"</p><h1>"Compatibility"</h1><p>"Review the installation before switching between openBIS and OpenMIS."</p></div>
        <div class="toolbar"><button class="secondary" disabled=move||report.get().is_none()||form.busy.get() on:click=move|_|refresh.update(|n|*n+=1)>"Refresh assessment"</button><a href="/operations">"View operations"</a></div>
        <section class="panel"><h2>"Run an assessment"</h2><p>"The server checks the installed databases and configured storage without changing research data."</p>
            <Show when=move||supports(&caps.get(),"create_compatibility_assessment")&&!profiles(&caps.get()).is_empty() fallback=||view!{<p class="notice">"An installation operator needs to configure an assessment profile before a new assessment can run."</p>}>
                <div class="management-form"><label for="assessment-profile">"Assessment profile"</label><select id="assessment-profile" prop:value=move||selected.get() disabled=move||form.disabled() on:change=move|event|selected.set(event_target_value(&event))>{move||profiles(&caps.get()).into_iter().map(|p|view!{<option value=p.id>{p.label}</option>}).collect_view()}</select>
                    <button disabled=move||form.disabled()||selected.get().is_empty() on:click={let context=assess.clone();move|_|form.submit(context.clone(),generation,Intent::Assessment(dto::CompatibilityAssessmentRequest{profile_id:selected.get_untracked(),include_storage:Presence::Present(true)}))}>"Run assessment"</button>
                </div>
            </Show>
        </section>
        <RequestFeedback form=form context=context.clone() generation=generation/>
        {move||match report.get() {
            None=>view!{<section class="panel" role="status">"Loading the latest assessment…"</section>}.into_any(),
            Some(Err(UiError::Problem(p))) if p.status.as_u64()==Some(404)=>view!{<section class="panel empty-state"><h2>"No assessment recorded"</h2><p>"Run an assessment when a local profile is available. A missing report does not establish compatibility."</p></section>}.into_any(),
            Some(Err(error))=>view!{<section class="panel error" role="alert"><h2>"Assessment unavailable"</h2><p>{error.message().to_owned()}</p></section>}.into_any(),
            Some(Ok(report))=>view!{<ReportView report=report.clone()/><HandoverRequest report=report capabilities=caps.get() form=form context=handover.clone() generation=generation/>}.into_any(),
        }}
    }
}
#[component]
fn ReportView(report: dto::CompatibilityReport) -> impl IntoView {
    let label = match report.state {
        dto::CompatibilityReportState::Compatible => "Compatible for the certified capabilities",
        dto::CompatibilityReportState::Incompatible => "Compatibility blockers found",
        dto::CompatibilityReportState::Incomplete => "Assessment incomplete",
    };
    let capabilities = report.certified_capabilities;
    view! {<section class="panel"><p class="eyebrow">"LATEST RECORDED ASSESSMENT"</p><h2>{label}</h2><p class="muted">"This report records an observation. Switching writers still requires verified retirement and activation."</p>
        <dl class="details"><dt>"openBIS release"</dt><dd>{report.release}</dd><dt>"Assessed"</dt><dd><time>{report.created_at.0}</time></dd><dt>"Database revisions"</dt><dd>{report.database_revision}</dd><dt>"Report"</dt><dd class="record-id">{report.id.0}</dd></dl>
        {if report.issues.is_empty(){view!{<p>"No issues were recorded by this assessment."</p>}.into_any()}else{view!{<h3>"Findings and next steps"</h3><ul class="findings">{report.issues.into_iter().map(|issue|view!{<li><strong>{issue.description}</strong><p>{issue.remediation}</p><p class="muted">{format!("{} · {}",issue.resource,issue.code)}</p></li>}).collect_view()}</ul>}.into_any()}}
        <h3>"Certified capabilities"</h3>{if capabilities.is_empty(){view!{<p>"No capabilities are certified by this report."</p>}.into_any()}else{view!{<ul>{capabilities.into_iter().map(|c|view!{<li>{c}</li>}).collect_view()}</ul>}.into_any()}}
    </section>}
}
#[component]
fn HandoverRequest(
    report: dto::CompatibilityReport,
    capabilities: dto::Capabilities,
    form: Form,
    context: Context,
    generation: u64,
) -> impl IntoView {
    let available = supports(&capabilities, "create_handover");
    let enrolled = capabilities.epoch.0 != "0"
        && capabilities.active_family != dto::CapabilitiesActiveFamily::None;
    let compatible = report.state == dto::CompatibilityReportState::Compatible;
    let source = match capabilities.active_family {
        dto::CapabilitiesActiveFamily::Openbis => "openbis",
        dto::CapabilitiesActiveFamily::Openmis => "openmis",
        dto::CapabilitiesActiveFamily::None => "none",
    };
    let target = RwSignal::new(
        if source == "openbis" {
            "openmis"
        } else {
            "openbis"
        }
        .to_owned(),
    );
    let blocked = capabilities.write_mode == dto::CapabilitiesWriteMode::Blocked;
    let epoch = capabilities.epoch;
    let report_id = report.id;
    view! {<section class="panel"><h2>"Switch application ownership"</h2><p>"Only one application family can write at a time. Requesting a handover closes new changes while accepted work finishes."</p>
        {(!compatible).then(||view!{<p class="notice">"Resolve the assessment findings before requesting a transfer."</p>})}
        {(!enrolled).then(||view!{<p class="notice">"An installation operator must enroll the current legacy generation locally before a transfer can be requested."</p>})}
        <div class="management-form"><label for="handover-target">"Next application"</label><select id="handover-target" prop:value=move||target.get() disabled=move||form.disabled() on:change=move|event|target.set(event_target_value(&event))><option value="openmis">"OpenMIS"</option><option value="openbis">"openBIS"</option></select>
            <button disabled=move||form.disabled()||!available||!enrolled||!compatible||(target.get()==source&&!blocked) on:click=move|_|{
                let next=if target.get_untracked()=="openmis"{dto::CreateHandoverRequestTargetFamily::Openmis}else{dto::CreateHandoverRequestTargetFamily::Openbis};
                form.submit(context.clone(),generation,Intent::Create(dto::CreateHandoverRequest{target_family:next,expected_epoch:epoch.clone(),compatibility_report_id:report_id.clone()}));
            }>"Request handover"</button>
        </div><p class="muted">"The local operator must retire the outgoing writer, settle pending work and verify the next generation. This screen cannot start host processes or grant database access."</p>
    </section>}
}
