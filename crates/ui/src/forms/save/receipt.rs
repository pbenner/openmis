use super::{Draft, FieldErrors, Intent, problem_fields};
use crate::{
    app::Context,
    browser,
    components::receipt::{Mutation, Receipt},
    forms::fields::field_id,
    transport::{Client, UiError},
};
use leptos::prelude::*;
use openmis_contracts::dto;
use std::{future::Future, pin::Pin};
use wasm_bindgen::JsCast;
impl Mutation for Intent {
    type Output = dto::Entity;
    fn operation(&self) -> &'static str {
        self.operation()
    }
    fn send(
        &self,
        client: Client,
        key: String,
    ) -> Pin<Box<dyn Future<Output = Result<dto::Operation, UiError>>>> {
        let intent = self.clone();
        Box::pin(async move {
            match intent {
                Intent::Create { kind, input } => client.create_entity(&kind, &key, &input).await,
                Intent::Update {
                    kind,
                    id,
                    revision,
                    input,
                } => {
                    client
                        .update_entity(&kind, &id, &key, &revision, &input)
                        .await
                }
            }
        })
    }
    fn accepted(&self, operation: &dto::Operation) -> Option<Self::Output> {
        self.result(operation)
    }
    fn message(&self, _: &dto::Entity) -> String {
        "Record saved.".into()
    }
}
#[derive(Clone)]
pub struct Save {
    pub receipt: Receipt<Intent>,
    pub fields: RwSignal<FieldErrors>,
}
impl Save {
    pub fn new(completed: impl Fn(dto::Entity) + Send + Sync + 'static) -> Self {
        Self {
            receipt: Receipt::new(completed),
            fields: RwSignal::new(FieldErrors::new()),
        }
    }
    pub fn locked(&self) -> bool {
        self.receipt.locked()
    }
    pub fn submit(&self, context: Context, generation: u64, draft: Draft, guided_supported: bool) {
        if self.locked() {
            return;
        }
        self.fields.set(FieldErrors::new());
        self.receipt.error.set(None);
        self.receipt.message.set(None);
        self.receipt.problem.set(None);
        match draft.intent(guided_supported) {
            Ok(intent) => self.receipt.submit(context, generation, intent),
            Err(errors) => {
                self.fields.set(errors);
                focus_summary();
            }
        }
    }
}
fn focus_summary() {
    // Run after the reactive error summary has been inserted into the DOM.
    leptos::task::spawn_local(async {
        if browser::delay(0).await.is_ok()
            && let Some(element) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id("record-errors"))
                .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        {
            let _ = element.focus();
        }
    });
}
#[component]
pub fn Feedback(
    form: Save,
    model: super::super::model::FormModel,
    context: Context,
    generation: u64,
    dirty: Signal<bool>,
) -> impl IntoView {
    let problem = form.receipt.problem;
    let fields = form.fields;
    let model = StoredValue::new(model);
    Effect::new(move || {
        if let Some(problem) = problem.get() {
            fields.set(model.with_value(|m| problem_fields(&problem, m)));
            focus_summary();
        }
    });
    let receipt_error = form.receipt.error;
    Effect::new(move || {
        if receipt_error.get().is_some() {
            focus_summary();
        }
    });
    view! {<Show when=move||!fields.with(|e|e.is_empty())||receipt_error.get().is_some()>
        <section id="record-errors" class="error-summary" tabindex="-1" role="alert" aria-label="Record could not be saved"><h2>"Review the record"</h2><p>"Your inputs have been kept."</p>
            <ul>{move||fields.get().into_iter().map(|(code,message)|{
                let target=match code.as_str(){"_code"=>Some("record-code".into()),"_placement"=>Some("record-placement".into()),"_form"=>None,_=>model.with_value(|m|m.field(&code).filter(|f|f.visible).map(|_|field_id(&code)))};
                view!{<li>{match target{Some(target)=>view!{<a href=format!("#{target}")>{message}</a>}.into_any(),None=>message.into_any()}}</li>}
            }).collect_view()}</ul>
        </section>
    </Show><crate::components::receipt::Feedback form=form.receipt context=context generation=generation dirty=dirty/>}
}
