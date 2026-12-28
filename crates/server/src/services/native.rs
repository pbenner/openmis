//! Release-pinned worker assembly. Deployment supplies verified participant
//! identities and native settings; request data cannot select databases or paths.
mod dispatch;
mod mutation;
mod plan;
mod verification;
pub(crate) mod visibility;
use super::{commands, representation};
pub use dispatch::NativeDispatcher;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    mutations::{MutationError, NativeMutationRules},
    records::{ReadBarrier, ReadError, ReadSettings, RecordReader},
    storage::AuxiliaryIdentity,
};
use openmis_coordination::{coordinator::CoordinatorError, publication::Publication};
use sqlx::PgPool;

#[derive(Clone)]
pub struct MessagesSettings {
    pub resource: String,
    pub identity: AuxiliaryIdentity,
    pub pool: PgPool,
}
#[derive(Clone)]
pub struct NativeSettings {
    pub main_resource: String,
    pub messages: Option<MessagesSettings>,
    pub default_datastore: Option<String>,
    pub rules: NativeMutationRules,
    pub reads: ReadSettings,
}
#[derive(Clone)]
pub struct NativeServices {
    pool: PgPool,
    access: AccessDirectory,
    publication: Publication,
    settings: NativeSettings,
}
impl NativeServices {
    pub fn new(
        pool: PgPool,
        access: AccessDirectory,
        publication: Publication,
        settings: NativeSettings,
    ) -> Result<Self, CoordinatorError> {
        let token = |s: &str| !s.is_empty() && s.len() <= 128 && !s.contains('\0');
        if !token(&settings.main_resource)
            || settings
                .messages
                .as_ref()
                .is_some_and(|s| !token(&s.resource) || s.resource == settings.main_resource)
            || settings
                .default_datastore
                .as_ref()
                .is_some_and(|s| !token(s))
        {
            return Err(CoordinatorError::Invalid);
        }
        let result = Self {
            pool,
            access,
            publication,
            settings,
        };
        result.reader(result.publication.clone())?;
        Ok(result)
    }
    fn reader<B: ReadBarrier>(&self, barrier: B) -> Result<RecordReader<B>, CoordinatorError> {
        RecordReader::new(
            self.pool.clone(),
            self.access.clone(),
            barrier,
            self.settings.reads,
        )
        .map_err(read_failure)
    }
}
fn failure(error: MutationError) -> CoordinatorError {
    match error {
        MutationError::Invalid => CoordinatorError::Business("invalid_request".into()),
        MutationError::NotFound => CoordinatorError::Business("not_found".into()),
        MutationError::Forbidden => CoordinatorError::Business("forbidden".into()),
        MutationError::Protected => CoordinatorError::Business("protected".into()),
        MutationError::Unsupported => {
            CoordinatorError::Business("unsupported_native_behavior".into())
        }
        MutationError::Busy => CoordinatorError::Busy,
        MutationError::Precondition | MutationError::Changed => CoordinatorError::Precondition,
        MutationError::Conflict => CoordinatorError::Conflict,
        MutationError::Unavailable => CoordinatorError::Unavailable,
    }
}
fn read_failure(error: ReadError) -> CoordinatorError {
    match error {
        ReadError::NotFound => CoordinatorError::Business("not_found".into()),
        ReadError::Invalid => CoordinatorError::Invalid,
        ReadError::Capacity => CoordinatorError::Busy,
        ReadError::StaleCursor => CoordinatorError::Precondition,
        ReadError::Unavailable => CoordinatorError::Unavailable,
    }
}
