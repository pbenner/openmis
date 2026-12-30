//! Search is read-only despite using POST for its typed expression body.
use super::*;
impl Client {
    pub async fn search_entities(
        &self,
        query: &dto::SearchRequest,
    ) -> Result<dto::EntityPage, UiError> {
        self.post(&["search"], query, BTreeMap::new()).await
    }
}
