//! File panels use public resources and observed revisions; storage paths stay private.
use super::*;

#[derive(Debug, Clone)]
pub struct FileListing {
    pub page: dto::EntityFilePage,
    pub revision: String,
}
impl Client {
    pub async fn list_dataset_files(
        &self,
        dataset: &str,
        cursor: Option<&str>,
    ) -> Result<dto::DatasetFilePage, UiError> {
        let page: dto::DatasetFilePage = self
            .get(&["datasets", dataset, "files"], &paging(cursor))
            .await?;
        if page.items.iter().any(|file| file.dataset_id.0 != dataset) {
            return Err(UiError::Protocol);
        }
        Ok(page)
    }
    pub async fn list_entity_files(
        &self,
        owner: &dto::EntityRef,
        parent: Option<&str>,
        trashed: bool,
        cursor: Option<&str>,
    ) -> Result<FileListing, UiError> {
        let mut query = paging(cursor);
        query.push(("state", if trashed { "trashed" } else { "active" }));
        if let Some(parent) = parent {
            query.push(("parent_id", parent));
        }
        let response = self
            .request(
                "GET",
                &[
                    "entities",
                    records::entity_kind(&owner.kind),
                    &owner.id.0,
                    "files",
                ],
                &query,
                None,
                BTreeMap::new(),
            )
            .await?;
        if response.status != 200 {
            return Err(UiError::Protocol);
        }
        let revision = StrongEtag::parse(response.headers.get("etag").ok_or(UiError::Protocol)?)
            .map_err(|_| UiError::Protocol)?
            .revision()
            .to_owned();
        let page = dto::EntityFilePage::from_json(&response.body).map_err(|_| UiError::Protocol)?;
        if page.items.iter().any(|file| file.owner != *owner) {
            return Err(UiError::Protocol);
        }
        Ok(FileListing { page, revision })
    }
    pub async fn get_entity_file(&self, id: &str) -> Result<dto::EntityFile, UiError> {
        let file: dto::EntityFile = self.get(&["entity-files", id], &[]).await?;
        if file.id.0 != id {
            return Err(UiError::Protocol);
        }
        Ok(file)
    }
    pub async fn list_history(
        &self,
        owner: &dto::EntityRef,
        cursor: Option<&str>,
    ) -> Result<dto::HistoryPage, UiError> {
        let page: dto::HistoryPage = self
            .get(
                &[
                    "entities",
                    records::entity_kind(&owner.kind),
                    &owner.id.0,
                    "history",
                ],
                &paging(cursor),
            )
            .await?;
        if page.items.iter().any(|entry| entry.entity != *owner) {
            return Err(UiError::Protocol);
        }
        Ok(page)
    }
    pub async fn create_directory(
        &self,
        key: &str,
        input: &dto::CreateDirectoryRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("POST", &["entity-files", "directories"], key, None, input)
            .await
    }
    pub async fn update_entity_file(
        &self,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::UpdateEntityFileRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("PATCH", &["entity-files", id], key, Some(revision), input)
            .await
    }
    pub async fn move_entity_file(
        &self,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::MoveCopyFileRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request(
            "POST",
            &["entity-files", id, "move"],
            key,
            Some(revision),
            input,
        )
        .await
    }
    pub async fn copy_entity_file(
        &self,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::MoveCopyFileRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request(
            "POST",
            &["entity-files", id, "copy"],
            key,
            Some(revision),
            input,
        )
        .await
    }
    pub async fn restore_entity_file(
        &self,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::RestoreFileRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request(
            "POST",
            &["entity-files", id, "restore"],
            key,
            Some(revision),
            input,
        )
        .await
    }
    pub async fn trash_entity_file(
        &self,
        id: &str,
        key: &str,
        revision: &str,
    ) -> Result<dto::Operation, UiError> {
        self.management_body("DELETE", &["entity-files", id], key, Some(revision), None)
            .await
    }
    pub async fn purge_entity_file(
        &self,
        id: &str,
        key: &str,
        revision: &str,
    ) -> Result<dto::Operation, UiError> {
        self.management_body(
            "DELETE",
            &["entity-files", id, "trash"],
            key,
            Some(revision),
            None,
        )
        .await
    }
}
pub(super) fn paging(cursor: Option<&str>) -> Vec<(&str, &str)> {
    let mut query = vec![("limit", "25")];
    if let Some(cursor) = cursor {
        query.push(("cursor", cursor));
    }
    query
}
