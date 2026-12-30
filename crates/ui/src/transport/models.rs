use super::*;
impl Client {
    pub async fn list_models(&self, cursor: Option<&str>) -> Result<dto::ModelPage, UiError> {
        let mut query = vec![("limit", "25")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        self.get(&["models"], &query).await
    }
    pub async fn get_model(&self, id: &str) -> Result<dto::InstalledModel, UiError> {
        self.get(&["models", id], &[]).await
    }
    pub async fn export_model_bundle(&self, id: &str) -> Result<dto::ModelBundle, UiError> {
        self.get(&["models", id, "bundle"], &[]).await
    }
    pub async fn list_model_applications(
        &self,
        model: Option<&str>,
        cursor: Option<&str>,
    ) -> Result<dto::ModelApplicationPage, UiError> {
        let mut query = vec![("limit", "25")];
        if let Some(model) = model {
            query.push(("model_id", model));
        }
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        self.get(&["model-applications"], &query).await
    }
    pub async fn get_model_preview(&self, id: &str) -> Result<dto::ModelPreview, UiError> {
        self.get(&["model-previews", id], &[]).await
    }
    pub async fn preview_model(
        &self,
        key: &str,
        input: &dto::PreviewModelRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("POST", &["model-previews"], key, None, input)
            .await
    }
    pub async fn apply_model_preview(
        &self,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::ApplyModelPreviewRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request(
            "POST",
            &["model-previews", id, "apply"],
            key,
            Some(revision),
            input,
        )
        .await
    }
}
