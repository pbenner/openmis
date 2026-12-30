use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PublishedKind {
    Dataset,
    EntityFile,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishedResource {
    pub kind: PublishedKind,
    pub id: String,
}
impl ControlStore {
    /// Principal-scoped identities from the same atomic publication as the
    /// receipt. The service must additionally check current native visibility.
    /// Staging, a commit decision, or prepared bytes alone expose no identities.
    pub async fn transfer_published_resources(
        &self,
        actor: &str,
        id: &str,
    ) -> Result<Option<Vec<PublishedResource>>, Error> {
        identifier(actor)?;
        identifier(id)?;
        let row=sqlx::query("SELECT t.state,p.resources,o.state AS operation_state FROM openmis_control.transfer t LEFT JOIN openmis_control.transfer_publication p ON p.transfer_id=t.id AND p.operation_id=t.operation_id LEFT JOIN openmis_control.operation o ON o.id=p.operation_id WHERE t.installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND t.principal=$1 AND t.id=$2")
            .bind(actor).bind(id).fetch_optional(&self.pool).await.map_err(fail)?.ok_or(Error::NotFound)?;
        let document: Option<Value> = row.get("resources");
        if row.get::<&str, _>("state") != "committed" {
            return if document.is_none() {
                Ok(None)
            } else {
                Err(Error::Unavailable)
            };
        }
        if row.get::<Option<&str>, _>("operation_state") != Some("completed") {
            return Err(Error::Unavailable);
        }
        let resources: Vec<PublishedResource> =
            serde_json::from_value(document.ok_or(Error::Unavailable)?)
                .map_err(|_| Error::Unavailable)?;
        let mut ids = std::collections::BTreeSet::new();
        if resources.is_empty()
            || resources.len() > 10_000
            || resources
                .iter()
                .any(|r| identifier(&r.id).is_err() || !ids.insert(&r.id))
        {
            return Err(Error::Unavailable);
        }
        Ok(Some(resources))
    }
}
