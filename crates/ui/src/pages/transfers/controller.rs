use crate::{
    app::Context,
    browser,
    state::operation_terminal,
    transfers::{
        browser::{self as files, Failure, Progress, Selection},
        journal::{Journal, Store},
    },
    transport::UiError,
};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{dto, values::Presence};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

#[derive(Clone)]
pub(super) struct Controller {
    pub context: Context,
    pub generation: u64,
    pub store: Store,
    pub journal: RwSignal<Option<Journal>>,
    pub transfer: RwSignal<Option<Arc<dto::Transfer>>>,
    pub operation: RwSignal<Option<dto::Operation>>,
    pub selected: RwSignal<Vec<Selection>, LocalStorage>,
    pub progress: RwSignal<Option<Progress>>,
    pub busy: RwSignal<bool>,
    pub message: RwSignal<Option<String>>,
    pub failed: RwSignal<bool>,
    alive: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    serial: Arc<AtomicU64>,
}
impl Controller {
    pub fn new(context: Context, generation: u64, store: Store, journal: Option<Journal>) -> Self {
        let alive = Arc::new(AtomicBool::new(true));
        let stop = alive.clone();
        on_cleanup(move || {
            stop.store(false, Ordering::SeqCst);
        });
        Self {
            context,
            generation,
            store,
            journal: RwSignal::new(journal),
            transfer: RwSignal::new(None),
            operation: RwSignal::new(None),
            selected: RwSignal::new_local(vec![]),
            progress: RwSignal::new(None),
            busy: RwSignal::new(false),
            message: RwSignal::new(None),
            failed: RwSignal::new(false),
            alive,
            paused: Arc::new(AtomicBool::new(false)),
            serial: Arc::new(AtomicU64::new(0)),
        }
    }
    fn current(&self) -> bool {
        self.alive.load(Ordering::SeqCst) && self.context.current(self.generation)
    }
    fn active(&self) -> bool {
        self.current() && !self.paused.load(Ordering::SeqCst)
    }
    fn save(&self, journal: Journal) -> Result<(), UiError> {
        self.store.save(&journal)?;
        self.journal.set(Some(journal));
        Ok(())
    }
    fn error(&self, error: Failure) {
        if !self.current() {
            return;
        }
        if matches!(&error, Failure::Transport(e) if e.unauthenticated()) {
            self.context.expired();
            return;
        }
        self.failed.set(!matches!(error, Failure::Paused));
        self.message.set(Some(error.message().into()));
        if self.failed.get_untracked() {
            let this = self.clone();
            spawn_local(async move {
                let _ = browser::delay(0).await;
                if this.current() {
                    let _ = browser::focus("transfer-error");
                }
            });
        }
    }
    pub fn pause(&self) {
        self.failed.set(false);
        self.paused.store(true, Ordering::SeqCst);
        self.message.set(Some(
            "Pausing after the current bounded request. Publication has not been cancelled.".into(),
        ));
    }
    fn begin(&self) -> bool {
        if self.busy.get_untracked() || !self.current() {
            return false;
        }
        self.serial.fetch_add(1, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
        self.busy.set(true);
        self.failed.set(false);
        self.message.set(None);
        true
    }
    pub fn stage(&self, target: Option<dto::TransferTarget>) {
        if !self.begin() {
            return;
        }
        let this = self.clone();
        spawn_local(async move {
            let result = this.staging(target).await;
            if this.current() {
                this.busy.set(false);
                if let Err(e) = result {
                    this.error(e);
                }
            }
        });
    }
    async fn staging(&self, target: Option<dto::TransferTarget>) -> Result<(), Failure> {
        let selected = self.selected.get_untracked();
        if selected.is_empty() {
            return Err(Failure::Input(
                "Select local files before starting or resuming.",
            ));
        }
        let mut journal = match self.journal.get_untracked() {
            Some(journal) => journal,
            None if self.transfer.get_untracked().is_some() => {
                let transfer = self.transfer.get_untracked().expect("observed transfer");
                let mut journal = Journal::new(dto::CreateTransferRequest {
                    target: transfer.target.clone(),
                    files: transfer
                        .files
                        .iter()
                        .map(|f| dto::TransferFileInput {
                            file_key: f.file_key.clone(),
                            logical_path: f.logical_path.clone(),
                            size_bytes: f.size_bytes.clone(),
                        })
                        .collect(),
                })?;
                journal.transfer = Some(transfer.id.0.clone());
                journal
            }
            None => {
                let target = target.ok_or(Failure::Input(
                    "Confirm the destination and dataset metadata first.",
                ))?;
                Journal::new(dto::CreateTransferRequest {
                    target,
                    files: files::inputs(&selected),
                })?
            }
        };
        let selected_sizes = selected
            .iter()
            .map(|f| (f.path.as_str(), f.size))
            .collect::<std::collections::BTreeMap<_, _>>();
        if selected.len() != journal.input.files.len()
            || !journal.input.files.iter().all(|f| {
                selected_sizes
                    .get(f.logical_path.as_str())
                    .is_some_and(|size| crate::transfers::number(&f.size_bytes.0) == Ok(*size))
            })
        {
            return Err(Failure::Input(
                "Select the original file paths and sizes for this retained transfer request.",
            ));
        }
        self.save(journal.clone())?;
        let id = if let Some(id) = &journal.transfer {
            id.clone()
        } else {
            let operation = self
                .context
                .client
                .create_transfer(&journal.creation_key, &journal.input)
                .await?;
            if !self.active() {
                return Err(Failure::Paused);
            }
            self.operation.set(Some(operation.clone()));
            if operation.operation_id != "create_transfer"
                || operation.state != dto::OperationState::Completed
            {
                return Err(Failure::Input(
                    "Transfer creation is pending. Inspect its operation, then retry with the retained request key.",
                ));
            }
            let Presence::Present(dto::OperationResult::Transfer { value }) = operation.result
            else {
                return Err(UiError::Protocol.into());
            };
            if value.target != journal.input.target
                || value.files.len() != journal.input.files.len()
                || !value.files.iter().zip(&journal.input.files).all(|(a, b)| {
                    a.file_key == b.file_key
                        && a.logical_path == b.logical_path
                        && a.size_bytes == b.size_bytes
                })
            {
                return Err(UiError::Protocol.into());
            }
            journal.transfer = Some(value.id.0.clone());
            self.save(journal.clone())?;
            browser::replace_path(&crate::transfers::link(&value.id.0))?;
            value.id.0
        };
        // Creation replay is an initial receipt; always obtain current staging state.
        let transfer = self.context.client.get_transfer(&id).await?;
        if !self.active() {
            return Err(Failure::Paused);
        }
        self.transfer.set(Some(Arc::new(transfer.clone())));
        if transfer.target != journal.input.target {
            return Err(UiError::Protocol.into());
        }
        if !matches!(
            transfer.state,
            dto::TransferState::Created
                | dto::TransferState::Uploading
                | dto::TransferState::Staged
        ) {
            return Err(Failure::Input(
                "This transfer no longer accepts chunks. Check its current outcome.",
            ));
        }
        let finalize = files::upload(
            &self.context.client,
            &transfer,
            &selected,
            || self.active(),
            |p| self.progress.set(Some(p)),
        )
        .await?;
        if journal
            .finalize
            .as_ref()
            .is_some_and(|previous| previous != &finalize)
        {
            return Err(Failure::Input(
                "These checksums differ from the retained publication request. Start a new transfer for changed content.",
            ));
        }
        journal.finalize = Some(finalize);
        self.save(journal)?;
        let transfer = self.context.client.get_transfer(&id).await?;
        if !self.active() {
            return Err(Failure::Paused);
        }
        self.transfer.set(Some(Arc::new(transfer)));
        self.message.set(Some("All selected files are staged and verified. Choose Publish staged files to submit publication.".into()));
        Ok(())
    }
    pub fn refresh(&self, id: String) {
        let token = self.serial.fetch_add(1, Ordering::SeqCst) + 1;
        let this = self.clone();
        spawn_local(async move {
            let deadline = js_sys::Date::now() + 30.0 * 60.0 * 1000.0;
            for _ in 0..900 {
                if !this.current() || this.serial.load(Ordering::SeqCst) != token {
                    return;
                }
                let result = this.context.client.get_transfer(&id).await;
                if !this.current() || this.serial.load(Ordering::SeqCst) != token {
                    return;
                }
                let transfer = match result {
                    Ok(t) => t,
                    Err(e) => {
                        this.error(e.into());
                        return;
                    }
                };
                let mut pending = transfer.state == dto::TransferState::Publishing;
                let operation_id = match &transfer.operation_id {
                    Presence::Present(op) => Some(op.0.clone()),
                    Presence::Missing => this
                        .operation
                        .get_untracked()
                        .filter(|op| {
                            matches!(
                                op.operation_id.as_str(),
                                "finalize_transfer" | "cancel_transfer"
                            ) && !operation_terminal(&op.state)
                        })
                        .map(|op| op.id.0),
                };
                if let Some(op) = operation_id {
                    let result = this.context.client.get_operation(&op).await;
                    if !this.current() || this.serial.load(Ordering::SeqCst) != token {
                        return;
                    }
                    match result {
                        Ok(op) => {
                            pending |= !operation_terminal(&op.state);
                            this.operation.set(Some(op));
                        }
                        Err(e) => {
                            this.error(e.into());
                            return;
                        }
                    }
                }
                if matches!(
                    transfer.state,
                    dto::TransferState::Committed
                        | dto::TransferState::Cancelled
                        | dto::TransferState::Expired
                        | dto::TransferState::Failed
                ) && !pending
                {
                    // The server retains the final outcome; do not accumulate completed local journals.
                    let _ = this.store.forget(&transfer.id.0);
                    this.failed.set(false);
                    this.message.set(None);
                }
                this.transfer.set(Some(Arc::new(transfer)));
                if !pending {
                    return;
                }
                if js_sys::Date::now() >= deadline {
                    break;
                }
                if browser::delay(2000).await.is_err() {
                    return;
                }
            }
            if this.current() {
                this.message.set(Some(
                    "Automatic status checks stopped after 30 minutes. Refresh to continue.".into(),
                ));
            }
        });
    }
    pub fn submit(&self, cancel: bool) {
        if !self.begin() {
            return;
        }
        let this = self.clone();
        spawn_local(async move {
            let result = this.submission(cancel).await;
            if !this.current() {
                return;
            }
            this.busy.set(false);
            if let Err(error) = result {
                this.error(error);
            }
            if let Some(t) = this.transfer.get_untracked() {
                this.refresh(t.id.0.clone());
            }
        });
    }
    async fn submission(&self, cancel: bool) -> Result<(), Failure> {
        let transfer = self
            .transfer
            .get_untracked()
            .ok_or(Failure::Input("Refresh the transfer before submitting."))?;
        let mut journal = match self.journal.get_untracked() {
            Some(journal) => journal,
            None => {
                let mut journal = Journal::new(dto::CreateTransferRequest {
                    target: transfer.target.clone(),
                    files: transfer
                        .files
                        .iter()
                        .map(|f| dto::TransferFileInput {
                            file_key: f.file_key.clone(),
                            logical_path: f.logical_path.clone(),
                            size_bytes: f.size_bytes.clone(),
                        })
                        .collect(),
                })?;
                journal.transfer = Some(transfer.id.0.clone());
                journal
            }
        };
        if !cancel && journal.finalize.is_none() {
            return Err(Failure::Input(
                "Select and verify the original files before publication.",
            ));
        }
        self.save(journal.clone())?;
        let operation = if cancel {
            self.context
                .client
                .cancel_transfer(&transfer.id.0, &journal.cancel_key, &transfer.revision.0)
                .await?
        } else {
            self.context
                .client
                .finalize_transfer(
                    &transfer.id.0,
                    &journal.finalize_key,
                    journal.finalize.as_ref().expect("checked"),
                )
                .await?
        };
        if !self.current() {
            return Err(Failure::Paused);
        }
        if operation.operation_id
            != if cancel {
                "cancel_transfer"
            } else {
                "finalize_transfer"
            }
        {
            return Err(UiError::Protocol.into());
        }
        self.operation.set(Some(operation.clone()));
        if cancel {
            journal.finalize = None;
            self.save(journal)?;
        }
        self.message.set(Some(if cancel { "Cancellation request recorded. Check the transfer state for the actual outcome." } else { "Publication submitted. Files are not published until the final committed outcome is confirmed." }.into()));
        if operation_terminal(&operation.state) && operation.state != dto::OperationState::Completed
        {
            self.message.set(Some("The operation stopped without successful completion. Inspect its recorded error before continuing.".into()));
        }
        Ok(())
    }
}
