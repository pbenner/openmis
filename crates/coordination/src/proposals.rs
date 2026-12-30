//! Candidate/base identity and immutable proposal audit snapshots. No local
//! mutation in this module can establish source approval or activate metadata.
use crate::{control::ControlStore, management::ManagementError};
use openmis_domain::{
    catalog::CatalogRelease,
    proposal::{self, CandidateIdentity, Proposal, ProposalDraft, ProposalState, ReviewEvidence},
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, Row};

pub enum ProposalCommand {
    Create {
        draft: ProposalDraft,
        actor: String,
        authorization_revision: String,
    },
    Update {
        id: String,
        expected_revision: String,
        draft: ProposalDraft,
        actor: String,
        authorization_revision: String,
    },
    /// Internal application command, never deserialized from a client request.
    /// The server's registered source verifier supplies these observations.
    Review {
        id: String,
        expected_revision: String,
        candidate: CandidateIdentity,
        state: ProposalState,
        facts: Vec<ReviewEvidence>,
        actor: String,
        authorization_revision: String,
    },
}
const READ_SCOPES: &[&str] = &["native:access", "schema-proposals"];
impl ProposalCommand {
    fn authorization_revision(&self) -> &str {
        match self {
            Self::Create {
                authorization_revision,
                ..
            }
            | Self::Update {
                authorization_revision,
                ..
            }
            | Self::Review {
                authorization_revision,
                ..
            } => authorization_revision,
        }
    }

