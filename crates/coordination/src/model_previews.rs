//! Immutable impact reports, atomically stored with their operation receipts.
use crate::{control::ControlStore, management::ManagementError};
use openmis_domain::metadata::preview_record::{
    ApprovedSource, ManagedScope, ModelPreview, PreviewInput,
};
use serde_json::Value;
use sqlx::PgConnection;
fn unavailable(_: sqlx::Error) -> ManagementError {
    ManagementError::Unavailable
}
pub(crate) async fn scope(
    connection: &mut PgConnection,
    package: &str,
    generation: &str,
) -> Result<ManagedScope, ManagementError> {
    let row:Option<(String,Value)>=sqlx::query_as("SELECT revision,definitions FROM openmis_control.model_scope WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND package_id=$1 AND generation=$2")
        .bind(package).bind(generation).fetch_optional(connection).await.map_err(unavailable)?;
    match row {
        None => Ok(ManagedScope::default()),
        Some((revision, definitions)) => Ok(ManagedScope {
            revision: Some(revision),
            definitions: serde_json::from_value(definitions)
                .map_err(|_| ManagementError::Unavailable)?,
        }),
    }
}
pub(crate) async fn apply_in(
    connection: &mut PgConnection,
    input: PreviewInput,
) -> Result<ModelPreview, ManagementError> {
    if input.actor.is_empty()
        || input.actor.len() > 512
        || input.package_id.is_empty()
        || input.package_id.len() > 512
        || input.generation.is_empty()
        || input.generation.len() > 512
        || input.desired.len() > 65_536
        || input.assessment.changes.len() > 65_536
    {
        return Err(ManagementError::Invalid);
    }
    let now: i64 =
        sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp())*1000000)::bigint")
            .fetch_one(&mut *connection)
            .await
            .map_err(unavailable)?;
    let lifetime = input
        .expires_at_unix_micros
        .checked_sub(input.created_at_unix_micros)
        .ok_or(ManagementError::Invalid)?;
    if !(1..=3_600_000_000).contains(&lifetime)
        || input.created_at_unix_micros > now
        || input.expires_at_unix_micros <= now
    {
        return Err(ManagementError::Precondition);
    }
    if scope(connection, &input.package_id, &input.generation).await? != input.scope {
        return Err(ManagementError::Precondition);
    }
    match &input.source {
        ApprovedSource::CatalogRelease { schema_release_id } => {
            if schema_release_id != &input.bundle_revision
                || input.proposal_resource_revision.is_some()
            {
                return Err(ManagementError::Invalid);
            }
            let metadata:Value=sqlx::query_scalar("SELECT metadata FROM openmis_control.catalog_release WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1").bind(schema_release_id).fetch_optional(&mut *connection).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
            let release: openmis_domain::catalog::CatalogRelease =
                serde_json::from_value(metadata).map_err(|_| ManagementError::Unavailable)?;
            if let Some(origin) = release.reviewed_origin() {
                let number = crate::proposals::revision_number(
                    &origin.proposal_id,
                    &origin.proposal_resource_revision,
                )?;
                let record:Value=sqlx::query_scalar("SELECT document FROM openmis_control.schema_proposal_revision WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND proposal_id=$1 AND number=$2").bind(&origin.proposal_id).bind(number).fetch_one(&mut *connection).await.map_err(unavailable)?;
                let record =
                    serde_json::from_value(record).map_err(|_| ManagementError::Unavailable)?;
                crate::proposals::validate_facts(
                    &record,
                    openmis_domain::proposal::ProposalState::Approved,
                    &input.review_evidence,
                )?;
            } else if !input.review_evidence.is_empty() {
                return Err(ManagementError::Invalid);
            }
        }
        ApprovedSource::ApprovedProposal {
            proposal_id,
            candidate_revision,
        } => {
            let head:Option<Value>=sqlx::query_scalar("SELECT r.document FROM openmis_control.schema_proposal p JOIN openmis_control.schema_proposal_revision r ON r.installation_id=p.installation_id AND r.proposal_id=p.id AND r.number=p.head WHERE p.installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND p.id=$1 FOR SHARE OF p")
                .bind(proposal_id).fetch_optional(&mut *connection).await.map_err(unavailable)?;
            let p: openmis_domain::proposal::Proposal =
                serde_json::from_value(head.ok_or(ManagementError::NotFound)?)
                    .map_err(|_| ManagementError::Unavailable)?;
            if p.state != openmis_domain::proposal::ProposalState::Approved
                || p.candidate.revision != *candidate_revision
                || input.bundle_revision != *candidate_revision
                || input.proposal_resource_revision.as_ref() != Some(&p.revision)
                || input.review_evidence.is_empty()
            {
                return Err(ManagementError::Precondition);
            }
            crate::proposals::validate_facts(
                &p,
                openmis_domain::proposal::ProposalState::Approved,
                &input.review_evidence,
            )?;
        }
    }
    let id: String = sqlx::query_scalar("SELECT gen_random_uuid()::text")
        .fetch_one(&mut *connection)
        .await
        .map_err(unavailable)?;
    let record = ModelPreview {
        revision: format!("model-preview:{id}:1"),
        id,
        input,
    };
    let document = serde_json::to_value(&record).map_err(|_| ManagementError::Invalid)?;
    if document.to_string().len() > 120 * 1024 * 1024 {
        return Err(ManagementError::Capacity);
    }
    sqlx::query("INSERT INTO openmis_control.model_preview(installation_id,id,document) SELECT id,$1,$2 FROM openmis_control.installation WHERE singleton")
        .bind(&record.id).bind(document).execute(connection).await.map_err(unavailable)?;
    Ok(record)
}
impl ControlStore {
    pub async fn model_scope(
        &self,
        package: &str,
        generation: &str,
    ) -> Result<ManagedScope, ManagementError> {
        let mut connection = self.pool.acquire().await.map_err(unavailable)?;
        scope(&mut connection, package, generation).await
    }
    pub async fn model_preview(&self, id: &str) -> Result<ModelPreview, ManagementError> {
        let value:Value=sqlx::query_scalar("SELECT document FROM openmis_control.model_preview WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1")
            .bind(id).fetch_optional(&self.pool).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
        serde_json::from_value(value).map_err(|_| ManagementError::Unavailable)
    }
}
