//! Shared real service assembly for the isolated HTTP and mutation workers.
use super::{
    settings::Core,
    source::{Environment, Inventories, Source},
};
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory, model_inspection::ModelInspector, model_projection::SourceSemantics,
    records::ReadSettings,
};
use openmis_coordination::{
    control::ControlStore,
    jobs::{JobLimits, JobQueue},
    publication::{Publication, ReadLimits},
};
use openmis_domain::metadata::semantic_validation::DefinitionKind;
use openmis_server::{
    review::{authority::ReviewMode, verifier::Verifier},
    services::{
        model_preview::{ModelPreviewServices, RegisteredModelPolicy},
        model_reads::{ModelReadServices, ModelReadSettings},
        processes::{NativeProcessAccess, ProcessServices},
        proposals::{NativeProposalAccess, ProposalHttpServices, ProposalServices},
    },
};
use sqlx::PgPool;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
    time::Duration,
};
pub(super) const BUDGET: usize = 64 * 1024 * 1024;
pub(super) const DEADLINE: Duration = Duration::from_secs(60);
pub(super) type Policy = RegisteredModelPolicy<Environment>;
pub(super) struct Context {
    pub store: ControlStore,
    pub native: PgPool,
    pub access: AccessDirectory,
    pub publication: Publication,
    pub queue: JobQueue,
    pub source: Source,
    environment: Environment,
    pub(super) repositories: BTreeMap<String, SourceSemantics>,
}
impl Context {
    pub async fn open(core: &Core, base: &Path) -> Result<Self, String> {
        let store = core.store(base).await?;
        let native = core
            .native_read
            .sized_pool(base, true, if core.load_profile { 12 } else { 4 })
            .await?;
        let access = AccessDirectory::new(native.clone(), core.project_authorization);
        let publication = Publication::new(
            store.clone(),
            ReadLimits {
                max_resources: 65_536,
                max_response_bytes: BUDGET,
                max_active_reads: if core.load_profile { 64 } else { 8 },
                max_wait: if core.load_profile {
                    Duration::from_millis(250)
                } else {
                    Duration::ZERO
                },
                poll_interval: Duration::from_millis(10),
                deadline: DEADLINE,
            },
        )
        .map_err(|_| "Invalid governance read budget")?;
        let queue = JobQueue::new(
            store.clone(),
            JobLimits {
                max_pending: 64,
                max_running: if core.load_profile {
                    2 * super::load_worker::DISPATCH_SLOTS as u32
                } else {
                    4
                },
                max_request_bytes: 64 * 1024,
                lease_seconds: 300,
            },
        )
        .map_err(|_| "Invalid governance queue budget")?;
        let inventories = Inventories::default();
        let mut after = None;
        let mut bytes = 0_usize;
        loop {
            let entries = store
                .catalog_releases(after.as_deref(), 64)
                .await
                .map_err(|_| "Catalog unavailable")?;
            if entries.is_empty() {
                break;
            }
            after = entries.last().map(|r| r.id().to_owned());
            for entry in entries.iter().filter(|r| r.reviewed_origin().is_none()) {
                let document = store
                    .catalog_document(entry.id())
                    .await
                    .map_err(|_| "Catalog artifact unavailable")?
                    .ok_or("Catalog artifact missing")?;
                bytes = bytes
                    .checked_add(document.len())
                    .ok_or("Catalog size overflow")?;
                if bytes > 512 * 1024 * 1024 {
                    return Err("Catalog fixture budget exceeded".into());
                }
                if super::source::sha(document.as_bytes()) != entry.content_digest() {
                    return Err("Catalog content digest mismatch".into());
                }
                let bundle = openmis_server::model_bundle::parse(&document)
                    .map_err(|_| "Catalog contract invalid")?;
                inventories
                    .register(&bundle)
                    .map_err(|_| "Catalog inventory rejected")?;
            }
        }
        let mut references = BTreeSet::new();
        for (kind, sql) in [
            (DefinitionKind::Object, "SELECT code FROM sample_types"),
            (
                DefinitionKind::Collection,
                "SELECT code FROM experiment_types",
            ),
            (DefinitionKind::Dataset, "SELECT code FROM data_set_types"),
            (
                DefinitionKind::Vocabulary,
                "SELECT code FROM controlled_vocabularies",
            ),
            (DefinitionKind::Property, "SELECT code FROM property_types"),
        ] {
            let codes: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .fetch_all(&native)
                .await
                .map_err(|_| "Native dependency inventory unavailable")?;
            if codes.len() > 65_536 {
                return Err("Native dependency budget exceeded".into());
            }
            references.extend(codes.into_iter().map(|c| (kind, c)));
        }
        let environment = Environment {
            inventories: inventories.clone(),
            native: references,
        };
        let repositories = core
            .repositories
            .iter()
            .map(|(r, s)| {
                let semantics = match s.as_str() {
                    "bam_v0" => SourceSemantics::BamV0,
                    "native_declarations" => SourceSemantics::NativeDeclarations,
                    _ => return Err("Unregistered native source semantics"),
                };
                Ok((r.clone(), semantics))
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let source = Source::new(
            core.source_pool(base).await?,
            core.authorities.clone(),
            inventories,
        );
        Ok(Self {
            store,
            native,
            access,
            publication,
            queue,
            source,
            environment,
            repositories,
        })
    }
    pub fn policy(&self) -> Result<Policy, String> {
        RegisteredModelPolicy::new(self.environment.clone(), self.repositories.clone())
            .map_err(|_| "Invalid registered model policy".into())
    }
    pub fn verifier(&self, core: &Core) -> Result<Verifier<Source>, String> {
        Ok(Verifier::new(core.registry()?, self.source.clone()))
    }
    pub fn inspector(&self) -> Result<ModelInspector<Publication>, String> {
        ModelInspector::new(
            self.native.clone(),
            self.access.clone(),
            self.publication.clone(),
            BUDGET,
            DEADLINE,
        )
        .map_err(|_| "Invalid native inspector budget".into())
    }
    pub fn read_settings(&self) -> ReadSettings {
        ReadSettings {
            max_page_size: 200,
            max_scan: 8192,
            max_native_bytes: 8 * 1024 * 1024,
            deadline: DEADLINE,
        }
    }
    pub fn attach(
        &self,
        state: &mut Arc<openmis_server::http::ServiceState>,
        core: &Core,
    ) -> Result<(), String> {
        use openmis_server::http::ServiceState;
        ServiceState::attach_control(state, self.store.clone())?;
        ServiceState::attach_model_reads(
            state,
            ModelReadServices::new(
                self.store.clone(),
                self.access.clone(),
                ReviewMode::Fixture,
                ModelReadSettings {
                    deadline: DEADLINE,
                    max_concurrent: 2,
                    max_response_bytes: BUDGET,
                },
            )
            .map_err(|_| "Invalid model read settings")?,
        )?;
        ServiceState::attach_model_previews(
            state,
            Arc::new(
                ModelPreviewServices::new(
                    self.store.clone(),
                    self.inspector()?,
                    self.policy()?,
                    self.verifier(core)?,
                    Duration::from_secs(300),
                    DEADLINE,
                    2,
                )
                .map_err(|_| "Invalid model preview settings")?,
            ),
        )?;
        ServiceState::attach_model_queue(state, self.queue.clone())?;
        let proposals = Arc::new(
            ProposalServices::new(
                self.store.clone(),
                NativeProposalAccess::new(self.store.clone(), self.access.clone()),
                DEADLINE,
                2,
            )
            .map_err(|_| "Invalid proposal settings")?,
        );
        ServiceState::attach_proposals(
            state,
            Arc::new(
                ProposalHttpServices::new(proposals.clone(), self.verifier(core)?, 2)
                    .map_err(|_| "Invalid proposal transport settings")?,
            ),
        )?;
        let process_access = NativeProcessAccess::new(
            self.native.clone(),
            self.access.clone(),
            self.publication.clone(),
            self.read_settings(),
        )
        .map_err(|_| "Invalid process access settings")?;
        ServiceState::attach_processes(
            state,
            Arc::new(
                ProcessServices::with_previews(
                    self.store.clone(),
                    process_access,
                    proposals,
                    DEADLINE,
                    2,
                )
                .map_err(|_| "Invalid process settings")?,
            ),
        )?;
        Ok(())
    }
}
