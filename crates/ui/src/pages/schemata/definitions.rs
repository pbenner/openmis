use crate::catalog::{CatalogIndex, Category, DEFINITION_PAGE_SIZE, Focus, Selection};
use leptos::prelude::*;
use std::sync::Arc;

#[derive(Clone, Copy)]
struct Browse {
    category: RwSignal<Category>,
    query: RwSignal<String>,
    focus: RwSignal<Option<Focus>>,
    offset: RwSignal<usize>,
    selection: RwSignal<Option<Selection>>,
}
impl Browse {
    fn category(self, category: Category) {
        self.category.set(category);
        self.focus.set(None);
        self.offset.set(0);
        self.selection.set(None);
    }
    fn focus(self, focus: Focus, catalog: &CatalogIndex) {
        let category = focus.category();
        let single = matches!(
            focus,
            Focus::Property(_) | Focus::Vocabulary(_) | Focus::Type(_)
        );
        self.category.set(category);
        self.query.set(String::new());
        self.offset.set(0);
        self.selection.set(if single {
            catalog
                .window(category, "", Some(&focus), 0)
                .rows
                .first()
                .map(|r| r.selection)
        } else {
            None
        });
        self.focus.set(Some(focus));
    }
}
#[component]
pub fn Definitions(catalog: Arc<CatalogIndex>) -> impl IntoView {
    let catalog = StoredValue::new(catalog);
    let browse = Browse {
        category: RwSignal::new(Category::Types),
        query: RwSignal::new(String::new()),
        focus: RwSignal::new(None),
        offset: RwSignal::new(0),
        selection: RwSignal::new(None),
    };
    let rows = Memo::new(move |_| {
        catalog.with_value(|c| {
            c.window(
                browse.category.get(),
                &browse.query.get(),
                browse.focus.get().as_ref(),
                browse.offset.get(),
            )
        })
    });
    view! {<section class="definition-browser" aria-label="Definitions"><h2>"Definitions"</h2>
        <div class="definition-controls"><div><label for="definition-category">"Definition category"</label><select id="definition-category" prop:value=move||browse.category.get().id() on:change=move|event|{if let Some(category)=Category::parse(&event_target_value(&event)){browse.category(category);}}>
            {Category::ALL.into_iter().map(|category|view!{<option value=category.id()>{format!("{} ({})",category.label(),catalog.with_value(|c|c.count(category)))}</option>}).collect_view()}</select></div>
            <div><label for="definition-search">"Search definitions"</label><input id="definition-search" type="search" maxlength="256" placeholder="Code, label or scope" prop:value=move||browse.query.get() on:input=move|event|{browse.query.set(event_target_value(&event));browse.offset.set(0);browse.selection.set(None);}/></div>
            <button class="quiet" on:click=move|_|{browse.query.set(String::new());browse.focus.set(None);browse.offset.set(0);browse.selection.set(None);}>"Clear filters"</button>
        </div>
        {move||browse.focus.get().map(|focus|view!{<p class="notice">{format!("Showing definitions for {}",focus.label())}</p>})}
        <p role="status" aria-live="polite" class="muted">{move||rows.with(|window|if window.total==0 {"No matching definitions".into()} else {format!("{}–{} of {} matching definitions",window.offset+1,window.offset+window.rows.len(),window.total)})}</p>
        <Show when=move||browse.focus.get().is_some() && browse.query.get().is_empty() && rows.with(|w|w.total==0)><p class="notice">"This referenced definition is not included in this release. It may require another approved metadata model or an installation-specific definition."</p></Show>
        <div class="panel table-panel"><table><caption class="visually-hidden">"Supplied definitions"</caption><thead><tr><th scope="col">"Definition"</th><th scope="col">"Scope"</th><th scope="col">"Summary"</th></tr></thead><tbody>
            {move||rows.get().rows.into_iter().map(|row|view!{<tr><td><button class="definition-link" aria-pressed=move||browse.selection.get()==Some(row.selection) on:click=move|_|browse.selection.set(Some(row.selection))>{row.title}</button></td><td>{row.scope}</td><td class="definition-summary">{row.summary}</td></tr>}).collect_view()}
        </tbody></table></div>
        <div class="toolbar definition-pagination"><button class="secondary" disabled=move||rows.with(|w|w.offset==0) on:click=move|_|{browse.offset.set(rows.with_untracked(|w|w.offset.saturating_sub(DEFINITION_PAGE_SIZE)));browse.selection.set(None);}>"Previous definitions"</button>
            <button class="secondary" disabled=move||rows.with(|w|w.offset+w.rows.len()>=w.total) on:click=move|_|{browse.offset.set(rows.with_untracked(|w|w.offset+DEFINITION_PAGE_SIZE));browse.selection.set(None);}>"Next definitions"</button></div>
        {move||browse.selection.get().map(|selection|view!{<DefinitionDetails selection=selection catalog=catalog.get_value() browse=browse/>})}
    </section>}
}
#[component]
fn DefinitionDetails(
    selection: Selection,
    catalog: Arc<CatalogIndex>,
    browse: Browse,
) -> impl IntoView {
    let Some(detail) = catalog.inspect(selection) else {
        return ().into_any();
    };
    let catalog = StoredValue::new(catalog);
    let raw = RwSignal::new(false);
    let heading = NodeRef::<leptos::html::H2>::new();
    Effect::new(move || {
        if let Some(h) = heading.get() {
            let _ = h.focus();
        }
    });
    view!{<section class="panel definition-detail" aria-label="Selected definition"><p class="eyebrow">{selection.category.label()}</p><h2 node_ref=heading tabindex="-1">{detail.title}</h2>
        <dl class="details">{detail.fields.into_iter().map(|(label,value)|view!{<dt>{label}</dt><dd>{value}</dd>}).collect_view()}</dl>
        <div class="toolbar">{detail.links.into_iter().map(|(label,focus)|view!{<button class="secondary" on:click=move|_|catalog.with_value(|c|browse.focus(focus.clone(),c))>{label}</button>}).collect_view()}</div>
        <button class="quiet" aria-expanded=move||raw.get() aria-controls="complete-definition" on:click=move|_|raw.update(|v|*v = !*v)>{move||if raw.get(){"Hide complete definition"}else{"Show complete definition"}}</button>
        <Show when=move||raw.get()><div id="complete-definition"><p class="muted">"Complete supplied definition, including translations, constraints, ancestry and source metadata. Empty text and unset values are preserved."</p><pre tabindex="0">{move||catalog.with_value(|c|c.json(selection)).unwrap_or_else(||"Definition unavailable".into())}</pre></div></Show>
    </section>}.into_any()
}
