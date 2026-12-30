use super::*;
use crate::services::{commands, native::visibility, representation};
use openmis_compatibility::openbis_7_0::{
    definitions,
    mutations::{CreationKind, DatasetOwner, Metadata, ResearchCreation, ResearchWriter},
    records::RecordKind,
    storage::NativeLocation,
};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::{CommitResult, Mutation, MutationPlan, Validation, WriteSet},
    transfers::{PublicationIntent, PublishedKind, PublishedResource},
};
use openmis_domain::metadata::definitions::EntityKind;
use std::collections::BTreeMap;
impl DatasetTransferMutation {
    fn physical(&self) -> PhysicalRegistration {
        PhysicalRegistration {
            store_uuid: self.services.settings.store_uuid.clone(),
            share: self.services.settings.share.clone(),
            size_bytes: self.transfer.manifest.total_bytes(),
        }
    }
}
impl Mutation for DatasetTransferMutation {
    fn receipt_authorization(&self) -> Option<Value> {
        self.authorization.clone()
    }
    fn databases(&self) -> Vec<String> {
        let s = &self.services;
        let mut resources = vec![
            s.native.settings.main_resource.clone(),
            s.settings.pathinfo.resource.clone(),
        ];
        if let Some(messages) = &s.native.settings.messages {
            resources.push(messages.resource.clone());
        }
        resources
    }
    async fn validate(&mut self, v: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        let s = &self.services;
        let target = dto::TransferTarget::from_json(&self.transfer.identity["target"].to_string())
            .map_err(|_| CoordinatorError::Invalid)?;
        let dto::TransferTarget::DatasetRegistration {
            owner,
            type_code,
            properties,
            ..
        } = target
        else {
            return Err(CoordinatorError::Invalid);
        };
        let owner = match owner.kind {
            dto::EntityKind::Objects => DatasetOwner::Object(owner.id.0),
            dto::EntityKind::Collections => DatasetOwner::Collection(owner.id.0),
            _ => return Err(CoordinatorError::Invalid),
        };
        let c = v.connection(&s.native.settings.main_resource)?;
        let definition = definitions::entity_type_in(c, EntityKind::Dataset, &type_code)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?
            .ok_or(CoordinatorError::Invalid)?;
        let properties = commands::properties(Some(properties), &definition.entity)
            .map_err(failure)?
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| (k, v)))
            .collect();
        if self.transfer.identity["target"]
            .get("process_context")
            .is_some()
        {
            self.guidance = s
                .native
                .guidance
                .as_ref()
                .ok_or_else(|| CoordinatorError::Business("unsupported_process_context".into()))?
                .observe(
                    &self.request,
                    RecordKind::Datasets,
                    &type_code,
                    c,
                    &s.native.access,
                )
                .await?;
            if self.guidance.is_none() {
                return Err(CoordinatorError::Invalid);
            }
        }
        let creation = ResearchWriter::new(
            s.native.access.clone(),
            s.native.reader(s.native.publication.clone())?,
        )
        .with_native_rules(s.native.settings.rules.clone())
        .create_in(
            c,
            &self.request.principal,
            ResearchCreation {
                kind: CreationKind::PhysicalDataset {
                    owner,
                    datastore: s.settings.datastore.clone(),
                    storage: self.physical(),
                },
                code: None,
                type_code,
                properties,
                metadata: Metadata::new(),
            },
        )
        .await
        .map_err(failure)?;
        if let Some(guidance) = &mut self.guidance {
            guidance
                .recheck(
                    c,
                    &s.native.access,
                    &self.request.principal,
                    s.native.settings.reads.max_native_bytes,
                )
                .await?;
            guidance.restrict_field_feedback(c).await?;
        }
        self.authorization = Some(
            visibility::capture_scopes(
                c,
                Some(creation.receipt_scope()),
                creation.publication_scopes().to_vec(),
            )
            .await?,
        );
        let location = creation
            .physical_location()
            .ok_or(CoordinatorError::Invalid)?;
        let destination = s
            .settings
            .bindings
            .resolve(NativeLocation {
                store_code: &s.settings.datastore,
                store_uuid: &s.settings.store_uuid,
                share: &s.settings.share,
                dataset: creation.code(),
                location,
            })
            .map_err(|_| CoordinatorError::Invalid)?;
        if destination.resource != self.transfer.resource {
            return Err(CoordinatorError::Precondition);
        }
        let tree = self.tree.take().ok_or(CoordinatorError::Invalid)?;
        let entries = tree
            .entries()
            .iter()
            .map(|(path, e)| PathinfoEntry {
                path: path.clone(),
                directory: e.directory,
                size_bytes: e.size_bytes,
                modified_unix_millis: e.modified_unix_millis,
                crc32: e.crc32,
            })
            .collect();
        let placement = s
            .storage
            .plan_tree_publication(
                &destination.relative_directory,
                tree,
                s.settings.max_tree_entries,
                s.settings.max_tree_bytes,
            )
            .await?;
        let pathinfo = PathinfoRegistration::prepare_in(
            v.connection(&s.settings.pathinfo.resource)?,
            s.settings.pathinfo.identity.clone(),
            creation.code(),
            location,
            entries,
        )
        .await
        .map_err(failure)?;
        let messages = s
            .native
            .settings
            .messages
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?;
        let notification = DatasetCreatedNotification::prepare_in(
            v.connection(&messages.resource)?,
            messages.identity.clone(),
            creation.code(),
        )
        .await
        .map_err(failure)?;
        let allocated_ids = creation
            .allocated_ids()
            .iter()
            .chain(pathinfo.allocated_ids())
            .chain(notification.allocated_ids())
            .cloned()
            .collect();
        let mut scopes = creation.publication_scopes().to_vec();
        scopes.push("native:pathinfo".into());
        scopes.push(
            openmis_compatibility::openbis_7_0::storage::storage_resource(&destination.resource),
        );
        scopes.push(self.request.identity.target.clone());
        let result = MutationPlan {
            allocated_ids,
            targets: vec![self.request.identity.target.clone()],
            publication_scopes: scopes,
            storage: BTreeMap::from([(destination.resource.clone(), placement.changes)]),
            storage_trees: BTreeMap::from([(destination.resource, vec![placement.before])]),
        };
        self.creation = Some(creation);
        self.pathinfo = Some(pathinfo);
        self.notification = Some(notification);
        Ok(result)
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        let s = &self.services;
        s.control
            .bind_transfer_operation(w.operation_id(), w.epoch(), (s.clock)())
            .await
            .map_err(transfer_error)?;
        let creation = self.creation.as_mut().ok_or(CoordinatorError::Invalid)?;
        creation
            .apply_in(w.connection(&s.native.settings.main_resource)?)
            .await
            .map_err(failure)?;
        let pathinfo = self.pathinfo.as_mut().ok_or(CoordinatorError::Invalid)?;
        pathinfo
            .apply_in(w.connection(&s.settings.pathinfo.resource)?)
            .await
            .map_err(failure)?;
        let notification = self
            .notification
            .as_mut()
            .ok_or(CoordinatorError::Invalid)?;
        notification
            .apply_in(
                w.connection(
                    &s.native
                        .settings
                        .messages
                        .as_ref()
                        .ok_or(CoordinatorError::Invalid)?
                        .resource,
                )?,
            )
            .await
            .map_err(failure)?;
        let barrier = w.receipt_barrier(&s.native.publication);
        let record = s
            .native
            .reader(barrier)?
            .transaction_record(
                w.connection(&s.native.settings.main_resource)?,
                &self.request.principal,
                RecordKind::Datasets,
                creation.id(),
            )
            .await
            .map_err(read_failure)?;
        if let Some(guidance) = &self.guidance {
            guidance.validate_result(&record)?;
            s.native
                .guidance
                .as_ref()
                .ok_or(CoordinatorError::Invalid)?
                .seal(w.operation_id(), w.epoch(), guidance, &record)
                .await?;
        }
        let input = VerificationInput {
            entity: serde_json::to_value(
                representation::entity(&record).map_err(|_| CoordinatorError::Verification)?,
            )
            .map_err(|_| CoordinatorError::Verification)?,
            datastore: s.settings.datastore.clone(),
            physical: PhysicalRegistration {
                store_uuid: s.settings.store_uuid.clone(),
                share: s.settings.share.clone(),
                size_bytes: self.transfer.manifest.total_bytes(),
            },
            location: creation
                .physical_location()
                .ok_or(CoordinatorError::Invalid)?
                .into(),
            pathinfo_id: pathinfo.dataset_id(),
            files: pathinfo.files().to_vec(),
            notification_id: notification.id(),
            notification_process: notification.process_id().into(),
        };
        let resources = vec![PublishedResource {
            kind: PublishedKind::Dataset,
            id: creation.id().into(),
        }];
        s.control
            .stage_transfer_publication(
                w.operation_id(),
                w.epoch(),
                &PublicationIntent {
                    transfer_id: self.transfer.id.clone(),
                    resources: resources.clone(),
                    format: FORMAT.into(),
                    verification: serde_json::to_value(input)
                        .map_err(|_| CoordinatorError::Invalid)?,
                },
            )
            .await
            .map_err(transfer_error)?;
        verified::receipt(&s.control, &self.transfer, w.operation_id(), resources).await
    }

    async fn before_prepare(&mut self, w: &mut WriteSet) -> Result<(), CoordinatorError> {
        let s = &self.services;
        let c = w.connection(&s.native.settings.main_resource)?;
        self.creation
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?
            .recheck_in(c, &s.native.access)
            .await
            .map_err(failure)?;
        if let Some(guidance) = &self.guidance {
            guidance
                .recheck(
                    c,
                    &s.native.access,
                    &self.request.principal,
                    s.native.settings.reads.max_native_bytes,
                )
                .await?;
        }
        self.pathinfo
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?
            .recheck_in(w.connection(&s.settings.pathinfo.resource)?)
            .await
            .map_err(failure)?;
        self.notification
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?
            .recheck_in(
                w.connection(
                    &s.native
                        .settings
                        .messages
                        .as_ref()
                        .ok_or(CoordinatorError::Invalid)?
                        .resource,
                )?,
            )
            .await
            .map_err(failure)
    }
}