    pub(crate) fn operation(&self) -> &'static str {
        match self {
            Self::Create { .. } => "create_schema_proposal",
            Self::Update { .. } => "update_schema_proposal",
            Self::Review { .. } => "check_schema_proposal_review",
        }
    }
    pub(crate) fn actor(&self) -> &str {
        match self {
            Self::Create { actor, .. }
            | Self::Update { actor, .. }
            | Self::Review { actor, .. } => actor,
        }
    }
}
fn unavailable(_: sqlx::Error) -> ManagementError {
    ManagementError::Unavailable
}
fn revision(id: &str, number: i64) -> String {
    format!("proposal:{id}:{number}")
}
pub(crate) fn revision_number(id: &str, value: &str) -> Result<i64, ManagementError> {
    let number = value
        .strip_prefix(&format!("proposal:{id}:"))
        .ok_or(ManagementError::Invalid)?
        .parse::<i64>()
        .map_err(|_| ManagementError::Invalid)?;
    if number <= 0 || revision(id, number) != value {
        return Err(ManagementError::Invalid);
    }
    Ok(number)
}
pub(crate) async fn sources(
    connection: &mut PgConnection,
    draft: &ProposalDraft,
) -> Result<(Vec<CatalogRelease>, Vec<CatalogRelease>), ManagementError> {
    let mut bases = Vec::new();
    for id in &draft.base_schema_release_ids {
        let metadata:Value=sqlx::query_scalar("SELECT metadata FROM openmis_control.catalog_release WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1")
            .bind(id).fetch_optional(&mut *connection).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
        bases.push(serde_json::from_value(metadata).map_err(|_| ManagementError::Unavailable)?);
    }
    let codes = proposal::referenced_codes(&draft.candidate_bundle)
        .map_err(|_| ManagementError::Capacity)?;
    let metadata:Vec<Value>=sqlx::query_scalar("SELECT r.metadata FROM openmis_control.catalog_release r WHERE r.installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND EXISTS(SELECT 1 FROM openmis_control.catalog_definition_owner o WHERE o.installation_id=r.installation_id AND o.release_id=r.id AND o.code=ANY($1)) ORDER BY r.id LIMIT 257")
        .bind(codes).fetch_all(&mut *connection).await.map_err(unavailable)?;
    if metadata.len() > 256 {
        return Err(ManagementError::Capacity);
    }
    let identity =
        proposal::candidate_identity(draft, &bases, |b| format!("{:x}", Sha256::digest(b)))
            .map_err(|_| ManagementError::Invalid)?;
    let affected: Vec<CatalogRelease> = metadata
        .into_iter()
        .map(|m| serde_json::from_value(m).map_err(|_| ManagementError::Unavailable))
        .collect::<Result<_, _>>()?;
    // Publishing this exact candidate adds an ownership index entry, but not a
    // new source obligation to itself. All its original owners remain indexed.
    let affected = affected
        .into_iter()
        .filter(|r| r.reviewed_origin().is_none_or(|o| o.candidate != identity))
        .collect();
    Ok((bases, affected))
}
pub(crate) async fn apply_in(
    connection: &mut PgConnection,
    command: ProposalCommand,
) -> Result<Proposal, ManagementError> {
    if crate::management::reads::management_read_revision_in(connection, READ_SCOPES).await?
        != command.authorization_revision()
    {
        return Err(ManagementError::Unavailable);
    }
    let actor = command.actor().to_owned();
    if actor.is_empty() || actor.len() > 512 {
        return Err(ManagementError::Invalid);
    }
    let (id, number, draft, old) = match command {
        ProposalCommand::Review {
            id,
            expected_revision,
            candidate,
            state,
            facts,
            ..
        } => {
            let mut record = locked(connection, &id, &expected_revision).await?;
            if record.candidate != candidate {
                return Err(ManagementError::Precondition);
            }
            validate_facts(&record, state, &facts)?;
            let number = revision_number(&id, &record.revision)?
                .checked_add(1)
                .ok_or(ManagementError::Capacity)?;
            record.state = state;
            record.review_evidence = facts;
            record.edited_by = actor;
            record.updated_at_unix_micros = timestamp(connection).await?;
            record.revision = revision(&id, number);
            return persist(connection, record, number).await;
        }
        ProposalCommand::Create { draft, .. } => {
            let id: String = sqlx::query_scalar("SELECT gen_random_uuid()::text")
                .fetch_one(&mut *connection)
                .await
                .map_err(unavailable)?;
            (id, 1, draft, None)
        }
        ProposalCommand::Update {
            id,
            expected_revision,
            draft,
            ..
        } => {
            let old = locked(connection, &id, &expected_revision).await?;
            let number = revision_number(&id, &old.revision)?
                .checked_add(1)
                .ok_or(ManagementError::Capacity)?;
            (id, number, draft, Some(old))
        }
    };
    draft.validate().map_err(|_| ManagementError::Invalid)?;
    let (bases, affected) = sources(connection, &draft).await?;
    let candidate = proposal::candidate_identity(&draft, &bases, |bytes| {
        format!("{:x}", Sha256::digest(bytes))
    })
    .map_err(|_| ManagementError::Invalid)?;
    let lineage = proposal::derive_lineage(&bases, &affected, old.as_ref().map(|p| &p.lineage))
        .map_err(|_| ManagementError::Invalid)?;
    let retained = old.as_ref().filter(|old| {
        old.candidate == candidate && old.lineage.authority_ids == lineage.authority_ids
    });
    let state = retained.map_or(ProposalState::Draft, |p| p.state);
    let review_evidence = retained.map_or_else(Vec::new, |p| p.review_evidence.clone());
    let proposer_id = old
        .as_ref()
        .map_or_else(|| actor.clone(), |p| p.proposer_id.clone());
    let updated = timestamp(connection).await?;
    let record = Proposal {
        id,
        revision: String::new(),
        draft,
        candidate,
        proposer_id,
        lineage,
        state,
        review_evidence,
        edited_by: actor,
        updated_at_unix_micros: updated,
    };
    let record = Proposal {
        revision: revision(&record.id, number),
        ..record
    };
    persist(connection, record, number).await
}
async fn timestamp(connection: &mut PgConnection) -> Result<i64, ManagementError> {
    sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp())*1000000)::bigint")
        .fetch_one(connection)
        .await
        .map_err(unavailable)
}
async fn locked(
    connection: &mut PgConnection,
    id: &str,
    expected: &str,
) -> Result<Proposal, ManagementError> {
    let value:Value=sqlx::query_scalar("SELECT r.document FROM openmis_control.schema_proposal p JOIN openmis_control.schema_proposal_revision r ON (r.installation_id,r.proposal_id,r.number)=(p.installation_id,p.id,p.head) WHERE p.installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND p.id=$1 FOR UPDATE OF p")
        .bind(id).fetch_optional(connection).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
    let record: Proposal =
        serde_json::from_value(value).map_err(|_| ManagementError::Unavailable)?;
    if record.revision != expected {
        return Err(ManagementError::Precondition);
    }
    Ok(record)
}
pub(crate) fn validate_facts(
    record: &Proposal,
    state: ProposalState,
    facts: &[ReviewEvidence],
) -> Result<(), ManagementError> {
    use openmis_domain::proposal::{ReviewDecision, VerificationState};
    use std::collections::BTreeSet;
    if !matches!(
        state,
        ProposalState::Approved
            | ProposalState::InReview
            | ProposalState::ChangesRequested
            | ProposalState::Rejected
    ) || facts.is_empty()
        || facts.len() > 256
    {
        return Err(ManagementError::Invalid);
    }
    let bases: BTreeSet<_> = record.candidate.bases.iter().map(|b| &b.id).collect();
    let authorities: BTreeSet<_> = record.lineage.authority_ids.iter().collect();
    let mut covered = BTreeSet::new();
    for f in facts {
        if !authorities.contains(&f.authority_id)
            || f.candidate_revision != record.candidate.revision
            || f.candidate_digest != record.candidate.digest
            || f.base_schema_release_ids.len() != bases.len()
            || f.base_schema_release_ids.iter().collect::<BTreeSet<_>>() != bases
            || f.source_repository.len() > 2048
            || f.evidence_uri.len() > 2048
            || f.reviewer_id.is_empty()
            || f.reviewer_id.len() > 512
            || f.policy_revision.is_empty()
            || f.policy_revision.len() > 512
            || (f.verification_state == VerificationState::Verified)
                != f.verified_at_unix_micros.is_some()
            || state == ProposalState::Approved
                && (f.verification_state != VerificationState::Verified
                    || f.decision != ReviewDecision::Approved)
        {
            return Err(ManagementError::Invalid);
        }
        covered.insert(&f.authority_id);
    }
    if covered != authorities {
        return Err(ManagementError::Invalid);
    }
    Ok(())
}
async fn persist(
    connection: &mut PgConnection,
    record: Proposal,
    number: i64,
) -> Result<Proposal, ManagementError> {
    if number == 1 {
        sqlx::query("INSERT INTO openmis_control.schema_proposal(installation_id,id,head) SELECT id,$1,$2 FROM openmis_control.installation WHERE singleton").bind(&record.id).bind(number).execute(&mut *connection).await.map_err(unavailable)?;
    } else {
        sqlx::query("UPDATE openmis_control.schema_proposal SET head=$2 WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1").bind(&record.id).bind(number).execute(&mut *connection).await.map_err(unavailable)?;
    }
    sqlx::query("INSERT INTO openmis_control.schema_proposal_revision(installation_id,proposal_id,number,document) SELECT id,$1,$2,$3 FROM openmis_control.installation WHERE singleton")
        .bind(&record.id).bind(number).bind(serde_json::to_value(&record).map_err(|_|ManagementError::Invalid)?).execute(&mut *connection).await.map_err(unavailable)?;
    sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES('schema-proposals',1) ON CONFLICT(resource) DO UPDATE SET version=openmis_control.publication_version.version+1").execute(&mut *connection).await.map_err(unavailable)?;
    Ok(record)
}
pub struct ProposalHead {
    pub id: String,
    pub revision: String,
}
impl ControlStore {
    pub async fn proposal_read_revision(&self) -> Result<String, ManagementError> {
        self.management_read_revision(READ_SCOPES).await
    }
    pub async fn proposal_heads(
        &self,
        after: Option<&str>,
        exact: Option<&str>,
        limit: u16,
    ) -> Result<Vec<ProposalHead>, ManagementError> {
        if !(1..=64).contains(&limit)
            || [after, exact]
                .into_iter()
                .flatten()
                .any(|id| id.is_empty() || id.len() > 512 || id.contains('\0'))
        {
            return Err(ManagementError::Invalid);
        }
        let rows=sqlx::query("SELECT id,head FROM openmis_control.schema_proposal WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND ($1::text IS NULL OR id>$1) AND ($2::text IS NULL OR id=$2) ORDER BY id LIMIT $3").bind(after).bind(exact).bind(i64::from(limit)).fetch_all(&self.pool).await.map_err(unavailable)?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let id: String = r.get("id");
                ProposalHead {
                    revision: revision(&id, r.get("head")),
                    id,
                }
            })
            .collect())
    }

    /// Re-evaluate current trusted source ownership before activation. Installing
    /// an additional source must not let an older proposal omit its authority.
    pub async fn current_proposal_lineage(
        &self,
        record: &Proposal,
    ) -> Result<proposal::SourceLineage, ManagementError> {
        let mut connection = self.pool.acquire().await.map_err(unavailable)?;
        let (bases, affected) = sources(&mut connection, &record.draft).await?;
        proposal::derive_lineage(&bases, &affected, Some(&record.lineage))
            .map_err(|_| ManagementError::Invalid)
    }
    pub async fn proposal_record(
        &self,
        id: &str,
        revision: Option<&str>,
    ) -> Result<Proposal, ManagementError> {
        if id.is_empty() || id.len() > 512 {
            return Err(ManagementError::Invalid);
        }
        let number = revision.map(|r| revision_number(id, r)).transpose()?;
        let value:Value=sqlx::query_scalar("SELECT r.document FROM openmis_control.schema_proposal p JOIN openmis_control.schema_proposal_revision r ON r.installation_id=p.installation_id AND r.proposal_id=p.id AND r.number=coalesce($2,p.head) WHERE p.installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND p.id=$1")
            .bind(id).bind(number).fetch_optional(&self.pool).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
        serde_json::from_value(value).map_err(|_| ManagementError::Unavailable)
    }
}
