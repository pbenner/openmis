//! Creation of collections, objects/components and datasets in the verified
//! profile. Physical registration requires the caller's coordinated storage,
//! pathinfo and message participants; this adapter writes main-database rows.
mod apply;
mod physical;
pub use physical::PhysicalRegistration;
pub(super) mod placement;
use super::*;
use crate::openbis_7_0::mutations::identifiers::{
    NativeSequence, SequencePreview, format_perm_id, preview_sequence_in,
};
use openmis_domain::authorization::Resource;
use openmis_domain::entities::mutations::normalize_code;
use placement::Target;

#[derive(Debug, Clone)]
pub enum CreatePlacement {
    Shared,
    Space(String),
    Project(String),
    Collection(String),
}
#[derive(Debug, Clone)]
pub enum DatasetOwner {
    Object(String),
    Collection(String),
}
#[derive(Debug, Clone)]
pub enum CreationKind {
    Collection {
        project: String,
    },
    Object {
        placement: CreatePlacement,
        container: Option<String>,
    },
    ContainerDataset {
        owner: DatasetOwner,
        datastore: String,
    },
    PhysicalDataset {
        owner: DatasetOwner,
        datastore: String,
        storage: PhysicalRegistration,
    },
}
impl CreationKind {
    fn entity_kind(&self) -> EntityKind {
        match self {
            Self::Collection { .. } => EntityKind::Collection,
            Self::Object { .. } => EntityKind::Object,
            Self::ContainerDataset { .. } | Self::PhysicalDataset { .. } => EntityKind::Dataset,
        }
    }
}
#[derive(Debug, Clone)]
pub struct ResearchCreation {
    pub kind: CreationKind,
    /// Omit only for verified object-code generation or a generated dataset ID.
    pub code: Option<String>,
    pub type_code: String,
    pub properties: Properties,
    pub metadata: Metadata,
}
pub struct PlannedCreation {
    command: ResearchCreation,
    rules: NativeMutationRules,
    actor: String,
    actor_key: i64,
    id: String,
    code: String,
    key: i64,
    type_key: i64,
    target: Target,
    physical: Option<physical::PlannedPhysical>,
    properties: PropertyPlan,
    normalized: Properties,
    definition_revision: String,
    metadata: Option<String>,
    sequences: Option<Vec<SequencePreview>>,
    allocations: Vec<String>,
    scopes: Vec<String>,
    seal: TransactionSeal,
    applied_revision: Option<String>,
    applied: bool,
}
impl<B: ReadBarrier> ResearchWriter<B> {
    pub async fn create_in(
        &self,
        c: &mut PgConnection,
        actor: &str,
        command: ResearchCreation,
    ) -> Result<PlannedCreation, MutationError> {
        let actor_key = actor
            .parse::<i64>()
            .ok()
            .filter(|k| *k > 0)
            .ok_or(MutationError::Invalid)?;
        let metadata = encode_metadata(&command.metadata)?;
        transaction::lock_access(c, false).await?;
        locking::definitions(c).await?;
        let (context, now) = transaction::context(c, &self.access, actor).await?;
        let kind = command.kind.entity_kind();
        let target = placement::resolve(c, &context, now, &command).await?;
        if kind == EntityKind::Dataset {
            self.rules.check_dataset(
                &command.type_code,
                target.object.is_some(),
                target.space.is_some(),
                target.collection.is_some(),
            )?;
        }
        authorize_change(
            &context,
            record_class(kind),
            Change::Create,
            &target.scope,
            now,
        )
        .map_err(|_| MutationError::Forbidden)?;
        if query::definition_bytes(c, record_kind(kind), &command.type_code)
            .await
            .map_err(|_| MutationError::Unsupported)?
            > 8_388_608
        {
            return Err(MutationError::Invalid);
        }
        let definition = entity_type_in(c, kind, &command.type_code)
            .await
            .map_err(|_| MutationError::Unavailable)?
            .ok_or(MutationError::Unsupported)?;
        locking::uniqueness(c, &definition.entity).await?;
        let validated = behaviors::validate_in(
            c,
            &self.access,
            ValidationRequest {
                supplied: None,
                actor,
                now,
                kind,
                type_code: &command.type_code,
                values: &command.properties,
                previous: None,
            },
        )
        .await?;
        if kind == EntityKind::Object {
            locking::advisory(c, "openmis:native-object-codes").await?;
        }
        let code = match &command.code {
            Some(code) => Some(normalize_code(code).map_err(|_| MutationError::Invalid)?),
            None if kind == EntityKind::Object => Some(
                behaviors::generated_code_candidate_in(
                    c,
                    &command.type_code,
                    self.rules.object_codes,
                )
                .await?,
            ),
            None if kind == EntityKind::Dataset => None,
            None => return Err(MutationError::Invalid),
        };
        if let Some(code) = &code {
            if kind == EntityKind::Object
                && target.identifier_prefix.chars().count() + code.chars().count() > 404
            {
                return Err(MutationError::Invalid);
            }
            target
                .duplicate(
                    c,
                    kind,
                    code,
                    definition.technical_id,
                    definition
                        .entity
                        .object_options
                        .as_ref()
                        .is_some_and(|o| o.subcode_unique),
                )
                .await?;
        }
        let mut sequences = Vec::new();
        let id = if kind != EntityKind::Dataset || code.is_none() {
            let preview = preview_sequence_in(c, NativeSequence::PermId, 1).await?;
            let millis: i64 = sqlx::query_scalar(
                "SELECT floor(extract(epoch FROM current_timestamp)*1000)::bigint",
            )
            .fetch_one(&mut *c)
            .await
            .map_err(database_error)?;
            let id = format_perm_id(millis, preview.values()[0])?;
            sequences.push(preview);
            id
        } else {
            code.clone().ok_or(MutationError::Invalid)?
        };
        let code = code.unwrap_or_else(|| id.clone());
        let sequence = match kind {
            EntityKind::Collection => NativeSequence::Collection,
            EntityKind::Object => NativeSequence::Object,
            EntityKind::Dataset => NativeSequence::Dataset,
        };
        let preview = preview_sequence_in(c, sequence, 1).await?;
        let key = preview.values()[0];
        sequences.push(preview);
        let properties = PropertyPlan::prepare_in(
            c,
            PropertyRequest {
                kind,
                type_code: &command.type_code,
                owner: key,
                actor: actor_key,
                validated: &validated,
                supplied: &command.properties.keys().cloned().collect(),
            },
        )
        .await?;
        let mut allocations = vec![id.clone(), format!("{}:{key}", sequence.name())];
        allocations.extend(properties.allocated_ids());
        let mut scopes = vec![
            query_resource(record_kind(kind)),
            record_resource(record_kind(kind), &id),
        ];
        let references: Vec<_> = super::reference_scopes(validated.values().values()).collect();
        if !references.is_empty() {
            scopes.push(query_resource(RecordKind::Objects));
            scopes.extend(references);
        }
        for (parent_kind, _, parent_id) in &target.touched {
            scopes.push(query_resource(*parent_kind));
            scopes.push(record_resource(*parent_kind, parent_id));
        }
        scopes.sort();
        scopes.dedup();
        let physical = if let CreationKind::PhysicalDataset { storage, .. } = &command.kind {
            Some(
                physical::PlannedPhysical::prepare(
                    c,
                    storage,
                    target.store.ok_or(MutationError::Invalid)?,
                    &code,
                )
                .await?,
            )
        } else {
            None
        };
        let seal = TransactionSeal::capture(c).await?;
        Ok(PlannedCreation {
            command,
            rules: self.rules.clone(),
            actor: actor.into(),
            actor_key,
            id,
            code,
            key,
            type_key: definition.technical_id,
            target,
            physical,
            properties,
            normalized: validated.values().clone(),
            definition_revision: validated.definition_revision().into(),
            metadata,
            sequences: Some(sequences),
            allocations,
            scopes,
            seal,
            applied_revision: None,
            applied: false,
        })
    }
}
impl PlannedCreation {
    pub fn receipt_scope(&self) -> &openmis_domain::authorization::Resource {
        &self.target.scope
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn code(&self) -> &str {
        &self.code
    }
    /// Version-specific relative placement; never an absolute deployment path.
    pub fn physical_location(&self) -> Option<&str> {
        self.physical.as_ref().map(|p| p.location.as_str())
    }
    pub fn kind(&self) -> RecordKind {
        record_kind(self.command.kind.entity_kind())
    }
    pub fn allocated_ids(&self) -> &[String] {
        &self.allocations
    }
    pub fn publication_scopes(&self) -> &[String] {
        &self.scopes
    }
    pub async fn recheck_in(
        &self,
        c: &mut PgConnection,
        access: &AccessDirectory,
    ) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if !self.applied {
            return Err(MutationError::Changed);
        }
        let (context, now) = transaction::context(c, access, &self.actor).await?;
        authorize_change(
            &context,
            record_class(self.command.kind.entity_kind()),
            Change::Create,
            &self.target.scope,
            now,
        )
        .map_err(|_| MutationError::Forbidden)?;
        self.target.recheck(c).await?;
        if self.command.kind.entity_kind() == EntityKind::Dataset {
            self.rules.check_dataset(
                &self.command.type_code,
                self.target.object.is_some(),
                self.target.space.is_some(),
                self.target.collection.is_some(),
            )?;
        }
        let head = locking::visible(c, &context, now, self.kind(), self.id()).await?;
        if head.technical_id != self.key || head.scope != self.target.scope {
            return Err(MutationError::Changed);
        }
        let current = read(c, &head).await?;
        if Some(current.revision()) != self.applied_revision.as_deref() {
            return Err(MutationError::Changed);
        }
        let values = record_properties(&current)?;
        let validated = behaviors::validate_in(
            c,
            access,
            ValidationRequest {
                supplied: None,
                actor: &self.actor,
                now,
                kind: self.command.kind.entity_kind(),
                type_code: &self.command.type_code,
                values,
                previous: Some((self.key, values)),
            },
        )
        .await?;
        if validated.definition_revision() != self.definition_revision
            || comparable(validated.values()) != comparable(&self.normalized)
        {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
}
