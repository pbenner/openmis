use super::*;
pub(super) async fn check(
    c: &mut PgConnection,
    op: &OperationRecord,
    changes: &[BindingChange],
) -> Result<(), ManagementError> {
    types::validate(changes)?;
    if !matches!(
        op.operation_id.as_str(),
        "finalize_transfer"
            | "create_directory"
            | "move_entity_file"
            | "copy_entity_file"
            | "trash_entity_file"
            | "restore_entity_file"
            | "purge_entity_file"
    ) {
        return Err(ManagementError::Invalid);
    }
    for change in changes {
        let id = change.id()?;
        if binding_in(c, id).await? != change.before {
            return Err(ManagementError::Precondition);
        }
        if change.before.is_none() {
            let used:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.file_identity WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1)")
                .bind(id).fetch_one(&mut *c).await.map_err(fail)?;
            if used || !op.allocated_ids.iter().any(|s| s == id) {
                return Err(ManagementError::Precondition);
            }
        }
        for binding in change.before.iter().chain(change.after.iter()) {
            if !op.publication_scopes.contains(&binding.owner.scope())
                || !op.publication_scopes.contains(
                    &openmis_compatibility::openbis_7_0::storage::storage_resource(
                        &binding.resource,
                    ),
                )
            {
                return Err(ManagementError::Invalid);
            }
            let participant:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.participant WHERE operation_id=$1 AND kind='storage' AND resource=$2)")
                .bind(&op.id).bind(&binding.resource).fetch_one(&mut *c).await.map_err(fail)?;
            if !participant {
                return Err(ManagementError::Invalid);
            }
        }
        if let Some(after) = &change.after
            && alias_in(c, &after.resource, &after.object_key)
                .await?
                .is_some_and(|id| id != after.id)
        {
            return Err(ManagementError::Conflict);
        }
    }
    Ok(())
}
pub(crate) async fn check_commit_in(
    c: &mut PgConnection,
    op: &OperationRecord,
) -> Result<(), ManagementError> {
    if let Some(changes) = intent_in(c, &op.id).await? {
        check(c, op, &changes).await?;
    }
    Ok(())
}
pub(crate) async fn publish_in(
    c: &mut PgConnection,
    op: &OperationRecord,
) -> Result<(), ManagementError> {
    let Some(changes) = intent_in(c, &op.id).await? else {
        return Ok(());
    };
    check(c, op, &changes).await?;
    for change in changes {
        if let Some(after) = &change.after {
            insert_in(c, after).await?;
        } else {
            sqlx::query("DELETE FROM openmis_control.file_identity_head WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND file_id=$1")
                .bind(change.id()?).execute(&mut *c).await.map_err(fail)?;
        }
    }
    Ok(())
}
