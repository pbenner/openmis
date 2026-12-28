use crate::{
    app::Context,
    browser,
    state::{operation_label, operation_terminal},
    transport::UiError,
};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

fn operation_link(id: &str) -> String {
    format!(
        "/operations/{}",
        percent_encoding::utf8_percent_encode(id, percent_encoding::NON_ALPHANUMERIC)
    )
}
#[component]
pub fn Operations() -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let page = RwSignal::new(None::<Result<dto::OperationPage, UiError>>);
    let serial = Arc::new(AtomicU64::new(0));
    Effect::new(move || {
        let current = cursor.get();
        let _refresh = refresh.get();
        let context = context.clone();
        let serial = serial.clone();
        let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
        page.set(None);
        spawn_local(async move {
            let result = context.client.list_operations(current.as_deref()).await;
            if context.current(generation) && serial.load(Ordering::SeqCst) == token {
                if result.as_ref().is_err_and(UiError::unauthenticated) {
                    context.expired();
                } else {
                    page.set(Some(result));
                }
            }
        });
    });
    view! {<div class="page-heading"><p class="eyebrow">"WORKSPACE ACTIVITY"</p><h1>"Operations"</h1><p>"Follow accepted work through to its recorded outcome."</p></div>
        <div class="toolbar"><button class="secondary" disabled=move||page.get().is_none() on:click=move|_|refresh.update(|n|*n+=1)>"Refresh"</button><button class="quiet" disabled=move||cursor.get().is_none() on:click=move|_|cursor.set(None)>"First page"</button></div>
        {move||match page.get(){None=>view!{<div class="panel" role="status">"Loading operations…"</div>}.into_any(),Some(Err(error))=>view!{<div class="panel error" role="alert">{error.message().to_owned()}</div>}.into_any(),Some(Ok(page))=>{
            let next=match page.page.next_cursor{Nullable::Value(value)=>Some(value),Nullable::Null=>None};
            if page.items.is_empty(){view!{<section class="panel empty-state"><h2>"No operations to show"</h2><p>"Work you can access will appear here after it is accepted."</p></section>}.into_any()}else{view!{
                <div class="panel table-panel"><table><caption class="visually-hidden">"Currently visible operations"</caption><thead><tr><th scope="col">"Operation"</th><th scope="col">"Status"</th><th scope="col">"Updated"</th></tr></thead><tbody>
                {page.items.into_iter().map(|operation|view!{<tr><td><a href=operation_link(&operation.id.0)>{operation.operation_id.replace('_'," ")}</a><span class="record-id">{operation.id.0}</span></td><td><span class="status-pill">{operation_label(&operation.state)}</span></td><td><time>{operation.updated_at.0}</time></td></tr>}).collect_view()}
                </tbody></table></div><div class="pagination"><button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next page"</button></div>
            }.into_any()}
        }}}
    }
}
type Receipt = RwSignal<Option<Result<dto::Operation, UiError>>>;
fn poll(context: Context, id: String, generation: u64, serial: Arc<AtomicU64>, data: Receipt) {
    let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
    let deadline = js_sys::Date::now() + 30.0 * 60.0 * 1000.0;
    spawn_local(async move {
        for _ in 0..900 {
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            let result = context.client.get_operation(&id).await;
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            let terminal = !result
                .as_ref()
                .is_ok_and(|operation| !operation_terminal(&operation.state));
            if result.as_ref().is_err_and(UiError::unauthenticated) {
                context.expired();
                return;
            }
            data.set(Some(result));
            if terminal || js_sys::Date::now() >= deadline {
                return;
            }
            if browser::delay(2000).await.is_err() {
                return;
            }
        }
    });
}
#[component]
pub fn OperationStatus(id: String, can_cancel: bool) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let data: Receipt = RwSignal::new(None);
    let serial = Arc::new(AtomicU64::new(0));
    let busy = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    let pending = RwSignal::new(None::<(String, String)>);
    let stopped = serial.clone();
    on_cleanup(move || {
        stopped.fetch_add(1, Ordering::SeqCst);
    });
    poll(
        context.clone(),
        id.clone(),
        generation,
        serial.clone(),
        data,
    );
    let reload = context.clone();
    let reload_id = id.clone();
    let reload_serial = serial.clone();
    let cancel = context.clone();
    let cancel_id = id.clone();
    let cancel_serial = serial.clone();
    view! {<div class="page-heading"><a class="back-link" href="/operations">"← All operations"</a><p class="eyebrow">"WORKSPACE ACTIVITY"</p><h1>"Operation status"</h1><p class="record-id">{id}</p></div>
        <div class="toolbar"><button class="secondary" disabled=move||busy.get() on:click=move|_|poll(reload.clone(),reload_id.clone(),generation,reload_serial.clone(),data)>"Refresh status"</button>
            <Show when=move||can_cancel><button class="danger-outline" disabled=move||busy.get() || !matches!(data.get(),Some(Ok(ref operation)) if operation.cancellable) on:click={let cancel=cancel.clone();let cancel_id=cancel_id.clone();let cancel_serial=cancel_serial.clone();move|_|{
                if busy.get_untracked(){return;}let Some(Ok(operation))=data.get_untracked()else{return;};if !operation.cancellable{return;}
                let intent=match pending.get_untracked(){Some(intent)=>intent,None=>match browser::random_key(){Ok(key)=>(key,operation.revision.0),Err(error)=>{message.set(Some(error.message().into()));return;}}};
                pending.set(Some(intent.clone()));busy.set(true);message.set(None);let context=cancel.clone();let id=cancel_id.clone();let serial=cancel_serial.clone();
                spawn_local(async move {
                    let result=context.client.cancel_operation(&id,&intent.0,&intent.1,None).await;
                    if !context.current(generation){return;}
                    busy.set(false);
                    match result {Ok(_)=>message.set(Some("Cancellation was requested. This operation remains pending until cleanup is verified.".into())),Err(error) if error.unauthenticated()=>{context.expired();return;},Err(error)=>{if matches!(&error,UiError::Problem(problem) if problem.status.as_u64()==Some(412)){pending.set(None);}message.set(Some(error.message().into()));}}
                    poll(context,id,generation,serial,data);
                });
            }}>{move||if busy.get(){"Requesting cancellation…"}else{"Cancel pending work"}}</button></Show>
        </div>
        {move||message.get().filter(|_|!matches!(data.get(),Some(Ok(ref operation)) if operation_terminal(&operation.state))).map(|text|view!{<p class="notice" role="status" aria-live="polite">{text}</p>})}
        {move||match data.get(){None=>view!{<section class="panel" role="status">"Loading operation…"</section>}.into_any(),Some(Err(error))=>view!{<section class="panel error" role="alert"><h2>"Status unavailable"</h2><p>{error.message().to_owned()}</p><p>"A lost connection does not mean that the operation failed. Refresh its status before trying the original action again."</p></section>}.into_any(),Some(Ok(operation))=>view!{<ReceiptView operation=operation/>}.into_any()}}
    }
}
#[component]
fn ReceiptView(operation: dto::Operation) -> impl IntoView {
    let state = operation_label(&operation.state);
    let terminal = operation_terminal(&operation.state);
    let description = crate::management::outcome_description(&operation);
    let follow = crate::management::result_link(&operation);
    let result=match operation.result {
        Presence::Present(dto::OperationResult::OperationStatus{value})=>view!{<section class="result"><h3>"Cancellation request recorded"</h3><p>"Follow the original operation for its final outcome."</p><a href=operation_link(&value.operation_id.0)>"View original operation"</a><p>{format!("State when requested: {}",operation_label(&value.state))}</p></section>}.into_any(),
        Presence::Present(result)=>{let value=serde_json::to_value(result).unwrap_or_default();let kind=value["kind"].as_str().unwrap_or("result").replace('_'," ");let id=value["value"]["id"].as_str().unwrap_or_default().to_owned();view!{<section class="result"><h3>"Recorded result"</h3><p>{kind}</p><p class="record-id">{id}</p></section>}.into_any()},
        Presence::Missing if matches!(operation.result_pruned,Presence::Present(true))=>{let identity=match operation.result_identity {Presence::Present(identity)=>identity.id.0,Presence::Missing=>String::new()};view!{<section class="result"><h3>"Result details are no longer retained"</h3><p>"The completed outcome and result identity are still recorded. Do not repeat this operation to retrieve its result."</p><p class="record-id">{identity}</p></section>}.into_any()},
        _=>().into_any(),
    };
    view! {<section class="panel status-panel"><div class="status-heading" role="status" aria-live="polite"><span class="status-pill">{state}</span><h2>{operation.operation_id.replace('_'," ")}</h2></div><p>{description}</p>
        <dl class="details"><dt>"Accepted"</dt><dd><time>{operation.accepted_at.0}</time></dd><dt>"Updated"</dt><dd><time>{operation.updated_at.0}</time></dd></dl>
        {if !terminal{Some(view!{<p class="muted">"Status checks stop after 30 minutes. Use Refresh status to check again."</p>})}else{None}}
        {match operation.error {Presence::Present(error)=>Some(view!{<div class="error" role="alert"><p>{error.detail}</p><p class="muted">{format!("{} · Reference {}",error.code,error.trace_id)}</p></div>}),Presence::Missing=>None}}
        {result}
        {follow.map(|(href,label)|view!{<a class="button" href=href>{label}</a>})}
    </section>}
}
