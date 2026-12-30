//! Reuses current native access and canonical workspace publication checks.
use super::{Error, ProcessAccess};
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    records::{CanonicalRecord, ReadBarrier, ReadError, ReadSettings, RecordKind, RecordReader},
};
use openmis_coordination::publication::Publication;
use openmis_domain::{
    authorization::{self, Action},
    process::Workspace,
};
use sqlx::PgPool;

pub struct NativeProcessAccess {
    reader: RecordReader<Publication>,
    access: AccessDirectory,
    publication: Publication,
}
impl NativeProcessAccess {
    pub fn new(
        pool: PgPool,
        access: AccessDirectory,
        publication: Publication,
        settings: ReadSettings,
    ) -> Result<Self, Error> {
        Ok(Self {
            reader: RecordReader::new(pool, access.clone(), publication.clone(), settings)
                .map_err(read_error)?,
            access,
            publication,
        })
    }
}
fn read_error(error: ReadError) -> Error {
    match error {
        ReadError::NotFound => Error::NotFound,
        ReadError::Invalid => Error::Invalid,
        ReadError::Capacity => Error::Capacity,
        _ => Error::Unavailable,
    }
}
impl ProcessAccess for NativeProcessAccess {
    async fn authorize(
        &self,
        actor: &str,
        workspace: &Workspace,
        action: Action,
        now: i64,
    ) -> Result<(), Error> {
        let kind = match workspace.kind.as_str() {
            "spaces" => RecordKind::Spaces,
            "projects" => RecordKind::Projects,
            _ => return Err(Error::Invalid),
        };
        let actual = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Error::Unavailable)?
            .as_secs();
        let now = now.max(i64::try_from(actual).map_err(|_| Error::Unavailable)?);
        // Cover both workspace resolution and the fresh permission decision, so
        // a concurrent workspace move cannot combine two different placements.
        let permit = self
            .publication
            .enter(vec![
                "native:access".into(),
                "records:spaces".into(),
                "records:projects".into(),
            ])
            .await
            .map_err(read_error)?;
        let record = self
            .reader
            .detail(actor, now, kind, &workspace.id)
            .await
            .map_err(read_error)?;
        let resource = match record {
            CanonicalRecord::Space(r) => r.scope,
            CanonicalRecord::Project(r) => r.scope,
            _ => return Err(Error::Invalid),
        };
        let context = self
            .access
            .current(actor)
            .await
            .map_err(|_| Error::Unavailable)?
            .ok_or(Error::NotFound)?;
        authorization::authorize(&context, action, &resource, now).map_err(|_| Error::Forbidden)?;
        self.publication.finish(permit).await.map_err(read_error)
    }
}
