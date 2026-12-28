//! Read-only compatibility assessment. Profiles and observations are trusted
//! operator/release inputs, never fields accepted by the public assessment API.
//! A compatible report is not an ownership lease or permission to admit writes.
mod behaviors;
pub mod catalog;
mod types;
pub use behaviors::inspect_in as required_behaviors_in;
use std::collections::BTreeSet;
pub use types::*;

impl Assessment {
    pub fn evaluate(
        profile: &Profile,
        observed: &InstallationObservation,
    ) -> Result<Self, AssessmentError> {
        profile.validate()?;
        observed.validate()?;
        let mut report = Self {
            state: AssessmentState::Incomplete,
            release: profile.release.clone(),
            release_bundle_sha256: Some(observed.artifacts.bundle_sha256.clone()),
            source_commit: observed.source.as_ref().map(|s| s.commit.clone()),
            issues: vec![],
            certified_capabilities: BTreeSet::new(),
            qualification_scope: profile.qualification_scope,
        };
        if profile.adapter_revision != observed.adapter_revision {
            report.mismatch("adapter-version","adapter","The running adapter differs from the revision covered by the profile.","Run acceptance for the current adapter and publish the matching profile before certification.");
        }
        if profile.artifacts != observed.artifacts {
            report.mismatch("release-artifact","release","The verified release, installer, server or source-inventory digest differs from the selected profile.","Select the profile for the installed artifact or restore the verified release; preserve existing data.");
        }
        if profile.runtime != observed.runtime {
            report.mismatch("runtime","runtime","The observed build, Java/PostgreSQL runtime or image identity differs from the tested profile.","Use the tested runtime pairing or qualify a separate profile without bypassing version checks.");
        }
        if let (Some(expected), Some(actual)) = (&profile.source, &observed.source)
            && expected.commit != actual.commit
        {
            report.mismatch("known-source-contradiction","source","Verified source/build associations conflict.","Resolve the contradictory provenance using artifact-linked evidence; an upstream tag alone is insufficient.");
        }
        if observed
            .source
            .as_ref()
            .is_some_and(|s| s.bundle_sha256 != observed.artifacts.bundle_sha256)
        {
            report.mismatch("known-source-contradiction","source","Source evidence is associated with a different release artifact.","Supply the verified association for this exact installed artifact, or leave the unverified source commit null.");
        }
        for (name, expected) in &profile.databases {
            let Some(actual) = observed.databases.get(name) else {
                report.missing(
                    "missing-evidence",
                    name,
                    "A required database was not inspected.",
                    "Inspect every configured legacy participant with the read-only collector.",
                );
                continue;
            };
            if actual.configured_database != actual.observed_database
                || actual.configured_cluster != actual.observed_cluster
            {
                report.mismatch("database-identity",name,"The connected database or cluster differs from its explicit binding.","Correct the participant binding and repeat inspection; do not migrate or replace database contents.");
            }
            if actual.postgresql_version != profile.runtime.postgresql_version {
                report.mismatch(
                    "runtime",
                    name,
                    "The database runtime differs from the tested PostgreSQL version.",
                    "Use or qualify the observed runtime before activating this profile.",
                );
            }
            if actual.revision != expected.revision {
                report.mismatch("schema-version",name,"Native migration/version records differ from the selected revision.","Select a verified profile for this revision; inspection does not upgrade the native schema.");
            }
            for (category, fingerprint) in &expected.catalog {
                match actual.catalog.get(category){
                    None=>report.missing("missing-evidence",&format!("{name}:{category}"),"A required schema category was not inspected.","Repeat the complete bounded catalog inspection."),
                    Some(value) if value!=fingerprint=>report.mismatch("extra-native-object",&format!("{name}:{category}"),"Native schema objects or migration definitions differ from the verified inventory.","Review the changed objects and qualify a separate profile; preserve them unchanged during assessment."),
                    _=>{},
                }
            }
            for category in actual
                .catalog
                .keys()
                .filter(|k| !expected.catalog.contains_key(*k))
            {
                report.mismatch(
                    "extra-native-object",
                    &format!("{name}:{category}"),
                    "An unverified schema category is present.",
                    "Inventory and qualify the additional native objects before activation.",
                );
            }
            if !actual.residual_materials.is_empty() {
                report.mismatch("residual-materials",name,"Residual pre-7.x material state is present.","Preserve it untouched and resolve the native migration state outside this assessment.");
            }
        }
        for name in observed
            .databases
            .keys()
            .filter(|k| !profile.databases.contains_key(*k))
        {
            report.mismatch("required-service",name,"An additional legacy database has no supported participant profile.","Qualify its schema and service behavior and include it in coordination before takeover.");
        }
        for (service, digest) in &profile.required_services {
            match observed.services.get(service) {
                None=>report.mismatch("required-service",service,"A required native data service is not configured or could not be verified.","Verify its installed artifact, configuration and required behavior before takeover."),
                Some(e) if &e.artifact_sha256!=digest=>report.mismatch("release-artifact",service,"A required service artifact differs from the pinned release.","Restore the verified service artifact or qualify the different build."),
                _=>{},
            }
        }
        for service in observed
            .services
            .keys()
            .filter(|k| !profile.required_services.contains_key(*k))
        {
            report.mismatch("required-service",service,"An additional enabled service lacks verified behavior.","Inventory the service and its database/filesystem effects and qualify it before takeover.");
        }
        if observed.stores.is_empty() {
            report.missing("missing-evidence","storage","No committed datastore/share identity was inspected.","Inspect configured storage roots, registered UUIDs and shares before claiming compatibility.");
        }
        let mut codes = BTreeSet::new();
        for store in &observed.stores {
            if !codes.insert(&store.code)
                || store.configured_uuid != store.observed_uuid
                || store.configured_shares != store.observed_shares
            {
                report.mismatch(
                    "storage-identity",
                    &store.code,
                    "Registered storage UUID/share identity does not match the explicit binding.",
                    "Correct or verify the storage binding without rewriting native locators.",
                );
            }
            if !store.root_identity_verified || !store.layout_verified {
                report.missing(
                    "missing-evidence",
                    &store.code,
                    "Committed root identity or layout has not been verified.",
                    "Run the bounded storage inspection against the configured root capability.",
                );
            }
        }
        if let Some(main) = observed.databases.get("main") {
            for (code, uuid) in &main.registered_stores {
                match observed.stores.iter().find(|s|&s.code==code) {
                    None=>report.missing("missing-evidence",code,"A registered native datastore has no inspected root/share binding.","Inspect every registered datastore and qualify its layout before activation."),
                    Some(store) if &store.observed_uuid!=uuid=>report.mismatch("storage-identity",code,"Storage inspection disagrees with the datastore UUID observed in the native database.","Repeat the database and storage inspection against the same configured installation."),
                    _=>{},
                }
            }
            for store in observed
                .stores
                .iter()
                .filter(|s| !main.registered_stores.contains_key(&s.code))
            {
                report.mismatch(
                    "storage-identity",
                    &store.code,
                    "A bound storage root has no matching registered native datastore.",
                    "Correct the explicit datastore binding without changing native identifiers.",
                );
            }
        }
        for behavior in observed
            .required_behaviors
            .difference(&profile.supported_behaviors)
        {
            report.mismatch("unimplemented-behavior",behavior,"Required native behavior has no verified Rust equivalent in this profile.","Implement and differentially verify the exact behavior before enabling affected operations; do not bypass the rule.");
        }
        for (database, native) in &observed.databases {
            for behavior in native
                .required_behaviors
                .difference(&profile.supported_behaviors)
            {
                report.mismatch("unimplemented-behavior",&format!("{database}:{behavior}"),"An assigned native datatype, validator, managed property or generation rule has no verified equivalent.","Implement and verify this exact required behavior before enabling writes; preserve the native definitions.");
            }
        }
        for case in &profile.required_acceptance {
            let valid = profile.acceptance.get(case).is_some_and(|r| {
                r.passed
                    && r.adapter_revision == profile.adapter_revision
                    && r.bundle_sha256 == profile.artifacts.bundle_sha256
                    && r.schema_revision == profile.schema_revision
            });
            if !valid {
                report.missing("acceptance-evidence",case,"Required differential, round-trip or recovery evidence is missing or stale.","Run the required acceptance case for this exact adapter and profile, then publish its verified release manifest.");
            }
        }
        report.state = if report.issues.iter().any(|i| i.kind == IssueKind::Mismatch) {
            AssessmentState::Incompatible
        } else if report.issues.is_empty() {
            AssessmentState::Compatible
        } else {
            AssessmentState::Incomplete
        };
        if report.state == AssessmentState::Compatible {
            report.certified_capabilities = profile.certified_capabilities.clone();
        }
        Ok(report)
    }
    fn mismatch(&mut self, category: &str, resource: &str, description: &str, remediation: &str) {
        self.issue(
            IssueKind::Mismatch,
            category,
            resource,
            description,
            remediation,
        );
    }
    fn missing(&mut self, category: &str, resource: &str, description: &str, remediation: &str) {
        self.issue(
            IssueKind::MissingEvidence,
            category,
            resource,
            description,
            remediation,
        );
    }
    fn issue(
        &mut self,
        kind: IssueKind,
        category: &str,
        resource: &str,
        description: &str,
        remediation: &str,
    ) {
        self.issues.push(AssessmentIssue {
            kind,
            category: category.into(),
            resource: resource.into(),
            description: description.into(),
            remediation: remediation.into(),
        });
    }
}
