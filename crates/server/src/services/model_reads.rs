//! Offline catalog inspection and published application history. Source approval
//! is reverified by activation services; browsing never activates definitions.
mod representation;
use super::records::{PageRequest, cursor_error, page_info};
use crate::review::authority::ReviewMode;
use openmis_compatibility::openbis_7_0::{access::AccessDirectory, records::ReadError};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::ControlStore,
    management::ManagementError,
    model_reads::{ModelReadQuery, ModelReadRow},
};
use openmis_domain::authorization::{self, Action};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{future::Future, sync::Arc, time::Duration};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

#[derive(Clone)]
pub struct ModelReadSettings {
    pub deadline: Duration,
    pub max_concurrent: usize,
    pub max_response_bytes: usize,
}
pub struct ModelReadServices {
    control: ControlStore,
    access: AccessDirectory,
    mode: ReviewMode,
    settings: ModelReadSettings,
    budget: Arc<Semaphore>,
}
pub struct ModelView<T> {
    pub value: T,
    pub revision: String,
    /// Validated once on a bounded blocking worker, reused by HTTP transport.
    pub json: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    revision: String,
    after: String,
}
fn control(e: ManagementError) -> ReadError {
    match e {
        ManagementError::Invalid => ReadError::Invalid,
        ManagementError::NotFound => ReadError::NotFound,
        ManagementError::Capacity => ReadError::Capacity,
        _ => ReadError::Unavailable,
    }
}
impl ModelReadServices {
    pub fn new(
        control: ControlStore,
        access: AccessDirectory,
        mode: ReviewMode,
        settings: ModelReadSettings,
    ) -> Result<Self, ReadError> {
        if settings.deadline.is_zero()
            || settings.deadline > Duration::from_secs(60)
            || !(1..=16).contains(&settings.max_concurrent)
            || !(1024..=64 * 1024 * 1024).contains(&settings.max_response_bytes)
        {
            return Err(ReadError::Invalid);
        }
        Ok(Self {
            control,
            access,
            mode,
            budget: Arc::new(Semaphore::new(settings.max_concurrent)),
            settings,
        })
    }
    pub async fn authorize(&self, actor: &str, administration: bool) -> Result<(), ReadError> {
        let allowed = self
            .control
            .authorize_management(|| async {
                let Some(context) = self
                    .access
                    .current(actor)
                    .await
                    .map_err(|_| ManagementError::Unavailable)?
                else {
                    return Ok(false);
                };
                let now = chrono::Utc::now().timestamp();
                Ok(if administration {
                    authorization::instance_administrator(&context, now)
                } else {
                    authorization::authorize_definition(&context, Action::Read, false, now).is_ok()
                })
            })
            .await
            .map_err(control)?;
        if allowed {
            Ok(())
        } else {
            Err(ReadError::NotFound)
        }
    }
    async fn run<T, F, Fut>(&self, actor: &str, work: F) -> Result<ModelView<T>, ReadError>
    where
        T: Wire + Send + 'static,
        F: FnOnce(String, Arc<OwnedSemaphorePermit>) -> Fut,
        Fut: Future<Output = Result<(T, String), ReadError>>,
    {
        let slot = Arc::new(
            self.budget
                .clone()
                .try_acquire_owned()
                .map_err(|_| ReadError::Capacity)?,
        );
        tokio::time::timeout(self.settings.deadline, async {
            self.authorize(actor, false).await?;
            let before = self.control.model_read_revision().await.map_err(control)?;
            let (value, revision) = work(before.clone(), slot.clone()).await?;
            let bound = self.settings.max_response_bytes;
            let cpu_slot = slot.clone();
            let view = tokio::task::spawn_blocking(move || {
                let _slot = cpu_slot;
                let encoded = serde_json::to_string(&value).map_err(|_| ReadError::Unavailable)?;
                if encoded.len() > bound {
                    return Err(ReadError::Capacity);
                };
                openmis_contracts::validate(
                    T::SCHEMA,
                    &serde_json::from_str(&encoded).map_err(|_| ReadError::Unavailable)?,
                )
                .map_err(|_| ReadError::Unavailable)?;
                Ok(ModelView {
                    value,
                    revision,
                    json: encoded,
                })
            })
            .await
            .map_err(|_| ReadError::Unavailable)??;
            self.authorize(actor, false).await?;
            if self.control.model_read_revision().await.map_err(control)? != before {
                return Err(ReadError::Unavailable);
            };
            Ok(view)
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    async fn page(
        &self,
        actor: &str,
        query: ModelReadQuery,
        page: PageRequest,
        revision: &str,
    ) -> Result<(Vec<ModelReadRow>, dto::PageInfo), ReadError> {
        if !(1..=200).contains(&page.limit) {
            return Err(ReadError::Invalid);
        };
        let identity = json!({"route":"model_metadata","query":query,"limit":page.limit,"fixtures":self.mode==ReviewMode::Fixture});
        let after = match page.cursor {
            None => None,
            Some(token) => {
                let c: Checkpoint = serde_json::from_value(
                    self.control
                        .resolve_read_cursor(actor, &identity, &token)
                        .await
                        .map_err(cursor_error)?,
                )
                .map_err(|_| ReadError::Unavailable)?;
                if c.revision != revision {
                    return Err(ReadError::StaleCursor);
                };
                Some(c.after)
            }
        };
        let mut rows = self
            .control
            .model_read_rows(
                &query,
                after.as_deref(),
                None,
                (page.limit + 1) as u16,
                self.mode == ReviewMode::Fixture,
                self.settings.max_response_bytes,
            )
            .await
            .map_err(control)?;
        let next = if rows.len() > page.limit as usize {
            rows.pop();
            let checkpoint = Checkpoint {
                revision: revision.into(),
                after: rows.last().ok_or(ReadError::Unavailable)?.key.clone(),
            };
            Some(
                self.control
                    .save_read_cursor(
                        actor,
                        &identity,
                        &serde_json::to_value(checkpoint).map_err(|_| ReadError::Unavailable)?,
                    )
                    .await
                    .map_err(cursor_error)?,
            )
        } else {
            None
        };
        Ok((rows, page_info(next)))
    }
    async fn row(&self, query: ModelReadQuery, id: &str) -> Result<ModelReadRow, ReadError> {
        self.control
            .model_read_rows(
                &query,
                None,
                Some(id),
                1,
                self.mode == ReviewMode::Fixture,
                self.settings.max_response_bytes,
            )
            .await
            .map_err(control)?
            .pop()
            .ok_or(ReadError::NotFound)
    }
    async fn document(
        &self,
        row: &ModelReadRow,
        slot: Arc<OwnedSemaphorePermit>,
    ) -> Result<dto::ModelBundle, ReadError> {
        let document = self
            .control
            .catalog_document_bounded(row.release.id(), self.settings.max_response_bytes)
            .await
            .map_err(|e| match e {
                openmis_domain::catalog::CatalogError::Budget => ReadError::Capacity,
                _ => ReadError::Unavailable,
            })?
            .ok_or(ReadError::Unavailable)?;
        if document.len() > self.settings.max_response_bytes {
            return Err(ReadError::Capacity);
        };
        let release = row.release.clone();
        tokio::task::spawn_blocking(move || {
            let _slot = slot;
            if format!("{:x}", Sha256::digest(document.as_bytes())) != release.content_digest() {
                return Err(ReadError::Unavailable);
            };
            let value =
                dto::ModelBundle::from_json(&document).map_err(|_| ReadError::Unavailable)?;
            if value.0.package.id.0 != release.package_id()
                || value.0.package.generation != release.generation()
                || value.0.package.version != release.version()
            {
                return Err(ReadError::Unavailable);
            };
            Ok(value)
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    pub async fn catalog(
        &self,
        actor: &str,
        page: PageRequest,
    ) -> Result<ModelView<dto::SchemaCatalogPage>, ReadError> {
        self.run(actor, |revision, _| async move {
            let (rows, page) = self
                .page(actor, ModelReadQuery::Catalog, page, &revision)
                .await?;
            Ok((
                dto::SchemaCatalogPage {
                    items: rows.iter().map(representation::entry).collect(),
                    page,
                },
                revision,
            ))
        })
        .await
    }
    pub async fn models(
        &self,
        actor: &str,
        page: PageRequest,
    ) -> Result<ModelView<dto::ModelPage>, ReadError> {
        self.run(actor, |revision, _| async move {
            let (rows, page) = self
                .page(actor, ModelReadQuery::Models, page, &revision)
                .await?;
            Ok((
                dto::ModelPage {
                    items: rows
                        .iter()
                        .map(representation::installed)
                        .collect::<Result<_, _>>()?,
                    page,
                },
                revision,
            ))
        })
        .await
    }
    pub async fn applications(
        &self,
        actor: &str,
        model: Option<&str>,
        page: PageRequest,
    ) -> Result<ModelView<dto::ModelApplicationPage>, ReadError> {
        self.run(actor, |revision, _| async move {
            let (rows, page) = self
                .page(
                    actor,
                    ModelReadQuery::Applications {
                        model_id: model.map(str::to_owned),
                    },
                    page,
                    &revision,
                )
                .await?;
            Ok((
                dto::ModelApplicationPage {
                    items: rows
                        .iter()
                        .map(representation::application)
                        .collect::<Result<_, _>>()?,
                    page,
                },
                revision,
            ))
        })
        .await
    }
    pub async fn model(
        &self,
        actor: &str,
        id: &str,
    ) -> Result<ModelView<dto::InstalledModel>, ReadError> {
        self.run(actor, |revision, _| async move {
            Ok((
                representation::installed(&self.row(ModelReadQuery::Models, id).await?)?,
                revision,
            ))
        })
        .await
    }
    pub async fn release(
        &self,
        actor: &str,
        id: &str,
    ) -> Result<ModelView<dto::SchemaCatalogRelease>, ReadError> {
        self.run(actor, |revision, slot| async move {
            let row = self.row(ModelReadQuery::Catalog, id).await?;
            let bundle = self.document(&row, slot).await?;
            Ok((
                dto::SchemaCatalogRelease {
                    entry: representation::entry(&row),
                    bundle,
                },
                revision,
            ))
        })
        .await
    }
    pub async fn bundle(
        &self,
        actor: &str,
        id: &str,
    ) -> Result<ModelView<dto::ModelBundle>, ReadError> {
        self.run(actor, |revision, slot| async move {
            let row = self.row(ModelReadQuery::Models, id).await?;
            Ok((self.document(&row, slot).await?, revision))
        })
        .await
    }
}
