//! Shared durable mutation receipt handling for editors.
//! Exact intents survive uncertain replies; polling never resubmits mutations.
use crate::{
    app::Context,
    browser, management,
    state::{operation_label, operation_terminal},
    transport::{Client, UiError},
};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{dto, values::Presence};
use std::{
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
pub trait Mutation: Clone + Send + Sync + 'static {
    type Output: Clone + Send + Sync + 'static;
    fn pending_label(&self) -> &'static str {
        "Save"
    }
    fn operation(&self) -> &'static str;
    fn send(
        &self,
        client: Client,
        key: String,
    ) -> Pin<Box<dyn Future<Output = Result<dto::Operation, UiError>>>>;
    fn accepted(&self, operation: &dto::Operation) -> Option<Self::Output>;
    fn message(&self, value: &Self::Output) -> String;
}
/// A record page can invalidate all of its dependent views when access changes.
#[derive(Clone, Copy)]
pub struct AccessRefresh(pub Callback<()>);
#[derive(Clone)]
struct Saved<M: Mutation> {
    key: String,
    intent: M,
}
#[derive(Clone)]
pub struct Receipt<M: Mutation> {
    pub busy: RwSignal<bool>,
    pending: RwSignal<Option<Arc<Saved<M>>>>,
    pub operation: RwSignal<Option<Arc<dto::Operation>>>,
    pub message: RwSignal<Option<String>>,
    pub error: RwSignal<Option<String>>,
    pub problem: RwSignal<Option<dto::Problem>>,
    serial: Arc<AtomicU64>,
    completed: Arc<dyn Fn(M::Output) + Send + Sync>,
    access_changed: Option<Callback<()>>,
}
impl<M: Mutation> Receipt<M> {
    pub fn new(completed: impl Fn(M::Output) + Send + Sync + 'static) -> Self {
        let serial = Arc::new(AtomicU64::new(0));
        let stopped = serial.clone();
        on_cleanup(move || {
            stopped.fetch_add(1, Ordering::SeqCst);
        });
        Self {
            busy: RwSignal::new(false),
            pending: RwSignal::new(None),
            operation: RwSignal::new(None),
            message: RwSignal::new(None),
            error: RwSignal::new(None),
            problem: RwSignal::new(None),
            serial,
            completed: Arc::new(completed),
            access_changed: use_context::<AccessRefresh>().map(|c| c.0),
        }
    }
    pub fn locked(&self) -> bool {
        self.pending.get().is_some()
    }
    fn record_problem(&self, problem: &dto::Problem) {
        self.problem.set(Some(problem.clone()));
        if matches!(problem.status.as_u64(), Some(403 | 404))
            && let Some(changed) = self.access_changed
        {
            changed.run(());
        }
    }
    pub fn submit(&self, context: Context, generation: u64, intent: M) {
        if self.pending.with_untracked(|p| p.is_some()) {
            return;
        }
        let key = match browser::random_key() {
            Ok(key) => key,
            Err(e) => {
                self.error.set(Some(e.message().into()));
                return;
            }
        };
        self.pending.set(Some(Arc::new(Saved { key, intent })));
        self.operation.set(None);
        self.send(context, generation);
    }
    fn send(&self, context: Context, generation: u64) {
        if self.busy.get_untracked() {
            return;
        }
        let Some(saved) = self.pending.get_untracked() else {
            return;
        };
        self.busy.set(true);
        self.error.set(None);
        self.problem.set(None);
        self.message.set(None);
        let token = self.serial.fetch_add(1, Ordering::SeqCst) + 1;
        let form = self.clone();
        spawn_local(async move {
            let result = saved
                .intent
                .send(context.client.clone(), saved.key.clone())
                .await;
            if !context.current(generation) || form.serial.load(Ordering::SeqCst) != token {
                return;
            }
            form.busy.set(false);
            match result {
                Ok(operation) => {
                    if operation.operation_id != saved.intent.operation() {
                        form.error.set(Some("The server returned a different operation. The save is unresolved; retry the same request.".into()));
                        return;
                    }
                    let operation = Arc::new(operation);
                    form.operation.set(Some(operation.clone()));
                    form.observe(context, generation, token, operation).await;
                }
                Err(e) if e.unauthenticated() => context.expired(),
                Err(e) => {
                    if let UiError::Problem(p) = &e {
                        form.record_problem(p);
                    }
                    if management::uncertain(&e) {
                        form.error.set(Some(format!("{} The save status is unknown. Retry the same request or inspect Operations.",e.message())));
                    } else {
                        form.pending.set(None);
                        form.error.set(Some(format!("{} Your edits are retained. For a revision conflict, inspect the latest revision before saving again.",e.message())));
                    }
                }
            }
        });
    }
    fn poll(&self, context: Context, generation: u64) {
        let Some(operation) = self.operation.get_untracked() else {
            return;
        };
        if operation_terminal(&operation.state) {
            return;
        }
        let form = self.clone();
        let token = self.serial.fetch_add(1, Ordering::SeqCst) + 1;
        spawn_local(async move {
            form.observe(context, generation, token, operation).await;
        });
    }
    async fn observe(
        &self,
        context: Context,
        generation: u64,
        token: u64,
        mut operation: Arc<dto::Operation>,
    ) {
        let deadline = js_sys::Date::now() + 30.0 * 60.0 * 1000.0;
        for _ in 0..900 {
            if !context.current(generation) || self.serial.load(Ordering::SeqCst) != token {
                return;
            }
            self.operation.set(Some(operation.clone()));
            self.error.set(None);
            self.problem.set(None);
            if operation_terminal(&operation.state) {
                if operation.state == dto::OperationState::Completed {
                    let value = self
                        .pending
                        .with_untracked(|p| p.as_ref().and_then(|p| p.intent.accepted(&operation)));
                    if let Some(value) = value {
                        let message = self.pending.with_untracked(|p| {
                            p.as_ref()
                                .map(|p| p.intent.message(&value))
                                .unwrap_or_default()
                        });
                        (self.completed)(value);
                        self.pending.set(None);
                        self.message.set(Some(message));
                    } else {
                        // Pruned results require explicit inspection. Keeping the
                        // editor locked prevents a duplicate create after success.
                        self.message.set(None);
                        self.error.set(Some("The save completed, but its exact result is unavailable here. Inspect the recorded operation before starting another change.".into()));
                    }
                } else {
                    self.pending.set(None);
                    self.message.set(None);
                    if let Presence::Present(p) = &operation.error {
                        self.record_problem(p);
                    }
                    self.error.set(Some(match &operation.error {
                        Presence::Present(p) => format!("{} Your edits are retained.", p.detail),
                        _ => "The save did not complete. Your edits are retained.".into(),
                    }));
                }
                return;
            }
            self.message.set(Some(format!(
                "{} pending: {}. The final outcome has not yet been published.",
                self.pending.with_untracked(|p| p
                    .as_ref()
                    .map(|p| p.intent.pending_label())
                    .unwrap_or("Request")),
                operation_label(&operation.state)
            )));
            if js_sys::Date::now() >= deadline {
                break;
            }
            if browser::delay(2000).await.is_err() {
                break;
            }
            if !context.current(generation) || self.serial.load(Ordering::SeqCst) != token {
                return;
            }
            let result = context.client.get_operation(&operation.id.0).await;
            if !context.current(generation) || self.serial.load(Ordering::SeqCst) != token {
                return;
            }
            match result {
                Ok(next)
                    if next.id == operation.id && next.operation_id == operation.operation_id =>
                {
                    operation = Arc::new(next)
                }
                Ok(_) => {
                    self.error.set(Some(
                        "The returned status belongs to another operation. The save is unresolved."
                            .into(),
                    ));
                    return;
                }
                Err(e) if e.unauthenticated() => {
                    context.expired();
                    return;
                }
                Err(e) => {
                    if context.current(generation) && self.serial.load(Ordering::SeqCst) == token {
                        if let UiError::Problem(p) = &e {
                            self.record_problem(p);
                        }
                        self.error.set(Some(format!(
                            "{} The save is still unresolved; refresh its status.",
                            e.message()
                        )));
                    }
                    return;
                }
            }
        }
        if context.current(generation) && self.serial.load(Ordering::SeqCst) == token {
            self.error.set(Some(
                "Automatic status checks stopped. Refresh save status before another change."
                    .into(),
            ));
        }
    }
}
#[component]
pub fn Feedback<M: Mutation>(
    form: Receipt<M>,
    context: Context,
    generation: u64,
    dirty: Signal<bool>,
    #[prop(default = "Refresh save status")] status_label: &'static str,
) -> impl IntoView {
    let send = form.clone();
    let send_context = context.clone();
    let poll = form.clone();
    let retry = form.clone();
    let known = form.clone();
    let pending = form.pending;
    view! {
        {move||form.message.get().filter(|_|pending.with(|p|p.is_some())||!dirty.get()).map(|message|view!{<p class="notice" role="status">{message}</p>})}
        {move||form.error.get().map(|message|view!{<p class="error" role="alert">{message}</p>})}
        <Show when=move||retry.pending.get().is_some()&&!retry.busy.get()&&retry.operation.get().is_none()><button on:click={let send=send.clone();let context=send_context.clone();move|_|send.send(context.clone(),generation)}>"Retry the same request"</button></Show>
        <Show when=move||known.operation.with(|o|o.as_ref().is_some_and(|o|!operation_terminal(&o.state)))><button class="secondary" on:click={let poll=poll.clone();let context=context.clone();move|_|poll.poll(context.clone(),generation)}>{status_label}</button></Show>
        {move||form.operation.get().map(|operation|view!{<p><a href=management::operation_link(&operation.id.0) target="_blank" rel="noopener">"Inspect recorded operation"</a></p>})}
        <Show when=move||form.busy.get()><p role="status">"Submitting request…"</p></Show>
    }
}
