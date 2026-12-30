use super::editor::Candidate;
use crate::{browser, catalog, proposals};
use leptos::prelude::*;
use openmis_contracts::bundle as b;
#[component]
pub(super) fn Additions(candidate: Candidate) -> impl IntoView {
    let kind = RwSignal::new("property".to_owned());
    let code = RwSignal::new(String::new());
    let label = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let namespace = RwSignal::new(candidate.bundle.with_untracked(|b| {
        b.as_ref()
            .and_then(|b| b.definitions.entity_types.first())
            .map(|t| t.r#ref.namespace.0.clone())
            .unwrap_or_default()
    }));
    let type_kind = RwSignal::new("object".to_owned());
    let data_type = RwSignal::new("VARCHAR".to_owned());
    let required = RwSignal::new(false);
    let owner = RwSignal::new(None::<usize>);
    let vocabulary = RwSignal::new(None::<usize>);
    let target = RwSignal::new(None::<usize>);
    let success = RwSignal::new(None::<String>);
    let add = move |_| {
        if candidate.disabled.get_untracked() || candidate.editing.get_untracked() {
            return;
        }
        let id = match browser::random_key() {
            Ok(id) => id,
            Err(e) => {
                candidate.error.set(Some(e.message().into()));
                return;
            }
        };
        let current = kind.get_untracked();
        let new_code = code.get_untracked();
        success.set(None);
        candidate.edit(|bundle| {
            let reference = b::DefinitionRef {
                namespace: b::Namespace(namespace.get_untracked()),
                code: b::Code(new_code.clone()),
            };
            match current.as_str() {
                "type" => proposals::add_type(
                    bundle,
                    b::EntityTypeRef {
                        namespace: reference.namespace,
                        code: reference.code,
                        kind: match type_kind.get_untracked().as_str() {
                            "collection" => b::EntityTypeRefKind::Collection,
                            "dataset" => b::EntityTypeRefKind::Dataset,
                            _ => b::EntityTypeRefKind::Object,
                        },
                    },
                    description.get_untracked(),
                    &id,
                ),
                "vocabulary" => {
                    proposals::add_vocabulary(bundle, reference, description.get_untracked(), &id)
                }
                "term" => {
                    let vocabulary = vocabulary
                        .get_untracked()
                        .and_then(|i| bundle.definitions.vocabularies.get(i))
                        .ok_or("Choose a vocabulary.")?
                        .r#ref
                        .clone();
                    proposals::add_term(
                        bundle,
                        &vocabulary,
                        new_code.clone(),
                        label.get_untracked(),
                        &id,
                    )
                }
                _ => {
                    let owner = owner
                        .get_untracked()
                        .and_then(|i| bundle.definitions.entity_types.get(i))
                        .ok_or("Choose the type that declares this property.")?
                        .r#ref
                        .clone();
                    let data_type = serde_json::from_value::<b::PropertyDefinitionDataType>(
                        serde_json::Value::String(data_type.get_untracked()),
                    )
                    .map_err(|_| "Choose a data type.")?;
                    let vocabulary =
                        if data_type == b::PropertyDefinitionDataType::CONTROLLEDVOCABULARY {
                            Some(
                                vocabulary
                                    .get_untracked()
                                    .and_then(|i| bundle.definitions.vocabularies.get(i))
                                    .ok_or("Choose a vocabulary.")?
                                    .r#ref
                                    .clone(),
                            )
                        } else {
                            None
                        };
                    let reference_target = if matches!(
                        data_type,
                        b::PropertyDefinitionDataType::OBJECT
                            | b::PropertyDefinitionDataType::SAMPLE
                    ) {
                        Some(
                            target
                                .get_untracked()
                                .and_then(|i| bundle.definitions.entity_types.get(i))
                                .ok_or("Choose a relationship target type.")?
                                .r#ref
                                .clone(),
                        )
                    } else {
                        None
                    };
                    proposals::add_property(
                        bundle,
                        &owner,
                        proposals::PropertyInput {
                            code: new_code.clone(),
                            label: label.get_untracked(),
                            description: description.get_untracked(),
                            data_type,
                            vocabulary,
                            reference_target,
                            required: required.get_untracked(),
                        },
                        &id,
                    )
                }
            }
        });
        if candidate.error.get_untracked().is_none() {
            success.set(Some(format!(
                "{new_code} added to this inactive candidate. Save the proposal to retain it."
            )));
            code.set(String::new());
            label.set(String::new());
            description.set(String::new());
        }
    };
    view! {<section class="panel"><h2>"Add a metadata definition"</h2><fieldset disabled=move||candidate.disabled.get()||candidate.editing.get()><div class="management-form">
        <label for="addition-kind">"Definition to add"</label><select id="addition-kind" prop:value=move||kind.get() on:change=move|e|kind.set(event_target_value(&e))><option value="property">"Property and assignment"</option><option value="type">"Type"</option><option value="vocabulary">"Vocabulary"</option><option value="term">"Vocabulary term"</option></select>
        <Show when=move||matches!(kind.get().as_str(),"type"|"vocabulary")><label for="addition-namespace">"Namespace"</label><input id="addition-namespace" maxlength="128" prop:value=move||namespace.get() on:input=move|e|namespace.set(event_target_value(&e))/></Show>
        <label for="addition-code">"New definition code"</label><input id="addition-code" maxlength="128" prop:value=move||code.get() on:input=move|e|code.set(event_target_value(&e))/>
        <Show when=move||matches!(kind.get().as_str(),"property"|"term")><label for="addition-label">"New definition label"</label><input id="addition-label" maxlength="1024" prop:value=move||label.get() on:input=move|e|label.set(event_target_value(&e))/></Show>
        <Show when=move||kind.get()!="term"><label for="addition-description">"New definition description"</label><textarea id="addition-description" maxlength="65536" prop:value=move||description.get() on:input=move|e|description.set(event_target_value(&e))></textarea></Show>
        <Show when=move||kind.get()=="type"><label for="addition-type-kind">"Type kind"</label><select id="addition-type-kind" prop:value=move||type_kind.get() on:change=move|e|type_kind.set(event_target_value(&e))><option value="object">"Object"</option><option value="collection">"Collection"</option><option value="dataset">"Dataset"</option></select><p class="muted">"New types start without inherited fields. Add their properties explicitly."</p></Show>
        <Show when=move||kind.get()=="property"><Picker candidate=candidate selected=owner id="property-owner" label="Declaring type" vocabularies=false objects_only=false/>
            <label for="addition-data-type">"Property data type"</label><select id="addition-data-type" prop:value=move||data_type.get() on:change=move|e|data_type.set(event_target_value(&e))>{["VARCHAR","MULTILINE_VARCHAR","INTEGER","REAL","BOOLEAN","DATE","TIMESTAMP","HYPERLINK","XML","JSON","CONTROLLEDVOCABULARY","OBJECT","SAMPLE"].into_iter().map(|t|view!{<option value=t>{t}</option>}).collect_view()}</select><label class="checkbox-label"><input type="checkbox" prop:checked=move||required.get() on:change=move|e|required.set(event_target_checked(&e))/>"New property is required"</label><p class="muted">"A new property expands to descendants of its declaring type. Relationship properties use OBJECT or SAMPLE and an explicit target type."</p>
            <Show when=move||matches!(data_type.get().as_str(),"OBJECT"|"SAMPLE")><Picker candidate=candidate selected=target id="property-target" label="Relationship target type" vocabularies=false objects_only=true/></Show>
        </Show>
        <Show when=move||kind.get()=="term"||(kind.get()=="property"&&data_type.get()=="CONTROLLEDVOCABULARY")><Picker candidate=candidate selected=vocabulary id="property-vocabulary" label="Vocabulary" vocabularies=true objects_only=false/></Show>
        <button class="secondary" on:click=add>"Add to candidate"</button>
    </div></fieldset>{move||success.get().map(|message|view!{<p role="status">{message}</p>})}</section>}
}
#[component]
fn Picker(
    candidate: Candidate,
    selected: RwSignal<Option<usize>>,
    id: &'static str,
    label: &'static str,
    vocabularies: bool,
    objects_only: bool,
) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let search_id = format!("{id}-search");
    let choices = Memo::new(move |_| {
        candidate
            .bundle
            .with(|bundle| {
                bundle
                    .as_ref()
                    .map(|b| {
                        if vocabularies {
                            b.definitions
                                .vocabularies
                                .iter()
                                .enumerate()
                                .map(|(i, v)| (i, catalog::definition_ref(&v.r#ref)))
                                .collect::<Vec<_>>()
                        } else {
                            b.definitions
                                .entity_types
                                .iter()
                                .enumerate()
                                .filter(|(_, t)| {
                                    !objects_only || t.r#ref.kind == b::EntityTypeRefKind::Object
                                })
                                .map(|(i, t)| (i, catalog::entity_ref(&t.r#ref)))
                                .collect()
                        }
                    })
                    .unwrap_or_default()
            })
            .into_iter()
            .filter(|(_, name)| name.to_lowercase().contains(&query.get().to_lowercase()))
            .take(100)
            .collect::<Vec<_>>()
    });
    view! {<label for=search_id.clone()>{format!("Search {label}")}</label><input id=search_id prop:value=move||query.get() on:input=move|e|{query.set(event_target_value(&e));selected.set(None);}/><label for=id>{label}</label><select id=id prop:value=move||selected.get().map(|i|i.to_string()).unwrap_or_default() on:change=move|e|selected.set(event_target_value(&e).parse().ok())><option value="">"Select a definition"</option>{move||choices.get().into_iter().map(|(index,name)|view!{<option value=index.to_string()>{name}</option>}).collect_view()}</select><p class="muted">"Up to 100 matches. Search by namespace or code to narrow the selection."</p>}
}
