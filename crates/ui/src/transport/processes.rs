use super::*;

impl Client {
    pub async fn list_processes(&self, cursor: Option<&str>) -> Result<dto::ProcessPage, UiError> {
        let mut query = vec![("limit", "25")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        self.get(&["processes"], &query).await
    }
    pub async fn get_process(
        &self,
        id: &str,
        revision: Option<&str>,
    ) -> Result<dto::ProcessDefinition, UiError> {
        match revision {
            Some(revision) => {
                self.get(&["processes", id, "revisions", revision], &[])
                    .await
            }
            None => self.get(&["processes", id], &[]).await,
        }
    }
    pub async fn create_process(
        &self,
        key: &str,
        input: &dto::ProcessDraftRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("POST", &["processes"], key, None, input)
            .await
    }
    pub async fn update_process(
        &self,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::ProcessDraftRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("PATCH", &["processes", id], key, Some(revision), input)
            .await
    }
    pub async fn publish_process(
        &self,
        id: &str,
        key: &str,
        revision: &str,
    ) -> Result<dto::Operation, UiError> {
        self.management_request(
            "POST",
            &["processes", id, "publish"],
            key,
            Some(revision),
            &dto::PublishProcessRequest {
                expected_draft_revision: dto::Revision(revision.into()),
            },
        )
        .await
    }
}
