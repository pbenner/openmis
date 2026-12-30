use super::*;

pub(super) async fn handover_view(
    connection: &mut PgConnection,
    id: &str,
) -> Result<ManagementEffect, ManagementError> {
    let row=sqlx::query("SELECT *,advance_requested_at IS NOT NULL AS advance_requested,to_char(updated_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS public_updated_at FROM openmis_control.handover WHERE id=$1")
        .bind(id).fetch_optional(&mut *connection).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
    Ok(ManagementEffect::Handover {
        record: handover::decode(&row)?,
        updated_at: row.get("public_updated_at"),
        advance_requested: row.get("advance_requested"),
    })
}
pub(super) async fn apply(
    connection: &mut PgConnection,
    action: ManagementAction,
) -> Result<ManagementEffect, ManagementError> {
    let id = match action {
        ManagementAction::ModelPreview(input) => {
            return Ok(ManagementEffect::ModelPreview(Box::new(
                crate::model_previews::apply_in(connection, *input).await?,
            )));
        }
        ManagementAction::Proposal(command) => {
            return Ok(ManagementEffect::Proposal(Box::new(
                crate::proposals::apply_in(connection, *command).await?,
            )));
        }
        ManagementAction::Process(command) => {
            return Ok(ManagementEffect::Process(
                crate::processes::apply_in(connection, *command).await?,
            ));
        }
        ManagementAction::Assessment {
            profile_id,
            mut document,
        } => {
            if profile_id.is_empty() || profile_id.len() > 512 || !document.is_object() {
                return Err(ManagementError::Invalid);
            }
            let (id,created):(String,String)=sqlx::query_as("SELECT gen_random_uuid()::text,to_char(clock_timestamp() AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')").fetch_one(&mut *connection).await.map_err(unavailable)?;
            document["id"] = json!(id);
            document["revision"] = json!(format!("assessment:{id}:1"));
            document["created_at"] = json!(created);
            let encoded = serde_json::to_string(&document).map_err(|_| ManagementError::Invalid)?;
            if encoded.len() > 4_194_304 {
                return Err(ManagementError::Capacity);
            }
            sqlx::query("INSERT INTO openmis_control.compatibility_report(id,installation_id,profile_id,document) SELECT $1,id,$2,$3 FROM openmis_control.installation WHERE singleton")
                .bind(&id).bind(profile_id).bind(encoded).execute(&mut *connection).await.map_err(unavailable)?;
            return Ok(ManagementEffect::Assessment(document));
        }
        ManagementAction::CreateHandover(request) => {
            let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.compatibility_report WHERE id=$1 AND installation_id=(SELECT id FROM openmis_control.installation WHERE singleton))").bind(&request.compatibility_report_id).fetch_one(&mut *connection).await.map_err(unavailable)?;
            if !exists {
                return Err(ManagementError::NotFound);
            }
            handover::request_in(connection, request).await?.id
        }
        ManagementAction::Note {
            id,
            revision,
            notes,
        } => {
            precondition(connection, &id, revision).await?;
            handover::note_in(connection, &id, revision, &notes)
                .await?
                .id
        }
        ManagementAction::Abort {
            id,
            revision,
            reason,
        } => {
            precondition(connection, &id, revision).await?;
            handover::abort_in(connection, &id, revision, &reason)
                .await?
                .id
        }
        ManagementAction::Advance { id, revision } => {
            precondition(connection, &id, revision).await?;
            // Durable intent for the local controller, never a proof or activation.
            sqlx::query("UPDATE openmis_control.handover SET advance_requested_at=clock_timestamp(),revision=revision+1,updated_at=clock_timestamp() WHERE id=$1 AND revision=$2 AND completed_at IS NULL AND superseded_by IS NULL")
                .bind(&id).bind(revision).execute(&mut *connection).await.map_err(unavailable)?;
            id
        }
    };
    handover_view(connection, &id).await
}
async fn precondition(
    connection: &mut PgConnection,
    id: &str,
    revision: i64,
) -> Result<(), ManagementError> {
    let row=sqlx::query("SELECT revision,completed_at IS NOT NULL OR superseded_by IS NOT NULL AS terminal FROM openmis_control.handover WHERE id=$1 FOR UPDATE")
        .bind(id).fetch_optional(connection).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
    if row.get::<i64, _>("revision") != revision {
        return Err(ManagementError::Precondition);
    }
    if row.get::<bool, _>("terminal") {
        return Err(ManagementError::Conflict);
    }
    Ok(())
}
