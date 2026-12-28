//! Restart resolution reads durable intent and decisions. It has no Mutation
//! interface and cannot rerun application writes. A verified physical fence is a
//! prerequisite even when every former-owner lease has expired.
use crate::{
    control::ControlStore,
    coordinator::{
        CoordinatorError, CoordinatorEvent, CoordinatorObserver, CoordinatorPoint, Execution,
        ResolvedOperation, ResultVerifier,
        execution::{begin_resolution, mark_recovering, verified_resolution},
    },
    fencing::RecoveryOwnership,
    operation,
    participant::{PgRecoveryParticipant, PgRecoverySettings, RecoveryState},
    storage_participant::StorageInventory,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub struct Recovery {
    store: ControlStore,
    ownership: RecoveryOwnership,
    postgres: BTreeMap<String, PgRecoveryParticipant>,
    storage: StorageInventory,
    budget: Arc<tokio::sync::Semaphore>,
    observer: Option<Arc<dyn CoordinatorObserver>>,
}
impl Recovery {
    pub async fn open(
        store: ControlStore,
        epoch: i64,
        databases: Vec<PgRecoverySettings>,
        storage: StorageInventory,
        max_active: usize,
        observer: Option<Arc<dyn CoordinatorObserver>>,
    ) -> Result<Self, CoordinatorError> {
        if !(1..=64).contains(&max_active) || !storage.matches_epoch(epoch) {
            return Err(CoordinatorError::Invalid);
        }
        let ownership = store
            .recovery_ownership(epoch)
            .await
            .map_err(|_| CoordinatorError::StaleOwner)?;
        let expected: BTreeSet<_> = ownership
            .inventory()
            .databases
            .iter()
            .map(|d| d.resource.as_str())
            .collect();
        let supplied: BTreeSet<_> = databases.iter().map(|d| d.resource.as_str()).collect();
        if supplied != expected || supplied.len() != databases.len() {
            return Err(CoordinatorError::Invalid);
        }
        let mut postgres = BTreeMap::new();
        // Verify every configured participant before any operation can be resolved.
        for config in databases {
            postgres.insert(
                config.resource.clone(),
                PgRecoveryParticipant::connect(store.clone(), epoch, config).await?,
            );
        }
        Ok(Self {
            store,
            ownership,
            postgres,
            storage,
            budget: Arc::new(tokio::sync::Semaphore::new(max_active)),
            observer,
        })
    }
    async fn guard(&self) -> Result<(), CoordinatorError> {
        let current = self
            .store
            .recovery_ownership(self.ownership.epoch())
            .await
            .map_err(|_| CoordinatorError::StaleOwner)?;
        if current.installation() != self.ownership.installation()
            || current.inventory() != self.ownership.inventory()
        {
            return Err(CoordinatorError::Invalid);
        }
        Ok(())
    }
    fn observe(
        &self,
        id: &str,
        point: CoordinatorPoint,
        resource: Option<&str>,
    ) -> Result<(), CoordinatorError> {
        self.observer.as_ref().map_or(Ok(()), |o| {
            o.reached(&CoordinatorEvent {
                operation_id: id,
                point,
                resource,
            })
        })
    }
    pub async fn pending(
        &self,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<String>, CoordinatorError> {
        self.guard().await?;
        if !(1..=1024).contains(&limit) {
            return Err(CoordinatorError::Invalid);
        }
        sqlx::query_scalar("SELECT id FROM openmis_control.operation WHERE coordinated AND owner_epoch=$1 AND state NOT IN ('completed','failed','cancelled') AND ($2::text IS NULL OR id>$2) ORDER BY id LIMIT $3").bind(self.ownership.epoch()).bind(after).bind(i64::from(limit)).fetch_all(&self.store.pool).await.map_err(|_|CoordinatorError::Unavailable)
    }
    pub async fn recover<V: ResultVerifier>(
        &self,
        id: &str,
        verifier: &V,
    ) -> Result<Execution, CoordinatorError> {
        self.guard().await?;
        let _budget = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| CoordinatorError::Busy)?;
        let mut connection = self
            .store
            .pool
            .acquire()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        let record = operation::load(&mut connection, id)
            .await?
            .ok_or(CoordinatorError::Invalid)?;
        drop(connection);
        if !record.coordinated {
            return Err(CoordinatorError::Invalid);
        }
        // Completed receipts keep their original generation. A fence transfers
        // only pending work; returning an immutable receipt needs no new owner.
        if record.state.terminal() {
            return Ok(Execution::Replay(Box::new(record)));
        }
        if record.owner_epoch != self.ownership.epoch() {
            return Err(CoordinatorError::Invalid);
        }
        for driver in self.postgres.values() {
            driver.verify_prepared_inventory().await?;
        }
        Ok(match self.resolve(id, verifier).await {
            Ok(proof) => Execution::Resolved(proof),
            Err(error) => {
                if !matches!(error, CoordinatorError::Busy | CoordinatorError::Conflict) {
                    let _retained = mark_recovering(&self.store, id, self.ownership.epoch()).await;
                }
                Execution::Pending {
                    operation_id: id.into(),
                    error,
                }
            }
        })
    }
    async fn resolve<V: ResultVerifier>(
        &self,
        id: &str,
        verifier: &V,
    ) -> Result<ResolvedOperation, CoordinatorError> {
        let epoch = self.ownership.epoch();
        let tickets = self.store.participants(id, epoch).await?;
        let permit = if let Some(permit) = self.store.decision_permit(id, epoch).await? {
            permit
        } else {
            // Absence of a decision does not itself authorize ABORT. Observe all
            // declared participants after the completed fence, without mutations.
            for ticket in &tickets {
                if ticket.kind == "postgresql" {
                    match self
                        .postgres
                        .get(ticket.resource())
                        .ok_or(CoordinatorError::Invalid)?
                        .observe(ticket)
                        .await?
                    {
                        RecoveryState::NeverStarted
                        | RecoveryState::Prepared
                        | RecoveryState::Aborted => {}
                        RecoveryState::Committed | RecoveryState::Unknown => {
                            return Err(CoordinatorError::UnknownOutcome);
                        }
                    }
                } else {
                    self.storage
                        .get(ticket.resource())
                        .ok_or(CoordinatorError::Invalid)?
                        .validate_recovery_abort(ticket)
                        .await?;
                }
            }
            self.guard().await?;
            self.store.record_recovery_abort(id, epoch).await?
        };
        self.observe(id, CoordinatorPoint::DecisionCommitted, None)?;
        begin_resolution(&self.store, &permit).await?;
        for ticket in self.store.participants(id, epoch).await? {
            self.guard().await?;
            if ticket.kind == "postgresql" {
                self.postgres
                    .get(ticket.resource())
                    .ok_or(CoordinatorError::Invalid)?
                    .resolve(&permit, &ticket)
                    .await?;
            } else {
                self.storage
                    .get(ticket.resource())
                    .ok_or(CoordinatorError::Invalid)?
                    .resolve(&permit, &ticket)
                    .await?;
            }
            self.observe(
                id,
                CoordinatorPoint::ParticipantResolved,
                Some(ticket.resource()),
            )?;
        }
        self.observe(id, CoordinatorPoint::AllParticipantsResolved, None)?;
        let proof = verified_resolution(&self.store, &permit, verifier).await?;
        self.guard().await?;
        Ok(proof)
    }
}
