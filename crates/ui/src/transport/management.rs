//! Management forms use the public contract and retain the same request key on retry.
use super::*;
impl Client {
    pub async fn get_compatibility(&self) -> Result<dto::CompatibilityReport, UiError> {
        self.get(&["compatibility"], &[]).await
    }
    pub async fn get_handover(&self, id: &str) -> Result<dto::Handover, UiError> {
        self.get(&["handovers", id], &[]).await
    }
    pub async fn create_compatibility_assessment(
        &self,
        key: &str,
        input: &dto::CompatibilityAssessmentRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("POST", &["compatibility", "assessments"], key, None, input)
            .await
    }
    pub async fn create_handover(
        &self,
        key: &str,
        input: &dto::CreateHandoverRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("POST", &["handovers"], key, None, input)
            .await
    }
    pub async fn update_handover(
        &self,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::UpdateHandoverRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("PATCH", &["handovers", id], key, Some(revision), input)
            .await
    }
    pub(super) async fn management_request<T: Wire>(
        &self,
        method: &'static str,
        segments: &[&str],
        key: &str,
        revision: Option<&str>,
        input: &T,
    ) -> Result<dto::Operation, UiError> {
        self.management_body(
            method,
            segments,
            key,
            revision,
            Some(input.to_json().map_err(|_| UiError::Protocol)?),
        )
        .await
    }
    pub(super) async fn management_body(
        &self,
        method: &'static str,
        segments: &[&str],
        key: &str,
        revision: Option<&str>,
        body: Option<String>,
    ) -> Result<dto::Operation, UiError> {
        if !(16..=128).contains(&key.len()) {
            return Err(UiError::Protocol);
        }
        let mut headers = BTreeMap::from([("idempotency-key".into(), key.into())]);
        if let Some(revision) = revision {
            headers.insert(
                "if-match".into(),
                StrongEtag::from_revision(revision)
                    .map_err(|_| UiError::Protocol)?
                    .to_string(),
            );
        }
        let response = self.request(method, segments, &[], body, headers).await?;
        if response.status != 202 {
            return Err(UiError::Protocol);
        }
        dto::Operation::from_json(&response.body).map_err(|_| UiError::Protocol)
    }
}
