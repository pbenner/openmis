use super::*;
pub(crate) async fn publish_in(
    c: &mut PgConnection,
    op: &OperationRecord,
    body: Option<&str>,
    identity: Option<&Value>,
) -> Result<(), ManagementError> {
    let Some(mut intent) = intent_in(c, &op.id).await? else {
        return if guards::requested(op) {
            Err(ManagementError::Invalid)
        } else {
            Ok(())
        };
    };
    guards::request(op, &intent)?;
    let at: String = sqlx::query_scalar("SELECT to_char(decided_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') FROM openmis_control.decision WHERE operation_id=$1 AND outcome='commit'").bind(&op.id).fetch_one(&mut *c).await.map_err(unavailable)?;
    if let Some(completed) = receipt::render(&intent, op, Some(&at))? {
        intent.result_body = completed;
    }
    guards::result(&intent, body, identity)?;
    // No new native reads or mutable source decisions after commit. Publication
    // consumes the sealed version manifest and the immutable decision timestamp.
    match intent.effect {
        ExtensionEffect::Annotation(a) => {
            let content = serde_json::to_value(a.content).map_err(|_| ManagementError::Invalid)?;
            sqlx::query("INSERT INTO openmis_control.file_annotation_event(operation_id,installation_id,file_id,owner_kind,owner_id,previous_revision,content,actor_id,modified_at) SELECT $1,i.id,$2,$3,$4,$5,$6,$7,d.decided_at FROM openmis_control.installation i JOIN openmis_control.decision d ON d.operation_id=$1 AND d.outcome='commit' WHERE i.singleton")
                .bind(&op.id).bind(&a.file_id).bind(a.owner.kind).bind(a.owner.id).bind(a.previous_revision).bind(content).bind(&op.principal).execute(&mut *c).await.map_err(unavailable)?;
            sqlx::query("INSERT INTO openmis_control.file_annotation_head(installation_id,file_id,operation_id) SELECT id,$1,$2 FROM openmis_control.installation WHERE singleton ON CONFLICT(installation_id,file_id) DO UPDATE SET operation_id=excluded.operation_id").bind(&a.file_id).bind(&op.id).execute(c).await.map_err(unavailable)?;
        }
        ExtensionEffect::Snapshot(s) => {
            let manifest = serde_json::to_value(&s).map_err(|_| ManagementError::Invalid)?;
            sqlx::query("INSERT INTO openmis_control.file_snapshot(installation_id,id,operation_id,owner_kind,owner_id,manifest,actor_id,created_at) SELECT i.id,$1,$2,$3,$4,$5,$6,d.decided_at FROM openmis_control.installation i JOIN openmis_control.decision d ON d.operation_id=$2 AND d.outcome='commit' WHERE i.singleton")
                .bind(s.id).bind(&op.id).bind(s.owner.kind).bind(s.owner.id).bind(manifest).bind(&op.principal).execute(c).await.map_err(unavailable)?;
        }
        ExtensionEffect::DeleteSnapshot(s) => {
            sqlx::query("INSERT INTO openmis_control.file_snapshot_deletion(installation_id,snapshot_id,operation_id,snapshot_revision,actor_id,deleted_at) SELECT i.id,$1,$2,$3,$4,d.decided_at FROM openmis_control.installation i JOIN openmis_control.decision d ON d.operation_id=$2 AND d.outcome='commit' WHERE i.singleton")
                .bind(s.id).bind(&op.id).bind(s.expected_revision).bind(&op.principal).execute(c).await.map_err(unavailable)?;
        }
    }
    Ok(())
}
