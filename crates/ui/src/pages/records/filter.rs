//! Property formats and choices come from the public metadata definition.
use crate::{
    app::Context,
    components::load::Load,
    forms::{
        fields::FieldControl,
        model::{Field, Input, InputMode},
    },
    search,
    transport::UiError,
};
use leptos::prelude::*;
#[component]
pub fn MetadataFilter(
    context: Context,
    generation: u64,
    added: Callback<openmis_contracts::dto::FilterExpression>,
) -> impl IntoView {
    let code = RwSignal::new(String::new());
    let load = Load::<Field>::new();
    let data = load.data;
    let loading = context.clone();
    let fetch = move |_| {
        let requested = code.get_untracked();
        let client = loading.client.clone();
        if requested.is_empty() || requested.len() > 512 {
            return;
        }
        load.fetch(loading.clone(), generation, async move {
            let definition = client.get_property_definition(&requested).await?;
            if definition.code != requested {
                return Err(UiError::Protocol);
            }
            Field::search(&definition).map_err(|detail| {
                UiError::Problem(Box::new(openmis_contracts::dto::Problem {
                    r#type: "about:blank".into(),
                    title: "Filter unavailable".into(),
                    status: 422.into(),
                    detail: detail.into(),
                    code: "unsupported_filter_property".into(),
                    trace_id: "client-observation".into(),
                    field_errors: vec![],
                    operation_id: Default::default(),
                    current_revision: Default::default(),
                    retryable: Default::default(),
                }))
            })
        });
    };
    view! {<details class="panel"><summary>"Add a metadata filter"</summary><p>"Load a property definition to use its value format and choices."</p><label for="search-property-code">"Metadata property code"</label><input id="search-property-code" maxlength="512" prop:value=move||code.get() on:input=move|e|code.set(event_target_value(&e))/><button type="button" class="secondary" on:click=fetch>"Load property"</button>
        {move||match data.get(){None=>().into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(field)) if field.code==code.get()=>view!{<PropertyPredicate field=(*field).clone() context=context.clone() generation=generation added=added/>}.into_any(),_=>().into_any()}}
    </details>}
}
#[component]
fn PropertyPredicate(
    field: Field,
    context: Context,
    generation: u64,
    added: Callback<openmis_contracts::dto::FilterExpression>,
) -> impl IntoView {
    let input = RwSignal::new(Input {
        mode: InputMode::Value,
        ..Default::default()
    });
    let operator = RwSignal::new("eq".to_owned());
    let error = RwSignal::new(None::<String>);
    let options = field.search_operators();
    let field = StoredValue::new(field);
    let submit = move |_| {
        let result = (|| {
            let field = field.get_value();
            let op = operator.get_untracked();
            if !field.search_operators().iter().any(|(code, _)| *code == op) {
                return Err("Choose an operator supported by this property.");
            }
            let value = if matches!(op.as_str(), "is_set" | "is_null") {
                None
            } else {
                Some(field.search_value(&input.get_untracked())?)
            };
            search::predicate(&format!("property:{}", field.code), &op, value)
        })();
        match result {
            Ok(predicate) => {
                error.set(None);
                added.run(predicate);
            }
            Err(message) => error.set(Some(message.into())),
        }
    };
    view! {<section class="search-property-filter"><h3>{field.with_value(|f|format!("{} · {}",f.label,f.code))}</h3><label for="search-property-operator">"Comparison"</label><select id="search-property-operator" prop:value=move||operator.get() on:change=move|e|{operator.set(event_target_value(&e));error.set(None);}>{options.iter().map(|(value,label)|view!{<option value=*value>{*label}</option>}).collect_view()}</select>
        <Show when=move||!matches!(operator.get().as_str(),"is_set"|"is_null")><FieldControl field=field.get_value() input=input disabled=Signal::derive(||false) error=Signal::derive(move||error.get()) context=context.clone() generation=generation editing=false search=true/></Show>
        <p class="error" role="alert">{move||error.get()}</p><button type="button" class="secondary" on:click=submit>"Add filter to view"</button>
    </section>}
}
