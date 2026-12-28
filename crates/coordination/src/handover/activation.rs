use super::{
    Family, Handover, HandoverController, HandoverError, OperatorInputs, decode, unavailable,
    unsettled,
};
use openmis_compatibility::assessment::{
    Assessment, AssessmentState, InstallationObservation, Profile,
    catalog::{CatalogLimits, CatalogReader, DatabaseBinding},
};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{
    ConnectOptions, Connection, Row,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::time::Duration;

impl HandoverController {
    /// Operator-only activation. Observations of artifacts/runtime/storage are
    /// trusted local collector inputs, never public request JSON. Database facts
    /// are recollected here, after the old generation has been physically fenced.
    /// New native credentials/workers must be issued only after this succeeds.
    pub async fn activate(
        self,
        input: &OperatorInputs,
        profile: &Profile,
        observed: &InstallationObservation,
    ) -> Result<Handover, HandoverError> {
        self.activate_inner(input, profile, observed, false).await
    }

    /// Exercise ownership transitions on an operator-provisioned disposable
    /// fixture before its acceptance receipts exist. This issues no qualification
    /// and never accepts a schema, runtime, artifact or behavior mismatch. The
    /// production activation method always requires complete acceptance evidence.
    #[cfg(feature = "native-fixtures")]
    pub async fn activate_candidate_fixture(
        self,
        input: &OperatorInputs,
        profile: &Profile,
        observed: &InstallationObservation,
    ) -> Result<Handover, HandoverError> {
        if !profile.acceptance.is_empty() {
            return Err(HandoverError::Invalid);
        }
        self.activate_inner(input, profile, observed, true).await
    }

    async fn activate_inner(
        mut self,
        input: &OperatorInputs,
        profile: &Profile,
        observed: &InstallationObservation,
        candidate_fixture: bool,
    ) -> Result<Handover, HandoverError> {
        self.verify_settled(input).await?;
        let mut observed = observed.clone();
        for (kind, resource) in &self.inventory.databases {
            let db = input
                .databases
                .iter()
                .find(|db| &db.resource == resource)
                .ok_or(HandoverError::Incomplete)?;
            let options: PgConnectOptions = db
                .database_url
                .parse()
                .map_err(|_| HandoverError::Invalid)?;
            let pool = PgPoolOptions::new()
                .max_connections(1)
                .connect_with(options.disable_statement_logging())
                .await
                .map_err(unavailable)?;
            let reader = CatalogReader::new(
                pool.clone(),
                DatabaseBinding {
                    database: db.database.clone(),
                    system_identifier: db.system_identifier.clone(),
                },
                CatalogLimits {
                    max_rows: 100_000,
                    max_bytes: 67_108_864,
                    deadline: Duration::from_secs(30),
                },
            )
            .map_err(|_| HandoverError::Invalid)?;
            let actual = reader.inspect().await;
            pool.close().await;
            observed
                .databases
                .insert(kind.clone(), actual.map_err(|_| HandoverError::Incomplete)?);
        }
        let assessment =
            Assessment::evaluate(profile, &observed).map_err(|_| HandoverError::Invalid)?;
        let candidate_matches = candidate_fixture
            && assessment.state == AssessmentState::Incomplete
            && assessment.certified_capabilities.is_empty()
            && !assessment.issues.is_empty()
            && assessment
                .issues
                .iter()
                .all(|issue| issue.category == "acceptance-evidence");
        if assessment.state != AssessmentState::Compatible && !candidate_matches {
            let reasons = assessment
                .issues
                .iter()
                .map(|issue| format!("{}: {}", issue.category, issue.description))
                .collect::<Vec<_>>();
            self.persist(
                "blocked",
                self.record.verified_checks.clone(),
                json!(reasons),
            )
            .await?;
            return Err(HandoverError::Incomplete);
        }
        // Recheck settlement after inspection; no cached report establishes it.
        self.verify_settled(input).await?;
        let mut tx = self.connection.begin().await.map_err(unavailable)?;
        let current=sqlx::query("SELECT active_family,epoch,mode,admission_open FROM openmis_control.installation WHERE singleton FOR UPDATE").fetch_one(&mut *tx).await.map_err(unavailable)?;
        if current.get::<i64, _>("epoch") != self.record.old_epoch
            || current.get::<&str, _>("active_family") != self.record.source_family.as_str()
            || current.get::<&str, _>("mode") != "blocked"
            || current.get::<bool, _>("admission_open")
        {
            return Err(HandoverError::StaleOwner);
        }
        if !unsettled(&mut tx).await?.is_empty() {
            return Err(HandoverError::Unsettled);
        }
        let epoch = self
            .record
            .old_epoch
            .checked_add(1)
            .ok_or(HandoverError::Invalid)?;
        // Native changes made during a legacy turn are outside OpenMIS's event
        // stream. Invalidate derived state on both entering and leaving that turn.
        sqlx::query("INSERT INTO openmis_control.derived_search_generation(installation_id,handover_id) VALUES($1,$2) ON CONFLICT(installation_id) DO UPDATE SET revision=openmis_control.derived_search_generation.revision+1,invalidated_at=clock_timestamp(),handover_id=excluded.handover_id,rebuilt_epoch=NULL")
            .bind(&self.installation).bind(&self.record.id).execute(&mut *tx).await.map_err(unavailable)?;
        sqlx::query("UPDATE openmis_control.publication_version SET version=version+1")
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        let openmis = self.record.target_family == Family::Openmis;
        sqlx::query("UPDATE openmis_control.installation SET active_family=$1,epoch=$2,mode=$3,admission_open=$4 WHERE singleton")
            .bind(self.record.target_family.as_str()).bind(epoch).bind(if openmis {"enabled"}else{"read_only"}).bind(openmis).execute(&mut *tx).await.map_err(unavailable)?;
        let mut checks = self.record.verified_checks.clone();
        checks["assessment"] = json!({"profile":profile.id,"profile_sha256":format!("{:x}",Sha256::digest(serde_json::to_vec(profile).map_err(|_|HandoverError::Invalid)?)),"report":self.record.compatibility_report_id,"state":if candidate_fixture {"unqualified_candidate_fixture"} else {"compatible"},"qualification_scope":assessment.qualification_scope,"certified_capabilities":assessment.certified_capabilities,"candidate_fixture":candidate_fixture});
        checks["derived_search_invalidated"] = json!(true);
        let row=sqlx::query("UPDATE openmis_control.handover SET new_epoch=$3,state=$4,verified_checks=$5,blocking_reasons='[]',completed_at=clock_timestamp(),updated_at=clock_timestamp(),revision=revision+1 WHERE id=$1 AND revision=$2 AND completed_at IS NULL AND superseded_by IS NULL RETURNING *")
            .bind(&self.record.id).bind(self.record.revision).bind(epoch).bind(if openmis {"openmis_active"}else{"legacy_active"}).bind(checks).fetch_optional(&mut *tx).await.map_err(unavailable)?.ok_or(HandoverError::Conflict)?;
        tx.commit().await.map_err(unavailable)?;
        decode(&row)
    }
}
