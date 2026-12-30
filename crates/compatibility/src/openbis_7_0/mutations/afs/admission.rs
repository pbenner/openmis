//! Read-only staging eligibility. These observations allocate no native IDs and
//! acquire no write locks; final publication repeats the locked writer checks.
use super::*;
use openmis_domain::authorization::{AccessContext, Action, authorize_definition};

pub struct UploadOwner {
    owner: Owner,
    context: AccessContext,
    now: i64,
    head: Head,
    heads: Vec<Head>,
}
impl UploadOwner {
    pub async fn read_in(
        c: &mut PgConnection,
        access: &AccessDirectory,
        actor: &str,
        now: i64,
        owner: &Owner,
    ) -> Result<Self, MutationError> {
        owner.validate().map_err(|_| MutationError::Invalid)?;
        let kind = match owner.kind {
            RecordClass::Object => RecordKind::Objects,
            RecordClass::Collection => RecordKind::Collections,
            _ => return Err(MutationError::Invalid),
        };
        let context = access
            .current_in(c, actor)
            .await
            .map_err(|_| MutationError::Unavailable)?
            .ok_or(MutationError::NotFound)?;
        authorize_definition(&context, Action::Read, false, now)
            .map_err(|_| MutationError::NotFound)?;
        let head = locking::visible(c, &context, now, kind, &owner.id).await?;
        catalog::access(c, &head, AfsAccess::Read).await?;
        let mut heads = vec![head.clone()];
        if kind == RecordKind::Objects
            && let Some(id) = catalog::collection(c, head.technical_id).await?
        {
            let collection =
                locking::visible(c, &context, now, RecordKind::Collections, &id).await?;
            catalog::access(c, &collection, AfsAccess::Read).await?;
            heads.push(collection);
        }
        Ok(Self {
            owner: owner.clone(),
            context,
            now,
            head,
            heads,
        })
    }
    pub fn scope(&self) -> &Resource {
        &self.head.scope
    }
    pub fn publication_scopes(&self) -> Vec<String> {
        let mut scopes = vec![
            crate::openbis_7_0::records::ACCESS_RESOURCE.into(),
            crate::openbis_7_0::records::DEFINITION_RESOURCE.into(),
        ];
        for kind in [
            RecordKind::Spaces,
            RecordKind::Projects,
            RecordKind::Collections,
            RecordKind::Objects,
            RecordKind::Datasets,
        ] {
            scopes.push(query_resource(kind));
        }
        for head in &self.heads {
            scopes.push(record_resource(head.kind, &head.id));
        }
        scopes.push(record_resource(RecordKind::Datasets, &self.owner.id));
        scopes
    }
    pub async fn dataset_in(
        &self,
        c: &mut PgConnection,
        rules: &NativeMutationRules,
        type_code: &str,
        datastore: &str,
        store_uuid: &str,
    ) -> Result<(), MutationError> {
        if crate::openbis_7_0::records::query::definition_bytes(c, RecordKind::Datasets, type_code)
            .await
            .map_err(|_| MutationError::Unavailable)?
            > 8_388_608
        {
            return Err(MutationError::Unsupported);
        }
        if self.head.scope.is_internal {
            return Err(MutationError::Protected);
        }
        authorize_change(
            &self.context,
            RecordClass::Dataset,
            Change::Create,
            &self.head.scope,
            self.now,
        )
        .map_err(|_| MutationError::Forbidden)?;
        for head in &self.heads {
            catalog::can_attach(c, head).await?;
        }
        rules.check_dataset(
            type_code,
            self.owner.kind == RecordClass::Object,
            self.head.scope.space_id.is_some(),
            self.heads.iter().any(|h| h.kind == RecordKind::Collections),
        )?;
        let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM data_stores s CROSS JOIN locator_types l JOIN controlled_vocabulary_terms f ON f.code='PROPRIETARY' JOIN controlled_vocabularies v ON v.id=f.covo_id AND v.code='STORAGE_FORMAT' WHERE s.code=$1 AND s.uuid=$2 AND l.code='RELATIVE_LOCATION')")
            .bind(datastore).bind(store_uuid).fetch_one(c).await.map_err(database_error)?;
        if !valid {
            return Err(MutationError::Unsupported);
        }
        Ok(())
    }
}
impl AfsOwnerWriter {
    pub async fn observe_upload_in(
        &self,
        c: &mut PgConnection,
        owner: &UploadOwner,
    ) -> Result<CommittedLocation, MutationError> {
        authorize_change(
            &owner.context,
            owner.owner.kind,
            Change::Update,
            &owner.head.scope,
            owner.now,
        )
        .map_err(|_| MutationError::Forbidden)?;
        catalog::access(c, &owner.head, AfsAccess::Write).await?;
        if let Some(location) =
            catalog::read_existing(c, &owner.head, &owner.heads, &self.bindings).await?
        {
            return Ok(location);
        }
        for head in &owner.heads {
            catalog::can_attach(c, head).await?;
        }
        let object = (owner.owner.kind == RecordClass::Object).then_some(owner.head.technical_id);
        let collection = owner
            .heads
            .iter()
            .find(|h| h.kind == RecordKind::Collections)
            .map(|h| h.technical_id);
        self.rules.check_dataset(
            "FILES",
            object.is_some(),
            owner.head.scope.space_id.is_some(),
            collection.is_some(),
        )?;
        let registration =
            catalog::Registration::prepare(c, &owner.owner.id, object, collection, &self.incoming)
                .await?;
        self.bindings
            .resolve(NativeLocation {
                store_code: &self.incoming.store_code,
                store_uuid: &self.incoming.store_uuid,
                share: &self.incoming.share,
                dataset: &owner.owner.id,
                location: &registration.location,
            })
            .map_err(|_| MutationError::Unsupported)
    }
}
