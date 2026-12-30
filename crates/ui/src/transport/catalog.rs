use super::*;

impl Client {
    pub async fn list_schema_catalog(
        &self,
        cursor: Option<&str>,
    ) -> Result<dto::SchemaCatalogPage, UiError> {
        let mut query = vec![("limit", "25")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        self.get(&["schema-catalog"], &query).await
    }

    pub async fn get_schema_release(&self, id: &str) -> Result<dto::SchemaCatalogRelease, UiError> {
        self.get(&["schema-catalog", id], &[]).await
    }
}
