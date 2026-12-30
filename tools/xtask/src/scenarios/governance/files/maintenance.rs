use super::super::settings::{Action, Settings as WorkerSettings};
use super::*;
use openmis_server::services::transfer_cleanup::TransferCleanup;
use serde_json::{Value, json};

impl Services {
    async fn maintenance_service(
        &self,
        context: &Context,
        epoch: i64,
    ) -> Result<TransferCleanup, String> {
        TransferCleanup::new(
            context.store.clone(),
            epoch,
            vec![self.dependencies.storage.clone()],
            1,
            DEADLINE,
        )
        .await
        .map_err(|_| "File maintenance owner rejected".into())
    }
    pub async fn cleanup(&self, context: &Context, epoch: i64) -> Result<Value, String> {
        let service = self.maintenance_service(context, epoch).await?;
        let mut cursor = None;
        let (mut examined, mut removed, mut retained) = (0, 0, 0);
        for _ in 0..256 {
            let page = service
                .reclaim(self.dependencies.storage.resource(), cursor, 256, 16_384)
                .await
                .map_err(|e| format!("Fenced staging cleanup rejected: {e}"))?;
            examined += page.examined;
            removed += page.removed;
            retained += page.retained;
            cursor = page.next;
            if cursor.is_none() {
                return Ok(json!({"examined":examined,"removed":removed,"retained":retained}));
            }
        }
        Err("Fixture cleanup page budget exhausted".into())
    }
}
pub(in super::super) async fn run(settings: &WorkerSettings, base: &Path) -> Result<Value, String> {
    let Action::FileMaintenance {
        now,
        expire,
        reclaim,
    } = settings.action
    else {
        return Err("File maintenance settings required".into());
    };
    let context = Context::open(&settings.core, base).await?;
    let files = context
        .file_services(
            &settings.core,
            settings
                .core
                .files
                .as_ref()
                .ok_or("File bindings required")?,
            base,
            None,
        )
        .await?;
    let mut result = json!({"format":"openmis.file-maintenance/1","fixture_only":true,"epoch":settings.core.epoch,"evaluated_at":now});
    if expire {
        let service = files
            .maintenance_service(&context, settings.core.epoch)
            .await?;
        let mut cursor = None;
        let (mut examined, mut stopped, mut retained) = (0, 0, 0);
        let mut complete = false;
        for _ in 0..256 {
            let page = service
                .expire(now, cursor, 256)
                .await
                .map_err(|e| format!("Transfer expiry rejected: {e}"))?;
            examined += page.examined;
            stopped += page.stopped;
            retained += page.retained;
            cursor = page.next;
            if cursor.is_none() {
                complete = true;
                break;
            }
        }
        if !complete {
            return Err("Fixture expiry page budget exhausted".into());
        }
        result["expiry"] = json!({"examined":examined,"stopped":stopped,"retained":retained});
    }
    if reclaim {
        result["cleanup"] = files.cleanup(&context, settings.core.epoch).await?;
    }
    Ok(result)
}
