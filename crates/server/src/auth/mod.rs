//! Authentication provider boundaries. Verified external identity and native
//! authorization are separate; credentials never become research operation payloads.
pub mod providers;
pub mod sessions;
pub mod settings;

use openmis_compatibility::openbis_7_0::access::{AccessDirectory, AccessError};

pub enum Directory {
    Native(AccessDirectory),
    Standalone(sqlx::PgPool),
}
impl Directory {
    async fn current(
        &self,
        id: &str,
    ) -> Result<Option<openmis_domain::authorization::AccessContext>, AccessError> {
        match self {
            Self::Native(d) => d.current(id).await,
            Self::Standalone(pool) => openmis_compatibility::standalone::access::current(pool, id)
                .await
                .map_err(|_| AccessError::Unavailable),
        }
    }
}
