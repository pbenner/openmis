use super::{
    reconcile::{Choice, Key, Review, Row},
    reconcile_workspace::{WorkspaceDraft, WorkspaceReview},
    save::Draft,
};
use leptos::prelude::*;
use std::collections::BTreeMap;
#[component]
pub fn Reconciliation(review: Review, completed: Callback<Draft>) -> impl IntoView {
    let rows = review.rows.clone();
    let discarded = review.discarded;
    let review = StoredValue::new(review);
    let chosen = Callback::new(move |choices: BTreeMap<Key, Choice>| {
        if let Ok(draft) = review.with_value(|r| r.resolve(&choices)) {
            completed.run(draft);
        }
    });
    view! {<Choices rows=rows discarded=discarded completed=chosen/>}
}
#[component]
pub fn WorkspaceReconciliation(
    review: WorkspaceReview,
    completed: Callback<WorkspaceDraft>,
) -> impl IntoView {
    let rows = review.rows.clone();
    let discarded = review.discarded;
    let review = StoredValue::new(review);
    let chosen = Callback::new(move |choices: BTreeMap<Key, Choice>| {
        if let Ok(draft) = review.with_value(|r| r.resolve(&choices)) {
            completed.run(draft);
        }
    });
    view! {<Choices rows=rows discarded=discarded completed=chosen/>}
}
#[component]
fn Choices(
    rows: Vec<Row>,
    discarded: bool,
    completed: Callback<BTreeMap<Key, Choice>>,
) -> impl IntoView {
    let choices = RwSignal::new(BTreeMap::<Key, Choice>::new());
    let count = rows.len();
    view! {<section class="panel record-reconciliation"><h2>"Review concurrent changes"</h2><p>"These are the latest authorized values and your retained inputs. Choose each value explicitly. Continuing prepares the form; saving is a separate action."</p>
    {discarded.then(||view!{<p class="notice">"Some inputs could not be retained because their definitions or access changed. Hidden fields and unavailable references have been discarded."</p>})}
    <form on:submit=move|e|{e.prevent_default();if choices.with_untracked(|c|c.len()==count){completed.run(choices.get_untracked());}}>
    {rows.into_iter().enumerate().map(|(i,row)|{
        let key=row.key.clone();let latest_key=key.clone();let local_key=key.clone();
        view!{<fieldset class="reconciliation-choice"><legend>{row.label.clone()}</legend><dl><dt>"Latest value"</dt><dd><pre class="record-property-value">{row.latest}</pre></dd><dt>"Your input"</dt><dd><pre class="record-property-value">{row.local}</pre></dd></dl>
            <label><input type="radio" name=format!("reconcile-{i}") on:change=move|_|choices.update(|c|{c.insert(latest_key.clone(),Choice::Latest);})/>{format!("Use latest value for {}",row.label)}</label>
            <label><input type="radio" name=format!("reconcile-{i}") on:change=move|_|choices.update(|c|{c.insert(local_key.clone(),Choice::Local);})/>{format!("Keep my input for {}",row.label)}</label>
        </fieldset>}
    }).collect_view()}
    <button type="submit" disabled=move||choices.with(|c|c.len()!=count)>"Continue with reviewed values"</button></form></section>}
}
