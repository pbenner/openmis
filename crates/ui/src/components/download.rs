use crate::{
    app::Context,
    transfers::download::{self, Sink},
    transport::{UiError, transfers::Download as Source},
};
use leptos::{prelude::*, task::spawn_local};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, Ordering},
};
#[derive(Clone)]
struct Control {
    context: Context,
    generation: u64,
    source: Source,
    total: u64,
    sink: RwSignal<Option<Sink>, LocalStorage>,
    busy: RwSignal<bool>,
    done: RwSignal<u64>,
    message: RwSignal<String>,
    alive: Arc<AtomicBool>,
    stop: Arc<AtomicU8>,
}
impl Control {
    fn current(&self) -> bool {
        self.alive.load(Ordering::SeqCst) && self.context.current(self.generation)
    }
    fn start(&self, choice: Option<wasm_bindgen::JsValue>) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.stop.store(0, Ordering::SeqCst);
        self.message
            .set("Downloading into the selected file…".into());
        let this = self.clone();
        spawn_local(async move {
            let mut sink = match this.sink.get_untracked() {
                Some(s) => s,
                None => match choice {
                    Some(choice) => match Sink::open(choice).await {
                        Ok(s) => s,
                        Err(_) => {
                            if this.current() {
                                this.busy.set(false);
                                this.message.set("No writable file was selected. Choose a destination to try again.".into());
                            }
                            return;
                        }
                    },
                    None => return,
                },
            };
            if !this.current() {
                sink.abort().await;
                return;
            }
            this.sink.set(None);
            let result = async {
                loop {
                    if !this.current() || this.stop.load(Ordering::SeqCst) != 0 {
                        return Ok(false);
                    }
                    let finished = sink
                        .step(&this.context.client, &this.source, this.total, || {
                            this.current() && this.stop.load(Ordering::SeqCst) == 0
                        })
                        .await?;
                    if !this.current() {
                        return Ok(false);
                    }
                    this.done.set(sink.offset);
                    if this.stop.load(Ordering::SeqCst) != 0 {
                        return Ok(false);
                    }
                    if finished {
                        sink.finish().await?;
                        return Ok(true);
                    }
                }
            }
            .await;
            let result = match result {
                Ok(false) if this.stop.load(Ordering::SeqCst) != 2 => {
                    sink.pause().await.map(|_| false)
                }
                other => other,
            };
            if !this.current() {
                sink.abort().await;
                return;
            }
            this.busy.set(false);
            match result {
                Ok(true) => this
                    .message
                    .set("Download complete. File size and SHA-256 verified.".into()),
                Ok(false) if this.stop.load(Ordering::SeqCst) == 2 => {
                    let discarded = sink.abort().await;
                    this.done.set(0);
                    this.message
                        .set(if discarded{"Download cancelled. The temporary write was discarded."}else{"Download cancelled. The partial file could not be removed; review the destination before restarting."}.into());
                }
                Ok(false) => {
                    this.sink.set(Some(sink));
                    this.message.set(
                        "Download paused. Resume continues from the last written range.".into(),
                    );
                }
                Err(error) => {
                    if sink.offset == this.total
                        || matches!(error, UiError::Protocol | UiError::SessionExpired)
                        || error.unauthenticated()
                    {
                        sink.abort().await;
                        this.done.set(0);
                    } else {
                        this.sink.set(Some(sink));
                    }
                    if error.unauthenticated() {
                        this.context.expired();
                        return;
                    }
                    this.message.set(format!("Download incomplete. {} Resume if available, or choose a destination to restart.",error.message()));
                }
            }
        });
    }
    fn cancel(&self) {
        self.stop.store(2, Ordering::SeqCst);
        if !self.busy.get_untracked() {
            let sink = self.sink.get_untracked();
            self.sink.set(None);
            self.done.set(0);
            self.message.set("Download cancelled.".into());
            if let Some(s) = sink {
                spawn_local(async move {
                    s.abort().await;
                });
            }
        }
    }
}
#[component]
pub fn Download(
    source: Source,
    size: String,
    name: String,
    context: Context,
    generation: u64,
) -> impl IntoView {
    let total=match crate::transfers::number(&size){Ok(n) if n<=crate::transfers::manifest::MAX_SAFE_BYTES=>n,_=>return view!{<p>"This size cannot be represented exactly by the browser download controls."</p>}.into_any()};
    let url = match context.client.download_url(&source) {
        Ok(url) => url,
        Err(_) => return ().into_any(),
    };
    let alive = Arc::new(AtomicBool::new(true));
    let stopped = alive.clone();
    let sink = RwSignal::new_local(None::<Sink>);
    on_cleanup(move || {
        stopped.store(false, Ordering::SeqCst);
        if let Some(s) = sink.try_get_untracked().flatten() {
            spawn_local(async move {
                s.abort().await;
            });
        }
    });
    let busy = RwSignal::new(false);
    let done = RwSignal::new(0_u64);
    let message = RwSignal::new(String::new());
    let control = StoredValue::new_local(Control {
        context,
        generation,
        source,
        total,
        sink,
        busy,
        done,
        message,
        alive,
        stop: Arc::new(AtomicU8::new(0)),
    });
    let filename = name.rsplit('/').next().unwrap_or("download").to_owned();
    let chosen = filename.clone();
    view!{<div class="download-controls">
        {if download::supported(){view!{<div class="toolbar"><button class="secondary" disabled=move||busy.get()||sink.get().is_some() on:click=move|_|{match download::choose(&chosen){Ok(choice)=>control.with_value(|c|c.start(Some(choice))),Err(e)=>message.set(e.message().into())}}>"Save verified download"</button><button class="secondary" disabled=move||busy.get()||sink.get().is_none() on:click=move|_|control.with_value(|c|c.start(None))>"Resume download"</button><button class="quiet" disabled=move||!busy.get() on:click=move|_|control.with_value(|c|c.stop.store(1,Ordering::SeqCst))>"Pause download"</button><button class="quiet" disabled=move||!busy.get()&&sink.get().is_none() on:click=move|_|control.with_value(Control::cancel)>"Cancel download"</button></div><p>{move||format!("{} / {} bytes written",done.get(),total)}</p>}.into_any()}else{view!{<p class="muted">"This browser uses its download manager. Check that manager for completion, pause and resume controls."</p>}.into_any()}}
        {(!crate::desktop::available()).then(||view!{<a href=url download=filename on:click=move|_|message.set("Download requested from the browser. Check its download manager; completion has not been verified by OpenMIS.".into())>"Download using browser"</a>})}
        <p role="status" aria-live="polite">{move||message.get()}</p>
        <p class="muted">"A paused verified download resumes within this page. After reloading, choose a destination and restart."</p>
    </div>}.into_any()
}
