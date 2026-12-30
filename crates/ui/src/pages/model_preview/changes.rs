use crate::models;
use leptos::prelude::*;
use openmis_contracts::dto;
use std::sync::Arc;
const PAGE: usize = 25;
#[component]
pub(super) fn Changes(preview: Arc<dto::ModelPreview>) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let blocking = RwSignal::new(false);
    let offset = RwSignal::new(0_usize);
    let blocker_offset = RwSignal::new(0_usize);
    let source = StoredValue::new(preview);
    let rows = Memo::new(move |_| {
        let query = query.get().to_lowercase();
        let only_blocking = blocking.get();
        source.with_value(|p| {
            p.changes
                .iter()
                .enumerate()
                .filter(|(_, c)| {
                    (!only_blocking || c.blocking)
                        && (c.definition_path.to_lowercase().contains(&query)
                            || c.description.to_lowercase().contains(&query)
                            || models::change_label(&c.kind)
                                .to_lowercase()
                                .contains(&query))
                })
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        })
    });
    let counts = source.with_value(|p| {
        let mut counts = std::collections::BTreeMap::new();
        for change in &p.changes {
            *counts
                .entry(models::change_label(&change.kind))
                .or_insert(0_usize) += 1;
        }
        counts
            .into_iter()
            .map(|(label, count)| format!("{label}: {count}"))
            .collect::<Vec<_>>()
            .join(" · ")
    });
    view! {<section class="panel"><h2>"Governance and compatibility blockers"</h2><p>{source.with_value(|p|format!("{} blockers reported by the server",p.blockers.len()))}</p>{source.with_value(|p|p.blockers.is_empty()).then(||view!{<p>"No blockers were recorded in this preview. Fresh activation checks remain required."</p>})}
        <ul class="model-blockers">{move||source.with_value(|p|p.blockers.iter().skip(blocker_offset.get()).take(PAGE).map(|b|view!{<li><strong>{b.code.clone()}</strong><p>{b.message.clone()}</p><p>{models::definition_label(&b.path)}</p><details><summary>"Definition reference"</summary><code>{b.path.clone()}</code></details></li>}).collect_view())}</ul>
        <Show when=move||source.with_value(|p|p.blockers.len()>PAGE)><div class="pagination"><button class="secondary" disabled=move||blocker_offset.get()==0 on:click=move|_|blocker_offset.update(|n|*n=n.saturating_sub(PAGE))>"Previous blockers"</button><button class="secondary" disabled={move||blocker_offset.get()+PAGE>=source.with_value(|p|p.blockers.len())} on:click=move|_|blocker_offset.update(|n|*n+=PAGE)>"Next blockers"</button></div></Show>
    </section><section class="panel"><h2>"Definition changes and record impacts"</h2><p>{counts}</p><p class="muted">"Affected counts belong to each definition and may overlap. Unchanged definitions and removals are included in the comparison."</p>
        <div class="management-form"><label for="model-change-query">"Search changes"</label><input id="model-change-query" prop:value=move||query.get() on:input=move|e|{query.set(event_target_value(&e));offset.set(0);}/><label class="checkbox-label"><input type="checkbox" prop:checked=move||blocking.get() on:change=move|e|{blocking.set(event_target_checked(&e));offset.set(0);}/>"Only blocking changes"</label></div>
        <p role="status">{move||format!("{} matching changes",rows.with(|r|r.len()))}</p><div class="table-scroll"><table class="model-changes"><thead><tr><th>"Change"</th><th>"Definition and impact"</th><th>"Affected records"</th><th>"Blocking"</th></tr></thead><tbody>{move||source.with_value(|p|rows.with(|rows|rows.iter().skip(offset.get()).take(PAGE).map(|index|{let change=&p.changes[*index];view!{<tr><td>{models::change_label(&change.kind)}</td><td><strong>{models::definition_label(&change.definition_path)}</strong><details><summary>"Definition reference"</summary><code>{change.definition_path.clone()}</code></details><p>{change.description.clone()}</p></td><td>{models::affected(change).to_owned()}</td><td>{if change.blocking{"Yes"}else{"No"}}</td></tr>}}).collect_view()))}</tbody></table></div>
        <div class="pagination"><button class="secondary" disabled=move||offset.get()==0 on:click=move|_|offset.update(|n|*n=n.saturating_sub(PAGE))>"Previous changes"</button><button class="secondary" disabled={move||offset.get()+PAGE>=rows.with(|r|r.len())} on:click=move|_|offset.update(|n|*n+=PAGE)>"Next changes"</button></div>
    </section>}
}
