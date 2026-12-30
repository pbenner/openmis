//! Completed transfers retain historical IDs, but current placements still gate
//! their disclosure. Missing/retired resources rely on the retained owner scope.
use super::*;
use openmis_coordination::transfers::PublishedKind;
use openmis_domain::authorization::{Action, authorize};
impl NativeTransferAccess {
    pub(super) async fn published_visible(
        &self,
        actor: &str,
        transfer: &Transfer,
        now: i64,
    ) -> Result<(), Error> {
        if transfer.state != openmis_domain::transfer::State::Committed {
            return Ok(());
        }
        let resources = self
            .deps
            .control
            .transfer_published_resources(&transfer.principal, &transfer.id)
            .await?
            .ok_or(Error::Unavailable)?;
        let mut owners = std::collections::BTreeSet::new();
        let mut bindings = Vec::new();
        for resource in resources {
            match resource.kind {
                PublishedKind::EntityFile => {
                    if let Some(binding) = self
                        .deps
                        .control
                        .file_binding(&resource.id)
                        .await
                        .map_err(|_| Error::Unavailable)?
                    {
                        owners.insert((binding.owner.kind.clone(), binding.owner.id.clone()));
                        bindings.push(binding);
                    }
                }
                PublishedKind::Dataset => {
                    use openmis_compatibility::openbis_7_0::{
                        receipts,
                        records::{RecordKind, record_resource},
                    };
                    let permit = self
                        .deps
                        .publication
                        .enter(vec![
                            "native:access".into(),
                            record_resource(RecordKind::Datasets, &resource.id),
                        ])
                        .await
                        .map_err(read_error)?;
                    let context = self
                        .deps
                        .access
                        .current(actor)
                        .await
                        .map_err(|_| Error::Unavailable)?
                        .ok_or(Error::NotFound)?;
                    let mut tx = self.transaction().await?;
                    if let Some(scope) =
                        receipts::scope_in(&mut tx, RecordKind::Datasets, &resource.id)
                            .await
                            .map_err(native_error)?
                    {
                        authorize(&context, Action::Read, &scope, now)
                            .map_err(|_| Error::NotFound)?;
                    }
                    tx.commit().await.map_err(|_| Error::Unavailable)?;
                    self.deps
                        .publication
                        .finish(permit)
                        .await
                        .map_err(read_error)?;
                }
            }
        }
        for (kind, id) in owners {
            self.deps
                .reads
                .owner_view(actor, now, &stored_owner(&Owner { kind, id })?)
                .await
                .map_err(storage_error)?;
        }
        for before in bindings {
            if self
                .deps
                .control
                .file_binding(&before.id)
                .await
                .map_err(|_| Error::Unavailable)?
                .as_ref()
                != Some(&before)
            {
                return Err(Error::Unavailable);
            }
        }
        Ok(())
    }
}
