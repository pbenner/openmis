use super::*;
use crate::{
    decision::DecisionInput,
    operation::{AdmissionEvidence, DecisionPermit, OperationRequest, OperationState},
    participant::{ParticipantRecord, ParticipantState},
};
use std::collections::BTreeSet;

impl Coordinator {
    /// Resolve or replay accepted work before rebuilding any private input. A
    /// missing result permits fresh staging; undecided work remains pending and
    /// must pass fenced recovery rather than repeating business effects.
    pub async fn resume_existing_job<V: ResultVerifier>(
        &self,
        claim: &crate::jobs::JobClaim,
        verifier: &V,
    ) -> Result<Option<Execution>, CoordinatorError> {
        if claim.epoch() != self.epoch {
            return Err(CoordinatorError::StaleOwner);
        }
        crate::jobs::control::check_claim(&self.store, claim).await?;
        if let Some(id) = claim.operation_id() {
            return self.resume_decided(id, verifier).await.map(Some);
        }
        let request = claim.request().map_err(|_| CoordinatorError::Invalid)?;
        let Some(record) = self.store.lookup_operation_request(request).await? else {
            return Ok(None);
        };
        crate::jobs::control::attach_replay(&self.store, claim, &record.id).await?;
        self.resume_decided(&record.id, verifier).await.map(Some)
    }
    /// Retry an already decided operation within this active generation. This
    /// entry point cannot apply business SQL or choose a missing decision.
    pub async fn resume_decided<V: ResultVerifier>(
        &self,
        id: &str,
        verifier: &V,
    ) -> Result<Execution, CoordinatorError> {
        let mut connection = self
            .store
            .pool
            .acquire()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        let record = operation::load(&mut connection, id)
            .await?
            .ok_or(CoordinatorError::Invalid)?;
        if !record.coordinated {
            return Err(CoordinatorError::Invalid);
        }
        if record.state.terminal() {
            return Ok(Execution::Replay(Box::new(record)));
        }
        operation::owner(&mut connection, self.epoch, false).await?;
        drop(connection);
        let _budget = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| CoordinatorError::Busy)?;
        let Some(permit) = self.store.decision_permit(id, self.epoch).await? else {
            return Ok(Execution::Pending {
                operation_id: id.into(),
                error: CoordinatorError::UnknownOutcome,
            });
        };
        Ok(match self.resolve_decided(&permit, verifier).await {
            Ok(proof) => Execution::Resolved(proof),
            Err(error) => {
                if !matches!(error, CoordinatorError::Busy | CoordinatorError::Conflict) {
                    let _retained = mark_recovering(&self.store, id, self.epoch).await;
                }
                Execution::Pending {
                    operation_id: id.into(),
                    error,
                }
            }
        })
    }
    pub async fn execute<M: Mutation, V: ResultVerifier>(
        &self,
        request: OperationRequest,
        mutation: M,
        verifier: &V,
    ) -> Result<Execution, CoordinatorError> {
        self.execute_inner(request, mutation, verifier, None).await
    }
    pub async fn execute_job<M: Mutation, V: ResultVerifier>(
        &self,
        claim: &crate::jobs::JobClaim,
        mutation: M,
        verifier: &V,
    ) -> Result<Execution, CoordinatorError> {
        if claim.epoch() != self.epoch {
            return Err(CoordinatorError::StaleOwner);
        }
        let request = claim
            .request()
            .map_err(|_| CoordinatorError::Invalid)?
            .clone();
        self.execute_inner(request, mutation, verifier, Some(claim))
            .await
    }
    async fn execute_inner<M: Mutation, V: ResultVerifier>(
        &self,
        request: OperationRequest,
        mut mutation: M,
        verifier: &V,
        job: Option<&crate::jobs::JobClaim>,
    ) -> Result<Execution, CoordinatorError> {
        // Even a full/retired worker may return an existing identity. The durable
        // admission transaction repeats this lookup before running fresh validation.
        if let Some(record) = self.store.lookup_operation_request(&request).await? {
            if let Some(claim) = job {
                crate::jobs::control::attach_replay(&self.store, claim, &record.id).await?;
            }
            return Ok(Execution::Replay(Box::new(record)));
        }
        let _budget = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| CoordinatorError::Busy)?;
        let mut validation = None;
        let mut validation_error = None;
        let admission = self
            .store
            .admit_coordinated_operation(
                request,
                self.epoch,
                self.limits.operations,
                || async {
                    let prepared = match self.validate(&mut mutation).await {
                        Ok(prepared) => prepared,
                        Err(error) => {
                            let admission = error.clone().admission();
                            validation_error = Some(error);
                            return Err(admission);
                        }
                    };
                    validation = Some(prepared.0);
                    Ok((prepared.1, prepared.2, mutation.receipt_authorization()))
                },
                job,
            )
            .await
            .map_err(|error| validation_error.unwrap_or_else(|| error.into()))?;
        if admission.replayed {
            if let Some(claim) = job {
                crate::jobs::control::attach_replay(&self.store, claim, &admission.operation.id)
                    .await?;
            }
            return Ok(Execution::Replay(Box::new(admission.operation)));
        }
        let id = admission.operation.id;
        let work = validation.ok_or(CoordinatorError::Invalid)?;
        let result = async {
            self.observe(&id, CoordinatorPoint::IntentDurable, None)?;
            self.run_fresh(&id, work, &mut mutation, verifier).await
        }
        .await;
        Ok(match result {
            Ok(proof) => Execution::Resolved(proof),
            Err(error) => {
                let _retained = mark_recovering(&self.store, &id, self.epoch).await;
                Execution::Pending {
                    operation_id: id,
                    error,
                }
            }
        })
    }
    async fn validate<M: Mutation>(
        &self,
        mutation: &mut M,
    ) -> Result<(Validation, AdmissionEvidence, Vec<String>), CoordinatorError> {
        let resources = mutation.databases();
        let ordered: BTreeSet<_> = resources.iter().collect();
        if ordered.len() != resources.len() || resources.len() > 256 {
            return Err(CoordinatorError::Invalid);
        }
        let mut transactions = BTreeMap::new();
        for resource in ordered {
            let driver = self
                .postgres
                .get(resource)
                .ok_or(CoordinatorError::Invalid)?;
            transactions.insert(resource.clone(), driver.validation().await?);
        }
        let mut validation = Validation { transactions };
        let mut plan = mutation.validate(&mut validation).await?;
        if plan
            .storage_trees
            .keys()
            .any(|resource| !plan.storage.contains_key(resource))
        {
            return Err(CoordinatorError::Invalid);
        }
        let mut participants = Vec::new();
        for tx in validation.transactions.values_mut() {
            participants.push(tx.admission().await?);
        }
        for (resource, changes) in plan.storage {
            let driver = self
                .storage
                .get(&resource)
                .ok_or(CoordinatorError::Invalid)?;
            participants.push(match plan.storage_trees.remove(&resource) {
                Some(trees) => driver.admission_ordered(trees, changes).await?,
                None => driver.admission(changes).await?,
            });
        }
        Ok((
            validation,
            AdmissionEvidence {
                participants,
                allocated_ids: plan.allocated_ids,
                targets: plan.targets,
            },
            plan.publication_scopes,
        ))
    }
    async fn run_fresh<M: Mutation, V: ResultVerifier>(
        &self,
        id: &str,
        validation: Validation,
        mutation: &mut M,
        verifier: &V,
    ) -> Result<ResolvedOperation, CoordinatorError> {
        let tickets = self.store.participants(id, self.epoch).await?;
        let mut writes = WriteSet {
            operation_id: id.into(),
            epoch: self.epoch,
            transactions: BTreeMap::new(),
        };
        for (resource, tx) in validation.transactions {
            let ticket = tickets
                .iter()
                .find(|t| t.resource() == resource)
                .ok_or(CoordinatorError::Invalid)?;
            writes
                .transactions
                .insert(resource, tx.attach(&self.store, ticket.clone()).await?);
        }
        let cancelled: bool = sqlx::query_scalar(
            "SELECT cancel_requested FROM openmis_control.operation WHERE id=$1",
        )
        .bind(id)
        .fetch_one(&self.store.pool)
        .await
        .map_err(|_| CoordinatorError::Unavailable)?;
        let applied = if cancelled {
            Err(CoordinatorError::Business("cancelled".into()))
        } else {
            match mutation.apply(&mut writes).await {
                Ok(result) => {
                    // Reject malformed/oversized receipts while every native
                    // transaction can still roll back normally. The immutable
                    // decision validates again after prepare, but application
                    // formatting errors must not strand prepared transactions.
                    let mut input = DecisionInput {
                        outcome: Outcome::Commit,
                        result_body: Some(result.body),
                        result_identity: Some(result.identity),
                        error_code: None,
                        max_result_bytes: self.limits.max_result_bytes,
                    };
                    match crate::decision::validate(&mut input) {
                        Ok(_) => mutation.before_prepare(&mut writes).await.map(|()| input),
                        Err(error) => Err(error.into()),
                    }
                }
                Err(error) => Err(error),
            }
        };
        let input = match applied {
            Ok(input) => {
                self.prepare_all(id, &tickets, writes).await?;
                input
            }
            Err(error) => {
                writes.rollback().await?;
                DecisionInput {
                    outcome: Outcome::Abort,
                    result_body: None,
                    result_identity: None,
                    error_code: Some(error.code()),
                    max_result_bytes: self.limits.max_result_bytes,
                }
            }
        };
        self.observe(id, CoordinatorPoint::BeforeDecision, None)?;
        let permit = self.store.record_decision(id, self.epoch, input).await?;
        self.observe(id, CoordinatorPoint::DecisionCommitted, None)?;
        self.resolve_decided(&permit, verifier).await
    }
    async fn resolve_decided<V: ResultVerifier>(
        &self,
        permit: &DecisionPermit,
        verifier: &V,
    ) -> Result<ResolvedOperation, CoordinatorError> {
        let id = &permit.operation_id;
        begin_resolution(&self.store, permit).await?;
        for ticket in self.store.participants(id, self.epoch).await? {
            if ticket.kind == "postgresql" {
                self.postgres
                    .get(ticket.resource())
                    .ok_or(CoordinatorError::Invalid)?
                    .resolve(&self.store, permit, &ticket)
                    .await?;
            } else {
                self.storage
                    .get(ticket.resource())
                    .ok_or(CoordinatorError::Invalid)?
                    .resolve(permit, &ticket)
                    .await?;
            }
            self.observe(
                id,
                CoordinatorPoint::ParticipantResolved,
                Some(ticket.resource()),
            )?;
        }
        self.observe(id, CoordinatorPoint::AllParticipantsResolved, None)?;
        verified_resolution(&self.store, permit, verifier).await
    }
    async fn prepare_all(
        &self,
        id: &str,
        tickets: &[ParticipantRecord],
        writes: WriteSet,
    ) -> Result<(), CoordinatorError> {
        // Payload copies already finished. Storage preparation only synchronizes
        // staged objects/journals; database transactions stay bounded and ordered.
        for ticket in tickets.iter().filter(|t| t.kind == "storage") {
            self.observe(
                id,
                CoordinatorPoint::BeforeParticipantPrepare,
                Some(ticket.resource()),
            )?;
            self.storage
                .get(ticket.resource())
                .ok_or(CoordinatorError::Invalid)?
                .prepare(ticket)
                .await?;
            self.observe(
                id,
                CoordinatorPoint::ParticipantPrepared,
                Some(ticket.resource()),
            )?;
        }
        for (resource, tx) in writes.transactions {
            self.observe(
                id,
                CoordinatorPoint::BeforeParticipantPrepare,
                Some(&resource),
            )?;
            tx.prepare().await?;
            self.observe(id, CoordinatorPoint::ParticipantPrepared, Some(&resource))?;
        }
        Ok(())
    }
}
pub(crate) async fn mark_recovering(
    store: &ControlStore,
    id: &str,
    epoch: i64,
) -> Result<(), CoordinatorError> {
    let mut tx = store
        .pool
        .begin()
        .await
        .map_err(|_| CoordinatorError::Unavailable)?;
    let owner: Option<i64> = sqlx::query_scalar(
        "SELECT owner_epoch FROM openmis_control.operation WHERE id=$1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| CoordinatorError::Unavailable)?;
    if owner != Some(epoch) {
        return Err(CoordinatorError::StaleOwner);
    }
    operation::resolution_owner(&mut tx, epoch, true).await?;
    sqlx::query("UPDATE openmis_control.operation SET state='recovering',revision=revision+1,updated_at=clock_timestamp() WHERE id=$1 AND state NOT IN ('completed','failed','cancelled','recovering')").bind(id).execute(&mut *tx).await.map_err(|_|CoordinatorError::Unavailable)?;
    tx.commit().await.map_err(|_| CoordinatorError::Unavailable)
}
pub(crate) async fn begin_resolution(
    store: &ControlStore,
    permit: &DecisionPermit,
) -> Result<(), CoordinatorError> {
    let mut tx = store
        .pool
        .begin()
        .await
        .map_err(|_| CoordinatorError::Unavailable)?;
    crate::participant::lock_operation(&mut tx, &permit.operation_id, permit.epoch, true).await?;
    let mut record = operation::load(&mut tx, &permit.operation_id)
        .await?
        .ok_or(CoordinatorError::Invalid)?;
    if !record.coordinated || record.decision != Some(permit.outcome) {
        return Err(CoordinatorError::Conflict);
    }
    let decided = if permit.outcome == Outcome::Commit {
        OperationState::CommitDecided
    } else {
        OperationState::AbortDecided
    };
    let next = if permit.outcome == Outcome::Commit {
        OperationState::Committing
    } else {
        OperationState::Aborting
    };
    // Serialize the allowed recovery -> decided -> resolving transitions in one
    // control transaction. Concurrent idempotent resolvers see the same state.
    if record.state == OperationState::Recovering {
        if !record.state.allows(decided) {
            return Err(CoordinatorError::Conflict);
        }
        sqlx::query("UPDATE openmis_control.operation SET state=$2,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1").bind(&record.id).bind(decided.as_str()).execute(&mut *tx).await.map_err(|_|CoordinatorError::Unavailable)?;
        record.state = decided;
    }
    if record.state != next {
        if !record.state.allows(next) {
            return Err(CoordinatorError::Conflict);
        }
        sqlx::query("UPDATE openmis_control.operation SET state=$2,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1").bind(&record.id).bind(next.as_str()).execute(&mut *tx).await.map_err(|_|CoordinatorError::Unavailable)?;
    }
    tx.commit().await.map_err(|_| CoordinatorError::Unavailable)
}
pub(crate) async fn verified_resolution<V: ResultVerifier>(
    store: &ControlStore,
    permit: &DecisionPermit,
    verifier: &V,
) -> Result<ResolvedOperation, CoordinatorError> {
    if permit.outcome == Outcome::Commit
        && (permit.result_body.is_none() || permit.result_identity.is_none())
    {
        return Err(CoordinatorError::UnknownOutcome);
    }
    let participants = store
        .participants(&permit.operation_id, permit.epoch)
        .await?;
    let expected = if permit.outcome == Outcome::Commit {
        ParticipantState::Committed
    } else {
        ParticipantState::Aborted
    };
    if participants.iter().any(|p| p.state() != expected) {
        return Err(CoordinatorError::UnknownOutcome);
    }
    let mut connection = store
        .pool
        .acquire()
        .await
        .map_err(|_| CoordinatorError::Unavailable)?;
    let record = operation::load(&mut connection, &permit.operation_id)
        .await?
        .ok_or(CoordinatorError::Invalid)?;
    if !record.coordinated || record.owner_epoch != permit.epoch {
        return Err(CoordinatorError::Invalid);
    }
    let mut claims: Vec<String> = sqlx::query_scalar(
        "SELECT resource FROM openmis_control.resource_write WHERE operation_id=$1",
    )
    .bind(&record.id)
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| CoordinatorError::Unavailable)?;
    claims.sort();
    if claims != record.targets {
        return Err(CoordinatorError::UnknownOutcome);
    }
    drop(connection);
    verifier
        .verify(&Verification {
            operation: &record,
            outcome: permit.outcome,
            result_body: permit.result_body.as_deref(),
            result_identity: permit.result_identity.as_ref(),
        })
        .await?;
    // Verification can perform I/O. Ownership is checked again before issuing a
    // proof, and the publisher must check its epoch again before completion.
    let mut connection = store
        .pool
        .acquire()
        .await
        .map_err(|_| CoordinatorError::Unavailable)?;
    operation::resolution_owner(&mut connection, permit.epoch, false).await?;
    crate::jobs::control::guard_operation(&mut connection, &permit.operation_id, permit.epoch)
        .await?;
    Ok(ResolvedOperation {
        id: record.id,
        epoch: permit.epoch,
        outcome: permit.outcome,
    })
}
