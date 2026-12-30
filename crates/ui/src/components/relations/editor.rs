use super::*;
use leptos::task::spawn_local;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
#[component]
pub(super) fn Editor(
    record: dto::Entity,
    context: Context,
    generation: u64,
    refreshed: Callback<()>,
) -> impl IntoView {
    let current = StoredValue::new(record.clone());
    let parent_available = matches!(
        record.kind,
        dto::EntityKind::Objects | dto::EntityKind::Datasets
    );
    let kind = RwSignal::new(if parent_available {
        dto::RelationKind::ParentChild
    } else {
        dto::RelationKind::SemanticReference
    });
    let property = RwSignal::new(String::new());
    let target_id = RwSignal::new(String::new());
    let target = RwSignal::new(None::<dto::Entity>);
    let loading = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let saved = RwSignal::new(false);
    let receipt = Receipt::<Add>::new(move |_| {
        saved.set(true);
        refreshed.run(());
    });
    let locked = receipt.clone();
    let disabled = Signal::derive(move || locked.locked() || saved.get());
    let model = Load::<FormModel>::new();
    let definitions = model.data;
    if let Presence::Present(Nullable::Value(code)) = record.type_code.clone() {
        let client = context.client.clone();
        let kind = record.kind.clone();
        model.fetch(context.clone(), generation, async move {
            crate::pages::record_new::load::form(client, kind, code, Some(record))
                .await
                .map(|d| d.model)
        });
    }
    let serial = Arc::new(AtomicU64::new(0));
    let stopped = serial.clone();
    on_cleanup(move || {
        stopped.fetch_add(1, Ordering::SeqCst);
    });
    let verify_context = context.clone();
    let verify = move |_| {
        if disabled.get_untracked() || loading.get_untracked() {
            return;
        }
        let id = target_id.get_untracked();
        if id.is_empty() {
            error.set(Some("Enter a target record identifier.".into()));
            return;
        }
        let chosen_kind = kind.get_untracked();
        let chosen_property = property.get_untracked();
        let target_kind = if kind.get_untracked() == dto::RelationKind::SemanticReference {
            dto::EntityKind::Objects
        } else {
            current.with_value(|r| r.kind.clone())
        };
        let context = verify_context.clone();
        let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
        let serial = serial.clone();
        loading.set(true);
        error.set(None);
        target.set(None);
        spawn_local(async move {
            let result = context.client.get_entity(&target_kind, &id).await;
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            loading.set(false);
            if id != target_id.get_untracked()
                || chosen_kind != kind.get_untracked()
                || chosen_property != property.get_untracked()
            {
                return;
            }
            match result{Ok(record) if record.id.0==id&&record.kind==target_kind=>target.set(Some(record)),Ok(_)=>error.set(Some(UiError::Protocol.message().into())),Err(e) if e.unauthenticated()=>context.expired(),Err(_)=>error.set(Some("The target is unavailable or not accessible. Check the identifier and your access.".into()))}
        });
    };
    let submit = receipt.clone();
    let submit_context = context.clone();
    view! {<h3>"Add a relationship"</h3><fieldset disabled=move||disabled.get()><label for="relation-kind">"Relationship meaning"</label><select id="relation-kind" prop:value=move||if kind.get()==dto::RelationKind::ParentChild{"parent_child"}else{"semantic_reference"} on:change=move|e|{kind.set(if event_target_value(&e)=="parent_child"&&parent_available{dto::RelationKind::ParentChild}else{dto::RelationKind::SemanticReference});target.set(None);}>
        {parent_available.then(||view!{<option value="parent_child">"Parent / child"</option>})}<option value="semantic_reference">"Metadata reference"</option></select>
        <p>{move||if kind.get()==dto::RelationKind::ParentChild{"This record will be the parent; the selected record will be the child."}else{"This record owns the selected reference property. Adding a reference does not create a parent/child edge."}}</p>
        <Show when=move||kind.get()==dto::RelationKind::SemanticReference><label for="relation-property">"Reference property"</label><select id="relation-property" prop:value=move||property.get() on:change=move|e|{property.set(event_target_value(&e));target.set(None);}>
            <option value="">"Choose a property"</option>{move||definitions.get().and_then(Result::ok).map(|m|m.fields.iter().filter(|f|f.editable&&f.visible&&f.scalar_kind=="object").map(|f|view!{<option value=f.code.clone()>{format!("{} · {}",f.label,f.code)}</option>}).collect_view())}
        </select>{move||match definitions.get(){None=>view!{<p role="status">"Loading reference definitions…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(m)) if !m.fields.iter().any(|f|f.editable&&f.visible&&f.scalar_kind=="object")=>view!{<p>"No editable reference property is available on this type."</p>}.into_any(),_=>().into_any()}}</Show>
        <label for="relation-target">"Target record identifier"</label><input id="relation-target" prop:value=move||target_id.get() on:input=move|e|{target_id.set(event_target_value(&e));target.set(None);}/><button type="button" class="secondary" disabled=move||loading.get() on:click=verify>"Check target access"</button>
        {move||target.get().map(|r|view!{<p>{format!("Accessible target: {}",r.code)}<a href=relations::with_return(&records::link(&r.kind,&r.id.0),&dto::EntityRef{kind:current.with_value(|r|r.kind.clone()),id:current.with_value(|r|r.id.clone())}) target="_blank" rel="noopener">"Inspect target (opens in a new tab)"</a></p>})}
        <Show when=move||loading.get()><p role="status">"Checking target access…"</p></Show>
        <button type="button" disabled=move||target.get().is_none()||loading.get() on:click=move|_|{
            if disabled.get_untracked(){return;}let Some(target)=target.get_untracked() else{return;};let property=property.get_untracked();let model=definitions.get_untracked().and_then(Result::ok);
            match relations::request(&current.get_value(),&target,kind.get_untracked(),if kind.get_untracked()==dto::RelationKind::SemanticReference{Some(&property)}else{None},model.as_deref()){
                Ok(request)=>{error.set(None);submit.submit(submit_context.clone(),generation,Add(request));},Err(message)=>error.set(Some(message.into()))}
        }>"Add relationship"</button>
    </fieldset>{move||error.get().map(|e|view!{<p class="error" role="alert">{e}</p>})}<Feedback form=receipt context=context generation=generation dirty=Signal::derive(move||!saved.get())/>
        <Show when=move||saved.get()><p>"Refresh this record before making another relationship change."</p></Show>
    }
}
