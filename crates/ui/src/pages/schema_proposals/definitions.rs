use super::editor::Candidate;
use crate::{
    catalog::{self, Category, Selection},
    proposals,
};
use leptos::prelude::*;
use openmis_contracts::bundle as b;

fn rows(bundle: &b::ModelBundle, category: Category) -> Vec<(usize, String)> {
    match category {
        Category::Types => bundle
            .definitions
            .entity_types
            .iter()
            .enumerate()
            .map(|(i, t)| (i, catalog::entity_ref(&t.r#ref)))
            .collect(),
        Category::Properties => bundle
            .definitions
            .property_definitions
            .iter()
            .enumerate()
            .map(|(i, p)| {
                (
                    i,
                    format!(
                        "{} · {}",
                        catalog::definition_ref(&p.r#ref),
                        p.label.default
                    ),
                )
            })
            .collect(),
        Category::Assignments => bundle
            .definitions
            .property_assignments
            .iter()
            .enumerate()
            .map(|(i, a)| {
                (
                    i,
                    format!(
                        "{} · {}",
                        catalog::entity_ref(&a.owner_type),
                        catalog::definition_ref(&a.property)
                    ),
                )
            })
            .collect(),
        Category::Vocabularies => bundle
            .definitions
            .vocabularies
            .iter()
            .enumerate()
            .map(|(i, v)| (i, catalog::definition_ref(&v.r#ref)))
            .collect(),
        Category::Terms => bundle
            .definitions
            .vocabulary_terms
            .iter()
            .enumerate()
            .map(|(i, t)| {
                (
                    i,
                    format!(
                        "{} · {} · {}",
                        catalog::definition_ref(&t.vocabulary),
                        t.code.0,
                        t.label.default
                    ),
                )
            })
            .collect(),
        Category::Behaviors => bundle
            .definitions
            .behavior_references
            .iter()
            .enumerate()
            .map(|(i, b)| (i, catalog::definition_ref(&b.r#ref)))
            .collect(),
    }
}
fn json(bundle: &b::ModelBundle, selection: Selection) -> Option<serde_json::Value> {
    let i = selection.index;
    match selection.category {
        Category::Types => bundle
            .definitions
            .entity_types
            .get(i)
            .and_then(|v| serde_json::to_value(v).ok()),
        Category::Properties => bundle
            .definitions
            .property_definitions
            .get(i)
            .and_then(|v| serde_json::to_value(v).ok()),
        Category::Assignments => bundle
            .definitions
            .property_assignments
            .get(i)
            .and_then(|v| serde_json::to_value(v).ok()),
        Category::Vocabularies => bundle
            .definitions
            .vocabularies
            .get(i)
            .and_then(|v| serde_json::to_value(v).ok()),
        Category::Terms => bundle
            .definitions
            .vocabulary_terms
            .get(i)
            .and_then(|v| serde_json::to_value(v).ok()),
        Category::Behaviors => bundle
            .definitions
            .behavior_references
            .get(i)
            .and_then(|v| serde_json::to_value(v).ok()),
    }
}
#[component]
pub(super) fn Definitions(candidate: Candidate) -> impl IntoView {
    let category = RwSignal::new(Category::Types);
    let query = RwSignal::new(String::new());
    let offset = RwSignal::new(0_usize);
    let selected = RwSignal::new(None::<Selection>);
    let matches = Memo::new(move |_| {
        candidate
            .bundle
            .with(|bundle| {
                bundle
                    .as_ref()
                    .map(|b| rows(b, category.get()))
                    .unwrap_or_default()
            })
            .into_iter()
            .filter(|(_, name)| name.to_lowercase().contains(&query.get().to_lowercase()))
            .collect::<Vec<_>>()
    });
    view! {<section class="panel"><h2>"Candidate definitions"</h2><p>"Inspect the full candidate and apply individual edits. Definition identities and inherited source details are preserved."</p>
        <div class="catalog-controls"><label for="candidate-category">"Definition category"</label><select id="candidate-category" disabled=move||candidate.editing.get() prop:value=move||category.get().id() on:change=move|e|{if let Some(value)=Category::parse(&event_target_value(&e)){category.set(value);offset.set(0);selected.set(None);}}>{Category::ALL.into_iter().map(|c|view!{<option value=c.id()>{c.label()}</option>}).collect_view()}</select><label for="candidate-search">"Search candidate definitions"</label><input id="candidate-search" prop:value=move||query.get() on:input=move|e|{query.set(event_target_value(&e));offset.set(0);}/></div>
        <p role="status">{move||format!("{} matching definitions",matches.with(|m|m.len()))}</p><ul class="candidate-definitions">{move||matches.with(|m|m.iter().skip(offset.get()).take(catalog::DEFINITION_PAGE_SIZE).map(|(index,name)|{let index=*index;view!{<li><button class="quiet" disabled=move||candidate.editing.get() on:click=move|_|selected.set(Some(Selection{category:category.get_untracked(),index}))>{name.clone()}</button></li>}}).collect_view())}</ul>
        <div class="pagination"><button class="secondary" disabled=move||offset.get()==0 on:click=move|_|offset.update(|n|*n=n.saturating_sub(catalog::DEFINITION_PAGE_SIZE))>"Previous definitions"</button><button class="secondary" disabled={move||offset.get()+catalog::DEFINITION_PAGE_SIZE>=matches.with(|m|m.len())} on:click=move|_|offset.update(|n|*n+=catalog::DEFINITION_PAGE_SIZE)>"Next definitions"</button></div>
        {move||selected.get().and_then(|selection|candidate.bundle.with(|b|b.as_ref().and_then(|b|json(b,selection))).map(|value|view!{<Definition candidate=candidate selection=selection value=value/>}))}
    </section>}
}
#[component]
fn Definition(
    candidate: Candidate,
    selection: Selection,
    value: serde_json::Value,
) -> impl IntoView {
    let label = RwSignal::new(
        value["label"]["default"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    );
    let description = RwSignal::new(
        value["description"]["default"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    );
    let required = RwSignal::new(value["required"].as_bool().unwrap_or(false));
    let inherited = value["origin"] == "inherited";
    let has_label = matches!(selection.category, Category::Properties | Category::Terms);
    let has_description = matches!(
        selection.category,
        Category::Types | Category::Properties | Category::Vocabularies | Category::Terms
    );
    let has_required = selection.category == Category::Assignments;
    let raw = RwSignal::new(None::<String>);
    let source = value["source"].clone();
    let declaring = value["declaredIn"]["code"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let data_type = value["dataType"].as_str().map(str::to_owned);
    let original = (
        label.get_untracked(),
        description.get_untracked(),
        required.get_untracked(),
    );
    let discard = move |_| {
        label.set(original.0.clone());
        description.set(original.1.clone());
        required.set(original.2);
        candidate.editing.set(false);
    };
    on_cleanup(move || {
        let _ = candidate.editing.try_set(false);
    });
    let apply = move |_| {
        candidate.edit(|bundle| {
            let i = selection.index;
            let mut changed = false;
            let new_label = label.get_untracked();
            let new_description = description.get_untracked();
            if has_label && new_label.trim().is_empty() {
                return Err("Enter a label.");
            }
            let mut set = |field: &mut String, text: &str| {
                if field != text {
                    *field = text.to_owned();
                    changed = true;
                }
            };
            match selection.category {
                Category::Types => set(
                    &mut bundle.definitions.entity_types[i].description.default,
                    &new_description,
                ),
                Category::Properties => {
                    let p = &mut bundle.definitions.property_definitions[i];
                    set(&mut p.label.default, &new_label);
                    set(&mut p.description.default, &new_description);
                }
                Category::Vocabularies => set(
                    &mut bundle.definitions.vocabularies[i].description.default,
                    &new_description,
                ),
                Category::Terms => {
                    let t = &mut bundle.definitions.vocabulary_terms[i];
                    set(&mut t.label.default, &new_label);
                    set(&mut t.description.default, &new_description);
                }
                Category::Assignments => {
                    proposals::set_required(bundle, i, required.get_untracked())?
                }
                Category::Behaviors => {}
            }
            if changed {
                proposals::edited(bundle);
            }
            Ok(())
        });
        if candidate.error.get_untracked().is_none() {
            candidate.editing.set(false);
        }
    };
    view! {<article class="candidate-detail"><h3>"Selected candidate definition"</h3><p class="muted">{format!("Source: {} · {}",source["path"].as_str().unwrap_or_default(),source["symbol"].as_str().unwrap_or_default())}</p>
        {data_type.map(|t|view!{<p>{format!("Data type: {t}")}</p>})}
        {inherited.then(||view!{<p class="notice">{format!("Inherited from {declaring}. Edit the requirement on that declaring type.")}</p>})}
        <fieldset disabled=move||candidate.disabled.get()||inherited><div class="management-form">
            {has_label.then(||view!{<label for="definition-label">"Definition label"</label><input id="definition-label" maxlength="1024" prop:value=move||label.get() on:input=move|e|{label.set(event_target_value(&e));candidate.editing.set(true);}/>})}
            {has_description.then(||view!{<label for="definition-description">"Definition description"</label><textarea id="definition-description" maxlength="65536" prop:value=move||description.get() on:input=move|e|{description.set(event_target_value(&e));candidate.editing.set(true);}></textarea>})}
            {has_required.then(||view!{<label class="checkbox-label"><input type="checkbox" prop:checked=move||required.get() on:change=move|e|{required.set(event_target_checked(&e));candidate.editing.set(true);}/>"Required metadata field"</label>})}
            {(!inherited&&selection.category!=Category::Behaviors).then(||view!{<button class="secondary" on:click=apply>"Apply definition edit"</button>})}
        <Show when=move||candidate.editing.get()><p role="status">"Apply or discard this definition edit before saving or editing another definition."</p><button class="quiet" on:click=discard.clone()>"Discard definition edit"</button></Show>
        </div></fieldset>
        {(selection.category==Category::Behaviors).then(||view!{<p>"Behavior references are preserved for technical validation. Source programs cannot be edited or executed here."</p>})}
        <button class="quiet" on:click=move|_|raw.set(serde_json::to_string_pretty(&value).ok())>"Inspect complete candidate definition"</button>
        {move||raw.get().map(|text|view!{<pre class="definition-json" tabindex="0">{text}</pre>})}
    </article>}
}
