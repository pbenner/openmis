//! Read-only definition presentation and opaque, principal-bound paging.
mod representation;
use super::records::{Page, PageRequest, cursor_error, page_info};
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    definitions::{DefinitionCursor, DefinitionQuery, DefinitionReader},
    records::{ReadError, ReadSettings},
};
use openmis_contracts::Wire;
use openmis_coordination::{control::ControlStore, publication::Publication};
use serde_json::json;
use sqlx::PgPool;
pub struct DefinitionServices {
    reader: DefinitionReader<Publication>,
    control: ControlStore,
}
impl DefinitionServices {
    pub fn new(
        pool: PgPool,
        access: AccessDirectory,
        publication: Publication,
        control: ControlStore,
        settings: ReadSettings,
    ) -> Result<Self, ReadError> {
        Ok(Self {
            reader: DefinitionReader::new(pool, access, publication, settings)?,
            control,
        })
    }
    pub async fn detail<T: Wire>(
        &self,
        actor: &str,
        now: i64,
        query: DefinitionQuery,
        code: &str,
    ) -> Result<Page<T>, ReadError> {
        let view = self.reader.detail(actor, now, query, code).await?;
        let revision = view.item.revision().to_owned();
        let value = representation::definition(&view.item, view.show_internal)
            .map_err(|_| ReadError::Unavailable)?;
        let value = T::from_json(&value.to_string()).map_err(|_| ReadError::Unavailable)?;
        Ok(Page { value, revision })
    }
    pub async fn list<T: Wire>(
        &self,
        actor: &str,
        now: i64,
        query: DefinitionQuery,
        page: PageRequest,
    ) -> Result<Page<T>, ReadError> {
        let identity = json!({"route":"definitions","catalog":query,"limit":page.limit});
        let after: Option<DefinitionCursor> = if let Some(token) = page.cursor {
            Some(
                serde_json::from_value(
                    self.control
                        .resolve_read_cursor(actor, &identity, &token)
                        .await
                        .map_err(cursor_error)?,
                )
                .map_err(|_| ReadError::Unavailable)?,
            )
        } else {
            None
        };
        let data = self
            .reader
            .list(actor, now, query, after, page.limit)
            .await?;
        let next = if let Some(cursor) = data.next {
            Some(
                self.control
                    .save_read_cursor(
                        actor,
                        &identity,
                        &serde_json::to_value(cursor).map_err(|_| ReadError::Unavailable)?,
                    )
                    .await
                    .map_err(cursor_error)?,
            )
        } else {
            None
        };
        let items = data
            .items
            .iter()
            .map(|d| representation::definition(d, data.show_internal))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| ReadError::Unavailable)?;
        let value = T::from_json(&json!({"items":items,"page":page_info(next)}).to_string())
            .map_err(|_| ReadError::Unavailable)?;
        Ok(Page {
            value,
            revision: data.revision,
        })
    }
}
