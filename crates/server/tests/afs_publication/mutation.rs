use super::*;
use openmis_compatibility::openbis_7_0::{afs::AfsAccess, storage::CommittedLocation};
use openmis_coordination::{
    afs::PlannedAfs,
    coordinator::{CommitResult, Mutation, MutationPlan, Validation, WriteSet},
};
use openmis_domain::files::Owner;
use openmis_server::services::files::{AfsCatalog, AfsCatalogPlan, OwnerSelection};

pub struct Work {
    pub catalog: Arc<AfsCatalog>,
    pub actor: String,
    pub owner: Owner,
    pub location: CommittedLocation,
    pub sources: Vec<OwnerSelection>,
    pub storage: Option<PlannedAfs>,
    pub plan: Option<AfsCatalogPlan>,
    pub expire: bool,
    pub extension: Option<(
        openmis_coordination::control::ControlStore,
        openmis_coordination::file_extensions::ExtensionIntent,
    )>,
}
impl Mutation for Work {
    fn databases(&self) -> Vec<String> {
        self.catalog.databases()
    }
    async fn validate(&mut self, v: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        let mut selections = std::mem::take(&mut self.sources);
        selections.push(OwnerSelection {
            owner: self.owner.clone(),
            access: AfsAccess::Write,
            location: self.location.clone(),
        });
        let targets = selections.iter().map(|s| s.owner.id.clone()).collect();
        let plan = self.catalog.prepare(v, &self.actor, selections).await?;
        let storage = self.storage.take().ok_or(CoordinatorError::Invalid)?;
        let mut result = MutationPlan {
            allocated_ids: plan.allocated_ids().to_vec(),
            targets,
            publication_scopes: plan.publication_scopes().to_vec(),
            storage: BTreeMap::from([(self.location.resource.clone(), storage.changes)]),
            storage_trees: BTreeMap::from([(self.location.resource.clone(), storage.trees)]),
        };
        if let Some((_, intent)) = &self.extension {
            if matches!(
                intent.effect,
                openmis_coordination::file_extensions::ExtensionEffect::Snapshot(_)
            ) {
                result.allocated_ids.push(intent.effect.id().into());
            }
            result.targets.push(intent.effect.target());
        }
        self.plan = Some(plan);
        Ok(result)
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        self.plan
            .as_mut()
            .ok_or(CoordinatorError::Invalid)?
            .apply(w)
            .await?;
        let plan = self.plan.as_ref().unwrap();
        let input: openmis_server::services::files::AfsCatalogVerification =
            serde_json::from_value(serde_json::to_value(plan.verification()?).unwrap()).unwrap();
        assert_eq!(
            input
                .allocated_ids()?
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>(),
            plan.allocated_ids().iter().cloned().collect()
        );
        let settings = self.catalog.settings();
        input
            .verify_main_in(w.connection(&settings.main_resource)?, true)
            .await?;
        self.catalog
            .verify_messages_in(&input, w.connection(&settings.messages.resource)?, true)
            .await?;
        self.catalog
            .verify_pathinfo_in(&input, w.connection(&settings.pathinfo.resource)?)
            .await?;
        if let Some((store, intent)) = &self.extension {
            let intent = match &intent.effect {
                openmis_coordination::file_extensions::ExtensionEffect::Snapshot(manifest) => {
                    openmis_coordination::file_extensions::ExtensionIntent::snapshot(
                        manifest.clone(),
                        w.operation_id(),
                        &self.actor,
                    )
                    .map_err(|_| CoordinatorError::Invalid)?
                }
                _ => intent.clone(),
            };
            store
                .stage_file_extension(w.operation_id(), w.epoch(), &intent)
                .await
                .map_err(|_| CoordinatorError::Invalid)?;
            return Ok(CommitResult {
                body: intent.result_body.clone(),
                identity: intent.result_identity.clone(),
            });
        }
        Ok(CommitResult {
            body: json!({"kind":"entity_file","value":{"id":self.owner.id,"name":"file"}})
                .to_string(),
            identity: json!({"kind":"entity_file","id":self.owner.id}),
        })
    }
    async fn before_prepare(&mut self, w: &mut WriteSet) -> Result<(), CoordinatorError> {
        if self.expire {
            sqlx::query("UPDATE persons SET expiry_timestamp=clock_timestamp()-interval '1 second' WHERE id::text=$1").bind(&self.actor).execute(w.connection("model-native")?).await.map_err(|_|CoordinatorError::Unavailable)?;
        }
        self.plan
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?
            .recheck(w)
            .await
    }
}
