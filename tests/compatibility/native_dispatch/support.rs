use super::*;
use openmis_coordination::control::ControlStore;
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
pub async fn pool(url: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(4)
        .connect_with(
            url.parse::<PgConnectOptions>()
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap()
}
pub struct Harness {
    pub records: Arc<openmis_server::services::records::RecordServices>,
    pub access: AccessDirectory,
    pub pause: Arc<Pause>,
    pub store: ControlStore,
    pub queue: JobQueue,
    pub dispatcher: NativeDispatcher,
    pub actor: String,
    pub key: String,
}
impl Harness {
    pub fn request(
        &self,
        label: &str,
        operation: &str,
        target: &str,
        payload: Value,
        revision: Option<&str>,
    ) -> OperationRequest {
        OperationRequest {
            principal: self.actor.clone(),
            idempotency_key: format!("{}-{label}", self.key),
            identity: RequestIdentity {
                operation_id: operation.into(),
                target: target.into(),
                payload,
                preconditions: revision
                    .map(|v| BTreeMap::from([("if-match".into(), format!("\"{v}\""))]))
                    .unwrap_or_default(),
            },
        }
    }
    async fn dispatch(
        &self,
        request: OperationRequest,
    ) -> (
        String,
        Arc<openmis_coordination::jobs::JobClaim>,
        DispatchOutcome,
    ) {
        let Submission::Job(job) = self.queue.submit(request).await.unwrap() else {
            panic!("Fresh request")
        };
        let claim = Arc::new(
            self.queue
                .claim(1, "native-dispatch-test", self.dispatcher.kinds())
                .await
                .unwrap()
                .unwrap(),
        );
        assert_eq!(claim.id(), job.id);
        let outcome = self
            .dispatcher
            .dispatch(self.queue.clone(), claim.clone())
            .await
            .unwrap();
        (job.id, claim, outcome)
    }
    pub async fn success(&self, request: OperationRequest) -> Value {
        let (notify, paused) = tokio::sync::oneshot::channel();
        let (resume, wait) = std::sync::mpsc::channel();
        *self.pause.0.lock().unwrap() = Some((notify, wait));
        let release = Release(Some(resume));
        let observed = tokio::spawn({
            let store = self.store.clone();
            let actor = self.actor.clone();
            let access = self.access.clone();
            let records = self.records.clone();
            async move {
                let id = paused.await.unwrap();
                let pending = store.operation_for(&actor, &id).await.unwrap().unwrap();
                assert!(!pending.state.terminal());
                let context = access.current(&actor).await.unwrap().unwrap();
                use openmis_server::http::operations::OperationVisibility;
                assert!(
                    records.visible(&context, &pending, 0).await.unwrap(),
                    "An operation's own publication barrier must not hide its status"
                );
                drop(release);
            }
        });
        let retry = request.clone();
        let dispatched = self.dispatch(request);
        let (id, claim, outcome) = dispatched.await;
        observed.await.unwrap();
        assert!(
            matches!(outcome, DispatchOutcome::Completed),
            "Native worker must publish its typed result"
        );
        self.queue.finish(&claim).await.unwrap();
        let record = self
            .store
            .inspect_operation(
                &OperationScope {
                    principal: self.actor.clone(),
                    administrator: false,
                },
                &id,
                1_048_576,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(record.state, OperationState::Completed);
        assert_eq!(record.id, id);
        let Some(Submission::ExistingOperation(replayed)) =
            self.queue.lookup_request(&retry).await.unwrap()
        else {
            panic!("Native retry must retain its operation after target removal");
        };
        assert_eq!(replayed.id, record.id);
        assert_eq!(replayed.result_body, record.result_body);
        use openmis_server::http::operations::OperationVisibility;
        let context = self.access.current(&self.actor).await.unwrap().unwrap();
        assert!(
            self.records.visible(&context, &record, 0).await.unwrap(),
            "Completed deletion receipts must remain visible through retained scope"
        );
        let body = record.result_body.unwrap();
        dto::OperationResult::from_json(&body).unwrap();
        serde_json::from_str(&body).unwrap()
    }
    pub async fn reject(&self, request: OperationRequest, expected: &str) {
        let (_, claim, outcome) = self.dispatch(request).await;
        let DispatchOutcome::Rejected(code) = outcome else {
            panic!("Validation must reject before admission")
        };
        assert_eq!(code, expected);
        self.queue.reject(&claim, &code).await.unwrap();
    }
}

type Paused = (
    tokio::sync::oneshot::Sender<String>,
    std::sync::mpsc::Receiver<()>,
);
#[derive(Default)]
pub struct Pause(std::sync::Mutex<Option<Paused>>);
impl openmis_coordination::coordinator::CoordinatorObserver for Pause {
    fn reached(
        &self,
        event: &openmis_coordination::coordinator::CoordinatorEvent<'_>,
    ) -> Result<(), openmis_coordination::coordinator::CoordinatorError> {
        if event.point == openmis_coordination::coordinator::CoordinatorPoint::IntentDurable
            && let Some((notify, wait)) = self.0.lock().unwrap().take()
        {
            notify
                .send(event.operation_id.into())
                .map_err(|_| openmis_coordination::coordinator::CoordinatorError::Interrupted)?;
            wait.recv_timeout(Duration::from_secs(10))
                .map_err(|_| openmis_coordination::coordinator::CoordinatorError::Interrupted)?;
        }
        Ok(())
    }
}
struct Release(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(send) = self.0.take() {
            let _ = send.send(());
        }
    }
}
