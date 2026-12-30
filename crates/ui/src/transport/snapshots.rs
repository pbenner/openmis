use super::*;
impl Client {
    pub async fn list_snapshots(
        &self,
        owner: &dto::EntityRef,
        cursor: Option<&str>,
    ) -> Result<dto::SnapshotPage, UiError> {
        let page: dto::SnapshotPage = self
            .get(
                &[
                    "entities",
                    records::entity_kind(&owner.kind),
                    &owner.id.0,
                    "snapshots",
                ],
                &files::paging(cursor),
            )
            .await?;
        if page.items.iter().any(|snapshot| snapshot.owner != *owner) {
            return Err(UiError::Protocol);
        }
        Ok(page)
    }
    pub async fn get_snapshot(&self, id: &str) -> Result<dto::Snapshot, UiError> {
        let snapshot: dto::Snapshot = self.get(&["snapshots", id], &[]).await?;
        if snapshot.id.0 != id {
            return Err(UiError::Protocol);
        }
        Ok(snapshot)
    }
    pub async fn list_snapshot_entries(
        &self,
        id: &str,
        cursor: Option<&str>,
    ) -> Result<dto::SnapshotEntryPage, UiError> {
        self.get(&["snapshots", id, "entries"], &files::paging(cursor))
            .await
    }
    pub async fn create_snapshot(
        &self,
        owner: &dto::EntityRef,
        key: &str,
        revision: &str,
        input: &dto::CreateSnapshotRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request(
            "POST",
            &[
                "entities",
                records::entity_kind(&owner.kind),
                &owner.id.0,
                "snapshots",
            ],
            key,
            Some(revision),
            input,
        )
        .await
    }
    pub async fn delete_snapshot(
        &self,
        id: &str,
        key: &str,
        revision: &str,
    ) -> Result<dto::Operation, UiError> {
        self.management_body("DELETE", &["snapshots", id], key, Some(revision), None)
            .await
    }
}
