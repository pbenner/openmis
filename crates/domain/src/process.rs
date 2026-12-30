//! Research workflow composition. Metadata stays in immutable source releases;
//! these definitions do not execute or schedule research steps.
mod index;
use crate::{
    catalog::CatalogRelease,
    metadata::bundle::{
        EntityType, EntityTypeRefKind, ModelBundle, PropertyAssignment, PropertyDefinition,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TypeKind {
    Collections,
    Objects,
    Datasets,
}
impl From<&EntityTypeRefKind> for TypeKind {
    fn from(kind: &EntityTypeRefKind) -> Self {
        match kind {
            EntityTypeRefKind::Collection => Self::Collections,
            EntityTypeRefKind::Object => Self::Objects,
            EntityTypeRefKind::Dataset => Self::Datasets,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypeRef {
    pub schema_release_id: String,
    pub kind: TypeKind,
    pub type_code: String,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropertyRef {
    pub r#type: TypeRef,
    pub property_code: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessStep {
    pub id: String,
    pub title: String,
    pub instructions: String,
    pub responsible_roles: Vec<String>,
    pub inputs: Vec<TypeRef>,
    pub outputs: Vec<TypeRef>,
    pub required_properties: Vec<PropertyRef>,
    pub depends_on: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    pub kind: String,
    pub id: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessDraft {
    pub name: String,
    pub purpose: String,
    pub workspace: Workspace,
    pub schema_release_ids: Vec<String>,
    pub proposal_ids: Vec<String>,
    pub steps: Vec<ProcessStep>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessState {
    Draft,
    Published,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessDefinition {
    pub id: String,
    pub revision: String,
    pub state: ProcessState,
    pub published_revision: Option<String>,
    pub draft: ProcessDraft,
    pub author_id: String,
    pub updated_at_unix_micros: i64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessError {
    Invalid,
    Budget,
    Duplicate,
    Graph,
    MissingRelease,
    MissingType,
    MissingProperty,
    AmbiguousDefinition,
    PendingProposal,
}
#[derive(Clone, Copy)]
pub struct CatalogSelection<'a> {
    pub release: &'a CatalogRelease,
    pub bundle: &'a ModelBundle,
}
/// Implemented by the trusted catalog service, never by client-provided approval
/// fields. The selected artifact has already passed source and contract checks.
pub trait CatalogResolver {
    fn approved_release(&self, id: &str) -> Option<CatalogSelection<'_>>;
    /// Optional draft overlay from an authorized proposal reader. The approved
    /// base identity stays pinned; this candidate can never satisfy publication.
    fn pending_release(&self, _proposal: &str, _base: &str) -> Option<&ModelBundle> {
        None
    }
}

pub struct ResolvedProperty<'a> {
    pub definition: &'a PropertyDefinition,
    pub assignment: &'a PropertyAssignment,
    pub required: bool,
}
pub struct ResolvedType<'a> {
    pub binding: TypeRef,
    pub definition: &'a EntityType,
    pub properties: Vec<ResolvedProperty<'a>>,
}
pub struct ResolvedNode<'a> {
    pub id: String,
    pub bindings: Vec<ResolvedType<'a>>,
}
pub struct DataModel<'a> {
    pub catalog: Vec<&'a CatalogRelease>,
    pub nodes: Vec<ResolvedNode<'a>>,
    /// Preview only; these IDs grant no binding, publication or data-entry rights.
    pub pending_proposals: Vec<String>,
}
fn identifier(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && !s.chars().any(|c| c.is_control())
}
fn unique<T: Ord>(values: impl IntoIterator<Item = T>) -> Result<(), ProcessError> {
    let mut seen = BTreeSet::new();
    for value in values {
        if !seen.insert(value) {
            return Err(ProcessError::Duplicate);
        }
    }
    Ok(())
}
impl ProcessDraft {
    pub fn validate_graph(&self) -> Result<(), ProcessError> {
        if self.steps.is_empty()
            || self.schema_release_ids.is_empty()
            || !identifier(&self.name)
            || !identifier(&self.workspace.id)
            || !matches!(self.workspace.kind.as_str(), "spaces" | "projects")
        {
            return Err(ProcessError::Invalid);
        }
        if self.steps.len() > 512
            || self.schema_release_ids.len() > 64
            || self.proposal_ids.len() > 64
            || self.purpose.len() > 65_536
        {
            return Err(ProcessError::Budget);
        }
        unique(&self.schema_release_ids)?;
        unique(&self.proposal_ids)?;
        if self
            .schema_release_ids
            .iter()
            .chain(&self.proposal_ids)
            .any(|s| !identifier(s))
        {
            return Err(ProcessError::Invalid);
        }
        let mut indegree = BTreeMap::new();
        let mut successors: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut edges = 0;
        let mut bindings = 0;
        for step in &self.steps {
            if !identifier(&step.id)
                || !identifier(&step.title)
                || step.responsible_roles.iter().any(|r| !identifier(r))
            {
                return Err(ProcessError::Invalid);
            }
            if step.instructions.len() > 65_536 || step.responsible_roles.len() > 64 {
                return Err(ProcessError::Budget);
            }
            unique(&step.responsible_roles)?;
            unique(&step.inputs)?;
            unique(&step.outputs)?;
            unique(&step.required_properties)?;
            unique(&step.depends_on)?;
            if indegree
                .insert(step.id.as_str(), step.depends_on.len())
                .is_some()
            {
                return Err(ProcessError::Duplicate);
            }
            edges += step.depends_on.len();
            bindings += step.inputs.len() + step.outputs.len() + step.required_properties.len();
            if edges > 4096 || bindings > 4096 {
                return Err(ProcessError::Budget);
            }
            for binding in step
                .inputs
                .iter()
                .chain(&step.outputs)
                .chain(step.required_properties.iter().map(|r| &r.r#type))
            {
                if !identifier(&binding.schema_release_id) || !identifier(&binding.type_code) {
                    return Err(ProcessError::Invalid);
                }
            }
            if step
                .required_properties
                .iter()
                .any(|r| !identifier(&r.property_code))
            {
                return Err(ProcessError::Invalid);
            }
        }
        for step in &self.steps {
            for predecessor in &step.depends_on {
                if !indegree.contains_key(predecessor.as_str()) {
                    return Err(ProcessError::Graph);
                }
                successors.entry(predecessor).or_default().push(&step.id);
            }
        }
        // Iterative graph traversal bounds stack use even for adversarial drafts.
        let mut ready: VecDeque<_> = indegree
            .iter()
            .filter(|(_, count)| **count == 0)
            .map(|(id, _)| *id)
            .collect();
        let mut visited = 0;
        while let Some(node) = ready.pop_front() {
            visited += 1;
            if let Some(children) = successors.get(node) {
                for child in children {
                    let count = indegree.get_mut(child).ok_or(ProcessError::Graph)?;
                    *count -= 1;
                    if *count == 0 {
                        ready.push_back(child);
                    }
                }
            }
        }
        if visited != self.steps.len() {
            return Err(ProcessError::Graph);
        }
        if serde_json::to_vec(self)
            .map_err(|_| ProcessError::Invalid)?
            .len()
            > 4 * 1024 * 1024
        {
            return Err(ProcessError::Budget);
        }
        Ok(())
    }
}

/// Bind all nodes to the exact selected releases. Source constraints remain
/// attached even when a step requests no additional mandatory fields.
pub fn compose<'a>(
    draft: &ProcessDraft,
    resolver: &'a impl CatalogResolver,
    publication: bool,
) -> Result<DataModel<'a>, ProcessError> {
    draft.validate_graph()?;
    if publication && !draft.proposal_ids.is_empty() {
        return Err(ProcessError::PendingProposal);
    }
    let mut selected = BTreeMap::new();
    let mut packages = BTreeSet::new();
    let mut count = 0;
    for id in &draft.schema_release_ids {
        let mut entry = resolver
            .approved_release(id)
            .ok_or(ProcessError::MissingRelease)?;
        if entry.release.id() != id
            || entry.release.package_id() != entry.bundle.package.id.0
            || entry.release.generation() != entry.bundle.package.generation
            || entry.release.version() != entry.bundle.package.version
        {
            return Err(ProcessError::MissingRelease);
        }
        if !packages.insert((entry.release.package_id(), entry.release.generation())) {
            return Err(ProcessError::AmbiguousDefinition);
        }
        if !publication {
            let mut candidates = draft
                .proposal_ids
                .iter()
                .filter_map(|proposal| resolver.pending_release(proposal, id));
            if let Some(candidate) = candidates.next() {
                if candidates.next().is_some() {
                    return Err(ProcessError::AmbiguousDefinition);
                }
                entry.bundle = candidate;
            }
        }
        count += entry.bundle.definitions.entity_types.len()
            + entry.bundle.definitions.property_definitions.len()
            + entry.bundle.definitions.property_assignments.len();
        if count > 65_536 {
            return Err(ProcessError::Budget);
        }
        selected.insert(id.as_str(), entry);
    }
    let index = index::Index::new(selected.values().copied());
    let mut nodes = Vec::new();
    let mut resolved_count = 0;
    for node in &draft.steps {
        let references: BTreeSet<_> = node
            .inputs
            .iter()
            .chain(&node.outputs)
            .chain(node.required_properties.iter().map(|p| &p.r#type))
            .collect();
        let mut bindings = Vec::new();
        for binding in references {
            if !selected.contains_key(binding.schema_release_id.as_str()) {
                return Err(ProcessError::MissingRelease);
            }
            let definition = index.entity(binding)?;
            let effective: BTreeSet<_> = definition
                .ancestry
                .effective_assignments
                .iter()
                .map(|id| id.0.as_str())
                .collect();
            if effective.len() != definition.ancestry.effective_assignments.len() {
                return Err(ProcessError::AmbiguousDefinition);
            }
            let required: BTreeSet<_> = node
                .required_properties
                .iter()
                .filter(|p| &p.r#type == binding)
                .map(|p| p.property_code.as_str())
                .collect();
            let mut found = BTreeSet::new();
            let mut properties = Vec::new();
            for assignment in index.assignments(&binding.schema_release_id, &definition.r#ref) {
                if !effective.contains(assignment.id.0.as_str())
                    || !found.insert(assignment.property.code.0.as_str())
                {
                    return Err(ProcessError::AmbiguousDefinition);
                }
                let property = index.property(assignment)?;
                properties.push(ResolvedProperty {
                    definition: property,
                    assignment,
                    required: assignment.required
                        || required.contains(property.r#ref.code.0.as_str()),
                });
                resolved_count += 1;
                if resolved_count > 65_536 {
                    return Err(ProcessError::Budget);
                }
            }
            if found.len() != definition.ancestry.effective_assignments.len()
                || !required.is_subset(&found)
            {
                return Err(ProcessError::MissingProperty);
            }
            bindings.push(ResolvedType {
                binding: binding.clone(),
                definition,
                properties,
            });
        }
        nodes.push(ResolvedNode {
            id: node.id.clone(),
            bindings,
        });
    }
    Ok(DataModel {
        catalog: draft
            .schema_release_ids
            .iter()
            .map(|id| selected[id.as_str()].release)
            .collect(),
        nodes,
        pending_proposals: draft.proposal_ids.clone(),
    })
}

/// Complete logical data model for one immutable published process revision.
pub struct PublishedDataModel<'a> {
    pub process: &'a ProcessDefinition,
    pub metadata: DataModel<'a>,
}
pub fn resolve_published<'a>(
    process: &'a ProcessDefinition,
    resolver: &'a impl CatalogResolver,
) -> Result<PublishedDataModel<'a>, ProcessError> {
    if process.state != ProcessState::Published
        || process.published_revision.as_deref() != Some(&process.revision)
    {
        return Err(ProcessError::Invalid);
    }
    Ok(PublishedDataModel {
        process,
        metadata: compose(&process.draft, resolver, true)?,
    })
}
