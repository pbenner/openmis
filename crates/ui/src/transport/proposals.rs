use super::*;
impl Client {
    pub async fn list_schema_proposals(
        &self,
        cursor: Option<&str>,
    ) -> Result<dto::SchemaProposalPage, UiError> {
        // Pages contain complete candidates; keep the browser's working set bounded.
        let mut query = vec![("limit", "1")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        self.get(&["schema-proposals"], &query).await
    }
    pub async fn get_schema_proposal(
        &self,
        id: &str,
        revision: Option<&str>,
    ) -> Result<dto::SchemaProposal, UiError> {
        let query = revision.map(|r| vec![("revision", r)]).unwrap_or_default();
        self.get(&["schema-proposals", id], &query).await
    }
    pub async fn export_schema_review_package(
        &self,
        id: &str,
    ) -> Result<dto::SchemaReviewPackage, UiError> {
        self.get(&["schema-proposals", id, "review-package"], &[])
            .await
    }
    pub async fn create_schema_proposal(
        &self,
        key: &str,
        input: &dto::SchemaProposalDraftRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("POST", &["schema-proposals"], key, None, input)
            .await
    }
    pub async fn update_schema_proposal(
        &self,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::SchemaProposalDraftRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request(
            "PATCH",
            &["schema-proposals", id],
            key,
            Some(revision),
            input,
        )
        .await
    }
    pub async fn check_schema_proposal_review(
        &self,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::CheckSchemaReviewRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request(
            "POST",
            &["schema-proposals", id, "review-checks"],
            key,
            Some(revision),
            input,
        )
        .await
    }
}
