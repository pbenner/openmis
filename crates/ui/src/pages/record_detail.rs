use crate::components::navigation::RecordLink;
use crate::{
    app::Context, components::load::Load, records, state::ReadySession, transport::UiError,
};
use leptos::prelude::*;
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
#[component]
pub fn RecordDetail(kind: dto::EntityKind, id: String, ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let load = Load::<dto::Entity>::new();
    let data = load.data;
    let refresh = RwSignal::new(0_u64);
    let notice = RwSignal::new(None::<String>);
    let restricted = load.clone();
    provide_context(crate::components::receipt::AccessRefresh(Callback::new(
        move |()| {
            notice.set(None);
            restricted.replace(Err(UiError::access_changed()));
        },
    )));
    let completed = Callback::new(move |message: String| {
        notice.set(Some(message));
        refresh.update(|n| *n += 1);
    });
    let query = crate::browser::window()
        .ok()
        .and_then(|w| w.location().search().ok())
        .unwrap_or_default();
    let navigation = crate::search::Navigation::from_query(&query);
    let navigation_error = navigation.as_ref().err().copied();
    let navigation = navigation.unwrap_or_default();
    let origin = navigation.origin_link(&dto::EntityRef {
        kind: kind.clone(),
        id: dto::Id(id.clone()),
    });
    let origin_error = origin.as_ref().err().copied();
    let origin = origin.ok().flatten();
    let previous = navigation.previous_link().ok().flatten();
    let results = navigation.results.as_ref().and_then(|v| v.url().ok());
    let back_label = if previous.is_some() {
        "← Previous record"
    } else if results.is_some() {
        "← Search results"
    } else {
        "← Workspace"
    };
    let back = previous
        .or_else(|| results.clone())
        .unwrap_or_else(|| "/workspace".into());
    provide_context(crate::components::navigation::RecordLinks {
        navigation,
        source: dto::EntityRef {
            kind: kind.clone(),
            id: dto::Id(id.clone()),
        },
    });
    let loading = context.clone();
    Effect::new(move || {
        let _ = refresh.get();
        let client = loading.client.clone();
        let kind = kind.clone();
        let id = id.clone();
        load.fetch(loading.clone(), generation, async move {
            let record = client.get_entity(&kind, &id).await?;
            if record.kind != kind || record.id.0 != id {
                return Err(UiError::Protocol);
            }
            Ok(record)
        });
    });
    let can_edit = ready.supports("update_entity")
        && ready.capabilities.write_mode == dto::CapabilitiesWriteMode::Enabled;
    view! {{origin_error.map(|message|view!{<p class="error" role="alert">{message}</p>})}{navigation_error.map(|message|view!{<p class="error" role="alert">{message}</p>})}<div class="toolbar"><a class="back-link" href=back>{back_label}</a>{origin.map(|href|view!{<a href=href>"Return to original record"</a>})}{results.map(|href|view!{<a href=href>"Return to search results"</a>})}</div><div class="toolbar"><button class="secondary" on:click=move|_|refresh.update(|n|*n+=1)>"Refresh record"</button></div>{move||notice.get().map(|message|view!{<p class="notice" role="status">{message}</p>})}
        {move||match data.get(){None=>view!{<p role="status">"Loading record…"</p>}.into_any(),Some(Err(e))=>view!{<section class="panel"><h1>"Record unavailable"</h1><p class="error" role="alert">{e.message().to_owned()}</p></section>}.into_any(),Some(Ok(record))=>view!{<div class="page-heading"><p class="eyebrow">{records::label(&record.kind)}</p><h1>{record.code.clone()}</h1></div><section class="panel"><h2>"Record details"</h2><dl class="definition-fields"><dt>"Identifier"</dt><dd class="record-id">{record.id.0.clone()}</dd><dt>"Revision"</dt><dd class="record-id">{record.revision.0.clone()}</dd><dt>"Lifecycle"</dt><dd>{record.lifecycle.clone()}</dd><dt>"Type"</dt><dd>{match &record.type_code{Presence::Present(Nullable::Value(code))=>code.clone(),_=>"Not typed".into()}}</dd><dt>"Location"</dt><dd><Location value=record.placement.clone()/></dd><dt>"Created"</dt><dd>{attribution(&record.created)}</dd><dt>"Modified"</dt><dd>{attribution(&record.modified)}</dd></dl>
            {match &record.description{Presence::Present(Nullable::Value(description))=>Some(view!{<p class="record-description">{description.clone()}</p>}),_=>None}}
            {can_edit.then(||view!{<a class="button" href=records::edit_link(&record.kind,&record.id.0)>"Edit record"</a>})}
        </section><section class="panel"><h2>"Metadata"</h2>{record.properties.0.is_empty().then(||view!{<p>"No property values are available for this record."</p>})}<dl class="definition-fields">{record.properties.0.iter().map(|(code,value)|view!{<dt>{code.clone()}</dt><dd><Property value=value.clone()/></dd>}).collect_view()}</dl></section><crate::components::relations::Relations record=(*record).clone() ready=ready.clone() context=context.clone() generation=generation/><crate::components::files::Files record=(*record).clone() ready=ready.clone() context=context.clone() generation=generation/>{ready.supports("list_history").then(||view!{<crate::components::history::History owner=dto::EntityRef{kind:record.kind.clone(),id:record.id.clone()} context=context.clone() generation=generation/>})}<crate::components::lifecycle::Lifecycle record=(*record).clone() ready=ready.clone() context=context.clone() generation=generation completed=completed/>}.into_any()}}
    }
}
fn attribution(value: &Presence<dto::Attribution>) -> String {
    match value {
        Presence::Present(a) => format!(
            "{} · {}",
            match &a.actor_id {
                Nullable::Value(id) => id.0.as_str(),
                Nullable::Null => "Actor unavailable",
            },
            match &a.at {
                Nullable::Value(time) => time.0.as_str(),
                Nullable::Null => "Time unavailable",
            }
        ),
        Presence::Missing => "Not available".into(),
    }
}
#[component]
fn Location(value: Presence<Nullable<dto::Placement>>) -> impl IntoView {
    match value{Presence::Present(Nullable::Value(p))=>match (records::parent_kind(&p.kind),p.parent_id){(Some(kind),Presence::Present(id))=>view!{<RecordLink kind=kind id=id.0.clone() label=format!("{} · {}",records::placement_label(&p.kind),id.0)/>}.into_any(),_=>records::placement_label(&p.kind).into_any()},_=>"No location available".into_any()}
}
#[component]
fn Property(value: Nullable<dto::PropertyValue>) -> impl IntoView {
    match value {
        Nullable::Null => view! {<span class="muted">"Unset"</span>}.into_any(),
        Nullable::Value(dto::PropertyValue::Variant1(dto::ScalarValue::Object { value })) => {
            view! {<RecordLink kind=value.kind.clone() id=value.id.0.clone() label=value.id.0.clone()/>}
                .into_any()
        }
        Nullable::Value(value) => {
            let text = match &value {
                dto::PropertyValue::Variant1(scalar) => match scalar {
                    dto::ScalarValue::Text { value }
                    | dto::ScalarValue::MultilineText { value }
                    | dto::ScalarValue::Date { value }
                    | dto::ScalarValue::Hyperlink { value }
                    | dto::ScalarValue::Xml { value } => value.clone(),
                    dto::ScalarValue::Integer { value } => value.0.clone(),
                    dto::ScalarValue::Real { value } => value.0.clone(),
                    dto::ScalarValue::Boolean { value } => value.to_string(),
                    dto::ScalarValue::Timestamp { value } => value.0.clone(),
                    dto::ScalarValue::Json { value } => value.0.clone(),
                    dto::ScalarValue::Vocabulary { value } => {
                        format!("{} · {}", value.term_code, value.vocabulary_code)
                    }
                    dto::ScalarValue::Object { value } => value.id.0.clone(),
                },
                dto::PropertyValue::Variant2(_) => serde_json::to_string_pretty(&value)
                    .unwrap_or_else(|_| "Value unavailable".into()),
            };
            view!{<pre class="record-property-value">{if text.is_empty(){"(empty text)".into()}else{text}}</pre>}.into_any()
        }
    }
}
