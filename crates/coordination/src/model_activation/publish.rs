use super::*;

/// Called only by the publisher while its verified operation, installation and
/// decision remain locked. No fresh authority/network checks occur after commit:
/// recovery publishes exactly the already decided provenance and source bytes.
pub(crate) async fn publish_in(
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
    if body != Some(result.result_body.as_str()) || identity != Some(&result.result_identity) {
        return Err(ManagementError::Precondition);
    }
    let p = preview_in(c, &intent.preview_id).await?;
    // The global native-definition resource claim excludes another activation
    // until this transaction publishes the new scope and releases that claim.
    if crate::model_previews::scope(c, &p.input.package_id, &p.input.generation).await?
        != p.input.scope
    {
        return Err(ManagementError::Precondition);
    }
    guards::artifact(c, &intent, document.as_deref()).await?;
    let release = &intent.catalog_release;
    let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.catalog_release WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1)").bind(release.id()).fetch_one(&mut *c).await.map_err(unavailable)?;
    if !exists {
        let manifest = release
            .reviewed_manifest()
            .ok_or(ManagementError::Invalid)?;
        sqlx::query("INSERT INTO openmis_control.catalog_manifest(installation_id,revision,snapshot) SELECT id,$1,$2 FROM openmis_control.installation WHERE singleton ON CONFLICT DO NOTHING")
            .bind(release.policy_revision()).bind(&manifest).execute(&mut *c).await.map_err(unavailable)?;
        let stored:Value=sqlx::query_scalar("SELECT snapshot FROM openmis_control.catalog_manifest WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND revision=$1").bind(release.policy_revision()).fetch_one(&mut *c).await.map_err(unavailable)?;
        if stored != manifest {
            return Err(ManagementError::Conflict);
        }
        sqlx::query("INSERT INTO openmis_control.catalog_release(installation_id,id,package_id,generation,version,manifest_revision,metadata,document) SELECT id,$1,$2,$3,$4,$5,$6,$7 FROM openmis_control.installation WHERE singleton")
            .bind(release.id()).bind(release.package_id()).bind(release.generation()).bind(release.version()).bind(release.policy_revision()).bind(serde_json::to_value(release).map_err(|_|ManagementError::Invalid)?).bind(document.as_deref().ok_or(ManagementError::Invalid)?)
            .execute(&mut *c).await.map_err(unavailable)?;
    }
    let value: Value =
        serde_json::from_str(&result.result_body).map_err(|_| ManagementError::Unavailable)?;
    let application = value.get("value").ok_or(ManagementError::Unavailable)?;
    let inserted = sqlx::query("INSERT INTO openmis_control.model_application(installation_id,id,operation_id,package_id,generation,catalog_release_id,decided_at,document) SELECT i.id,$1,$1,$2,$3,$4,d.decided_at,$5 FROM openmis_control.installation i JOIN openmis_control.decision d ON d.operation_id=$1 AND d.outcome='commit' WHERE i.singleton")
        .bind(&op.id).bind(&p.input.package_id).bind(&p.input.generation).bind(release.id()).bind(application).execute(&mut *c).await.map_err(unavailable)?;
    if inserted.rows_affected() != 1 {
        return Err(ManagementError::Precondition);
    }
    let definitions: Vec<_> = p.input.desired.iter().map(|d| &d.key).collect();
    sqlx::query("INSERT INTO openmis_control.model_scope(installation_id,package_id,generation,revision,definitions) SELECT id,$1,$2,$3,$4 FROM openmis_control.installation WHERE singleton ON CONFLICT(installation_id,package_id,generation) DO UPDATE SET revision=excluded.revision,definitions=excluded.definitions")
        .bind(&p.input.package_id).bind(&p.input.generation).bind(format!("application:{}",op.id)).bind(json!(definitions)).execute(c).await.map_err(unavailable)?;
    Ok(())
}
