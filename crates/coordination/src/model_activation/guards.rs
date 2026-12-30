use super::*;
use openmis_domain::proposal::{self, ProposalState};

async fn now(c: &mut PgConnection) -> Result<i64, ManagementError> {
    sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp())*1000000)::bigint")
        .fetch_one(c)
        .await
        .map_err(unavailable)
}
pub(super) async fn preview(
    c: &mut PgConnection,
    op: &OperationRecord,
    intent: &ActivationIntent,
    p: &ModelPreview,
) -> Result<(), ManagementError> {
    let input = &p.input;
    let request: Value = serde_json::from_str(
        op.request_body
            .as_deref()
            .ok_or(ManagementError::Precondition)?,
    )
    .map_err(|_| ManagementError::Unavailable)?;
    if p.id != intent.preview_id
        || p.revision != intent.preview_revision
        || op.principal != input.actor
        || op.target != p.id
        || input.expires_at_unix_micros <= now(c).await?
        || !input.assessment.can_apply()
        || request["payload"]["expected_model_revision"] != input.assessment.native_revision
        || request["payload"]["bundle_revision"] != input.bundle_revision
        || request["preconditions"][&p.id] != p.revision
        || request["preconditions"]
            .as_object()
            .is_none_or(|m| m.len() != 1)
        || request["payload"].as_object().is_none_or(|m| m.len() != 2)
        || !op.targets.contains(&"native:definitions".into())
        || [
            "native:definitions",
            "records:objects",
            "records:collections",
            "records:datasets",
            "models:catalog",
            "models:applications",
        ]
        .iter()
        .any(|s| !op.publication_scopes.iter().any(|v| v == s))
        || crate::model_previews::scope(c, &input.package_id, &input.generation).await?
            != input.scope
        || intent.catalog_release.package_id() != input.package_id
        || intent.catalog_release.generation() != input.generation
    {
        return Err(ManagementError::Precondition);
    }
    Ok(())
}
async fn proposal(
    c: &mut PgConnection,
    id: &str,
    revision: Option<&str>,
) -> Result<Proposal, ManagementError> {
    let number = revision
        .map(|v| crate::proposals::revision_number(id, v))
        .transpose()?;
    let row:Value=sqlx::query_scalar("SELECT r.document FROM openmis_control.schema_proposal p JOIN openmis_control.schema_proposal_revision r ON r.installation_id=p.installation_id AND r.proposal_id=p.id AND r.number=coalesce($2,p.head) WHERE p.installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND p.id=$1 FOR SHARE OF p")
        .bind(id).bind(number).fetch_optional(c).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
    serde_json::from_value(row).map_err(|_| ManagementError::Unavailable)
}
pub(super) async fn source(
    c: &mut PgConnection,
    intent: &ActivationIntent,
    p: &ModelPreview,
) -> Result<Option<Proposal>, ManagementError> {
    let release = &intent.catalog_release;
    let record = match &p.input.source {
        ApprovedSource::CatalogRelease { schema_release_id } => {
            if schema_release_id != release.id()
                || p.input.bundle_revision != *schema_release_id
                || p.input.proposal_resource_revision.is_some()
            {
                return Err(ManagementError::Precondition);
            }
            let metadata:Value=sqlx::query_scalar("SELECT metadata FROM openmis_control.catalog_release WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1").bind(schema_release_id).fetch_optional(&mut *c).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
            if serde_json::from_value::<CatalogRelease>(metadata)
                .map_err(|_| ManagementError::Unavailable)?
                != *release
            {
                return Err(ManagementError::Precondition);
            }
            match release.reviewed_origin() {
                None => return Ok(None),
                Some(origin) => {
                    proposal(
                        c,
                        &origin.proposal_id,
                        Some(&origin.proposal_resource_revision),
                    )
                    .await?
                }
            }
        }
        ApprovedSource::ApprovedProposal {
            proposal_id,
            candidate_revision,
        } => {
            let record = proposal(c, proposal_id, None).await?;
            if record.candidate.revision != *candidate_revision
                || p.input.bundle_revision != *candidate_revision
                || p.input.proposal_resource_revision.as_ref() != Some(&record.revision)
            {
                return Err(ManagementError::Precondition);
            }
            record
        }
    };
    if record.state != ProposalState::Approved {
        return Err(ManagementError::Precondition);
    }
    let (bases, affected) = crate::proposals::sources(c, &record.draft).await?;
    if proposal::derive_lineage(&bases, &affected, Some(&record.lineage))
        .map_err(|_| ManagementError::Invalid)?
        != record.lineage
    {
        return Err(ManagementError::Precondition);
    }
    let rows:Vec<(Value,Value)>=sqlx::query_as("SELECT r.metadata,m.snapshot FROM openmis_control.catalog_release r JOIN openmis_control.catalog_manifest m ON m.installation_id=r.installation_id AND m.revision=r.manifest_revision WHERE r.installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND r.id=ANY($1) ORDER BY r.id")
        .bind(&record.lineage.release_ids).fetch_all(&mut *c).await.map_err(unavailable)?;
    let mut sources = Vec::new();
    let mut fixture = false;
    for (metadata, manifest) in rows {
        let r: CatalogRelease =
            serde_json::from_value(metadata).map_err(|_| ManagementError::Unavailable)?;
        fixture |= match r.reviewed_origin() {
            Some(origin) => origin.fixture_only,
            None => manifest["fixture_only"]
                .as_bool()
                .ok_or(ManagementError::Unavailable)?,
        };
        sources.push(r);
    }
    let expected = CatalogRelease::reviewed(&record, &sources, fixture, |b| {
        format!("{:x}", Sha256::digest(b))
    })
    .map_err(|_| ManagementError::Precondition)?;
    if expected != *release {
        return Err(ManagementError::Precondition);
    }
    Ok(Some(record))
}
pub(super) async fn artifact(
    c: &mut PgConnection,
    intent: &ActivationIntent,
    document: Option<&str>,
) -> Result<(), ManagementError> {
    let release = &intent.catalog_release;
    if release.reviewed_origin().is_some() {
        let document = document.ok_or(ManagementError::Invalid)?;
        if format!("{:x}", Sha256::digest(document.as_bytes())) != release.content_digest() {
            return Err(ManagementError::Invalid);
        }
    } else if document.is_some() {
        return Err(ManagementError::Invalid);
    }
    let stored:Option<(Value,String)>=sqlx::query_as("SELECT metadata,document FROM openmis_control.catalog_release WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1").bind(release.id()).fetch_optional(&mut *c).await.map_err(unavailable)?;
    if let Some((metadata, stored_document)) = stored {
        let r: CatalogRelease =
            serde_json::from_value(metadata).map_err(|_| ManagementError::Unavailable)?;
        if r != *release && !r.same_reviewed_content(release)
            || document.is_some_and(|s| s != stored_document)
        {
            return Err(ManagementError::Conflict);
        }
    } else if release.reviewed_origin().is_none() {
        return Err(ManagementError::NotFound);
    } else {
        let manifest:Option<Value>=sqlx::query_scalar("SELECT snapshot FROM openmis_control.catalog_manifest WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND revision=$1").bind(release.policy_revision()).fetch_optional(c).await.map_err(unavailable)?;
        if manifest.is_some() && manifest != release.reviewed_manifest() {
            return Err(ManagementError::Conflict);
        }
    }
    Ok(())
}
pub(super) async fn result(
    c: &mut PgConnection,
    op: &OperationRecord,
    p: &ModelPreview,
    r: &ActivationResult,
    source: Option<&Proposal>,
) -> Result<(), ManagementError> {
    let now = now(c).await?;
    if let Some(source) = source {
        crate::proposals::validate_facts(source, ProposalState::Approved, &r.review_evidence)?;
        let until = r
            .evidence_valid_until
            .ok_or(ManagementError::Precondition)?;
        if until <= now
            || r.review_evidence.iter().any(|f| {
                f.verified_at_unix_micros
                    .is_none_or(|t| t > now || t < 0 || until > t.saturating_add(3_600_000_000))
            })
        {
            return Err(ManagementError::Precondition);
        }
    } else if !r.review_evidence.is_empty() || r.evidence_valid_until.is_some() {
        return Err(ManagementError::Invalid);
    }
    let body: Value = serde_json::from_str(&r.result_body).map_err(|_| ManagementError::Invalid)?;
    let value = &body["value"];
    let applied = chrono::DateTime::parse_from_rfc3339(&r.applied_at)
        .map_err(|_| ManagementError::Invalid)?
        .timestamp_micros();
    if applied > now
        || applied < op.accepted_at.saturating_mul(1_000_000)
        || !r
            .native_revision
            .strip_prefix("native-model:")
            .is_some_and(openmis_domain::catalog::digest)
        || body["kind"] != "model_application"
        || value["id"] != op.id
        || value["operation_id"] != op.id
        || value["preview_id"] != p.id
        || value["actor_id"] != op.principal
        || value["model_id"] != model_id(&p.input.package_id, &p.input.generation)
        || value["model_revision"] != r.native_revision
        || value["source_revision"] != p.input.bundle_revision
        || value["source"]
            != serde_json::to_value(&p.input.source).map_err(|_| ManagementError::Invalid)?
        || value["applied_at"] != r.applied_at
        || r.result_identity
            != json!({"kind":"model_application","id":op.id,"revision":r.native_revision})
    {
        return Err(ManagementError::Invalid);
    }
    let evidence = r
        .review_evidence
        .iter()
        .map(|f| {
            let mut v = serde_json::to_value(f).map_err(|_| ManagementError::Invalid)?;
            let fields = v.as_object_mut().ok_or(ManagementError::Invalid)?;
            fields.remove("verified_at_unix_micros");
            let time = f
                .verified_at_unix_micros
                .and_then(chrono::DateTime::from_timestamp_micros)
                .ok_or(ManagementError::Invalid)?;
            fields.insert(
                "verified_at".into(),
                json!(time.to_rfc3339_opts(chrono::SecondsFormat::Micros, true)),
            );
            Ok(v)
        })
        .collect::<Result<Vec<Value>, ManagementError>>()?;
    if value["review_evidence"] != json!(evidence) {
        return Err(ManagementError::Invalid);
    }
    Ok(())
}
pub(crate) async fn check_commit_in(
    c: &mut PgConnection,
    op: &OperationRecord,
    body: Option<&str>,
    identity: Option<&Value>,
) -> Result<(), ManagementError> {
    if op.operation_id != "apply_model_preview" {
        return Ok(());
    }
    catalog_lock(c).await?;
    let (intent, document) = intent_in(c, &op.id)
        .await?
        .ok_or(ManagementError::Precondition)?;
    let result = result_in(c, &op.id)
        .await?
        .ok_or(ManagementError::Precondition)?;
    let p = preview_in(c, &intent.preview_id).await?;
    preview(c, op, &intent, &p).await?;
    let source = source(c, &intent, &p).await?;
    artifact(c, &intent, document.as_deref()).await?;
    self::result(c, op, &p, &result, source.as_ref()).await?;
    if body != Some(result.result_body.as_str()) || identity != Some(&result.result_identity) {
        return Err(ManagementError::Precondition);
    }
    Ok(())
}
