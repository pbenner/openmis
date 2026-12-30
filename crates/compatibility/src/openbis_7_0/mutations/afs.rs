//! Locked AFS owner access and first FILES registration. Storage publication and
//! the native creation message must participate in the caller's same decision.
mod admission;
mod batch;
mod catalog;
mod read;
mod verification;
use super::{
    MutationError, NativeMutationRules, database_error,
    identifiers::{NativeSequence, SequencePreview, preview_sequence_in},
    locking,
    transaction::{self, TransactionSeal},
};
use crate::openbis_7_0::{
    access::AccessDirectory,
    afs::initial_location,
    records::{RecordKind, query::Head, query_resource, record_resource},
    storage::{CommittedLocation, NativeLocation, StoreBindings, storage_resource},
};
pub use admission::UploadOwner;
pub use batch::PlannedAfsOwners;
use openmis_domain::{
    authorization::Resource,
    entities::mutations::{Change, RecordClass, authorize_change},
    files::Owner,
};
pub use read::{AfsOwnerObservation, AfsOwnerReader};
use serde_json::Value;
use sqlx::PgConnection;
use std::collections::BTreeSet;
pub use verification::AfsOwnerVerification;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfsAccess {
    Read,
    Write,
}
#[derive(Debug, Clone)]
pub struct AfsIncoming {
    pub store_code: String,
    pub store_uuid: String,
    pub share: String,
}
pub struct AfsOwnerWriter {
    access: AccessDirectory,
    bindings: StoreBindings,
    incoming: AfsIncoming,
    rules: NativeMutationRules,
}
pub struct PlannedAfsOwner {
    actor: String,
    actor_key: i64,
    owner: Owner,
    mode: AfsAccess,
    head: Head,
    heads: Vec<Head>,
    before: verification::CatalogState,
    after: Option<verification::CatalogState>,
    registration: Option<catalog::Registration>,
    sequence: Option<SequencePreview>,
    location: CommittedLocation,
    allocated: Vec<String>,
    scopes: Vec<String>,
    seal: TransactionSeal,
}
impl AfsOwnerWriter {
    /// Trusted pre-staging selection, never an authorization grant. Existing
    /// catalog locations are authoritative; only an absent registration uses the
    /// configured incoming store/share and native initial-placement convention.
    pub fn location_for(
        &self,
        observed: &AfsOwnerObservation,
    ) -> Result<CommittedLocation, MutationError> {
        observed
            .owner
            .validate()
            .map_err(|_| MutationError::Invalid)?;
        if !matches!(
            observed.owner.kind,
            RecordClass::Object | RecordClass::Collection
        ) {
            return Err(MutationError::Unsupported);
        }
        if let Some(location) = &observed.location {
            return Ok(location.clone());
        }
        let location = initial_location(&self.incoming.store_uuid, &observed.owner.id)
            .map_err(|_| MutationError::Invalid)?;
        self.bindings
            .resolve(NativeLocation {
                store_code: &self.incoming.store_code,
                store_uuid: &self.incoming.store_uuid,
                share: &self.incoming.share,
                dataset: &observed.owner.id,
                location: &location,
            })
            .map_err(|_| MutationError::Unsupported)
    }
    pub fn new(
        access: AccessDirectory,
        bindings: StoreBindings,
        incoming: AfsIncoming,
    ) -> Result<Self, MutationError> {
        let location =
            initial_location(&incoming.store_uuid, "owner").map_err(|_| MutationError::Invalid)?;
        bindings
            .resolve(NativeLocation {
                store_code: &incoming.store_code,
                store_uuid: &incoming.store_uuid,
                share: &incoming.share,
                dataset: "owner",
                location: &location,
            })
            .map_err(|_| MutationError::Invalid)?;
        Ok(Self {
            access,
            bindings,
            incoming,
            rules: NativeMutationRules::default(),
        })
    }
    pub fn with_native_rules(mut self, rules: NativeMutationRules) -> Self {
        self.rules = rules;
        self
    }
    pub async fn prepare_in(
        &self,
        c: &mut PgConnection,
        actor: &str,
        owner: Owner,
        mode: AfsAccess,
    ) -> Result<PlannedAfsOwner, MutationError> {
        owner.validate().map_err(|_| MutationError::Invalid)?;
        let kind = match owner.kind {
            RecordClass::Object => RecordKind::Objects,
            RecordClass::Collection => RecordKind::Collections,
            _ => return Err(MutationError::Protected),
        };
        let actor_key = actor
            .parse::<i64>()
            .ok()
            .filter(|v| *v > 0)
            .ok_or(MutationError::Invalid)?;
        transaction::lock_access(c, false).await?;
        locking::definitions(c).await?;
        let (context, now) = transaction::context(c, &self.access, actor).await?;
        let first = locking::visible(c, &context, now, kind, &owner.id).await?;
        if mode == AfsAccess::Write {
            authorize_change(&context, owner.kind, Change::Update, &first.scope, now)
                .map_err(|_| MutationError::Forbidden)?;
        }
        let mut identities = BTreeSet::from([(kind, owner.id.clone())]);
        if kind == RecordKind::Objects
            && let Some(collection) = catalog::collection(c, first.technical_id).await?
        {
            identities.insert((RecordKind::Collections, collection));
        }
        let exclusive = if mode == AfsAccess::Write {
            identities.clone()
        } else {
            BTreeSet::new()
        };
        let heads = locking::records(c, &context, now, &identities, &exclusive).await?;
        let head = heads
            .iter()
            .find(|h| h.kind == kind && h.id == owner.id)
            .ok_or(MutationError::Changed)?
            .clone();
        if head != first {
            return Err(MutationError::Changed);
        }
        if kind == RecordKind::Objects
            && catalog::collection(c, head.technical_id)
                .await?
                .is_some_and(|id| !identities.contains(&(RecordKind::Collections, id)))
        {
            return Err(MutationError::Changed);
        }
        catalog::access(c, &head, mode).await?;
        locking::advisory(
            c,
            &format!("openmis:afs-owner:{}:{}", owner.id.len(), owner.id),
        )
        .await?;
        sqlx::query("LOCK TABLE data_stores IN SHARE MODE NOWAIT")
            .execute(&mut *c)
            .await
            .map_err(database_error)?;
        let existing = catalog::existing(c, &head, &heads, &self.bindings).await?;
        let (registration, sequence, location, allocated) = if let Some(location) = existing {
            (None, None, location, Vec::new())
        } else {
            if mode != AfsAccess::Write {
                return Err(MutationError::NotFound);
            }
            for h in &heads {
                catalog::can_attach(c, h).await?;
            }
            let object = (kind == RecordKind::Objects).then_some(head.technical_id);
            let collection = heads
                .iter()
                .find(|h| h.kind == RecordKind::Collections)
                .map(|h| h.technical_id);
            self.rules.check_dataset(
                "FILES",
                object.is_some(),
                head.scope.space_id.is_some(),
                collection.is_some(),
            )?;
            let registration =
                catalog::Registration::prepare(c, &owner.id, object, collection, &self.incoming)
                    .await?;
            let location = self
                .bindings
                .resolve(NativeLocation {
                    store_code: &self.incoming.store_code,
                    store_uuid: &self.incoming.store_uuid,
                    share: &self.incoming.share,
                    dataset: &owner.id,
                    location: &registration.location,
                })
                .map_err(|_| MutationError::Unsupported)?;
            let sequence = preview_sequence_in(c, NativeSequence::Dataset, 1).await?;
            let allocated = vec![format!(
                "{}:{}",
                NativeSequence::Dataset.name(),
                sequence.values()[0]
            )];
            (Some(registration), Some(sequence), location, allocated)
        };
        let mut scopes = vec![
            storage_resource(&location.resource),
            record_resource(RecordKind::Datasets, &owner.id),
            query_resource(RecordKind::Datasets),
        ];
        for h in &heads {
            scopes.extend([record_resource(h.kind, &h.id), query_resource(h.kind)]);
        }
        scopes.sort();
        scopes.dedup();
        let before = verification::CatalogState::capture(c, &heads, &owner.id).await?;
        let seal = TransactionSeal::capture(c).await?;
        Ok(PlannedAfsOwner {
            actor: actor.into(),
            actor_key,
            owner,
            mode,
            head,
            heads,
            before,
            after: None,
            registration,
            sequence,
            location,
            allocated,
            scopes,
            seal,
        })
    }
}
impl PlannedAfsOwner {
    pub fn owner(&self) -> &Owner {
        &self.owner
    }
    pub fn creates_dataset(&self) -> bool {
        self.registration.is_some()
    }
    pub fn location(&self) -> &CommittedLocation {
        &self.location
    }
    pub fn allocated_ids(&self) -> &[String] {
        &self.allocated
    }
    pub fn publication_scopes(&self) -> &[String] {
        &self.scopes
    }
    pub fn receipt_scope(&self) -> &Resource {
        &self.head.scope
    }
    pub fn dataset_code(&self) -> &str {
        &self.owner.id
    }
    pub async fn apply_in(&mut self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.check_before(c).await?;
        if let Some(registration) = &self.registration {
            let sequence = self.sequence.take().ok_or(MutationError::Changed)?;
            let key = sequence.values()[0];
            sequence.consume_in(c).await?;
            registration
                .apply(c, key, &self.owner.id, self.actor_key, &self.heads)
                .await?;
        }
        self.capture_after(c).await
    }
    async fn check_before(&self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if self.after.is_some() {
            return Err(MutationError::Changed);
        }
        if verification::CatalogState::capture(c, &self.heads, &self.owner.id).await? != self.before
        {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
    async fn capture_after(&mut self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.after =
            Some(verification::CatalogState::capture(c, &self.heads, &self.owner.id).await?);
        Ok(())
    }
    pub async fn recheck_in(
        &self,
        c: &mut PgConnection,
        access: &AccessDirectory,
    ) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if self.after.is_none() {
            return Err(MutationError::Changed);
        }
        let (context, now) = transaction::context(c, access, &self.actor).await?;
        let head = locking::visible(c, &context, now, self.head.kind, &self.owner.id).await?;
        if head != self.head {
            return Err(MutationError::Changed);
        }
        if self.mode == AfsAccess::Write {
            authorize_change(&context, self.owner.kind, Change::Update, &head.scope, now)
                .map_err(|_| MutationError::Forbidden)?;
        }
        catalog::access(c, &head, self.mode).await?;
        if self.after.as_ref()
            != Some(&verification::CatalogState::capture(c, &self.heads, &self.owner.id).await?)
        {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
}
