//! Presentation of immutable supplied definitions. No native installation,
//! source approval, or domain validation is inferred from catalog availability.
use openmis_contracts::{bundle as b, dto};
use std::sync::Arc;

mod index;
mod inspect;
pub use index::{CatalogIndex, DefinitionRow, DefinitionWindow};
pub use inspect::Inspection;

/// A bounded number of DOM rows, independent of the source artifact's size.
pub const DEFINITION_PAGE_SIZE: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Types,
    Properties,
    Assignments,
    Vocabularies,
    Terms,
    Behaviors,
}
impl Category {
    pub const ALL: [Self; 6] = [
        Self::Types,
        Self::Properties,
        Self::Assignments,
        Self::Vocabularies,
        Self::Terms,
        Self::Behaviors,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Self::Types => "entityTypes",
            Self::Properties => "propertyDefinitions",
            Self::Assignments => "propertyAssignments",
            Self::Vocabularies => "vocabularies",
            Self::Terms => "vocabularyTerms",
            Self::Behaviors => "behaviorReferences",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Types => "Types",
            Self::Properties => "Properties",
            Self::Assignments => "Property assignments",
            Self::Vocabularies => "Vocabularies",
            Self::Terms => "Vocabulary terms",
            Self::Behaviors => "Behaviors",
        }
    }
    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|category| category.id() == id)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub category: Category,
    pub index: usize,
}
#[derive(Debug, Clone, PartialEq)]
pub enum Focus {
    Assignments(b::EntityTypeRef),
    Terms(b::DefinitionRef),
    Property(b::DefinitionRef),
    Vocabulary(b::DefinitionRef),
    Type(b::EntityTypeRef),
}
impl Focus {
    pub fn category(&self) -> Category {
        match self {
            Self::Assignments(_) => Category::Assignments,
            Self::Terms(_) => Category::Terms,
            Self::Property(_) => Category::Properties,
            Self::Vocabulary(_) => Category::Vocabularies,
            Self::Type(_) => Category::Types,
        }
    }
    pub fn label(&self) -> String {
        match self {
            Self::Assignments(r) | Self::Type(r) => entity_ref(r),
            Self::Terms(r) | Self::Property(r) | Self::Vocabulary(r) => definition_ref(r),
        }
    }
}
pub fn release_link(id: &str) -> String {
    format!(
        "/schemata/{}",
        percent_encoding::utf8_percent_encode(id, percent_encoding::NON_ALPHANUMERIC)
    )
}
pub fn source_link(source: &str) -> Option<String> {
    let url = url::Url::parse(source).ok()?;
    (url.scheme() == "https"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.into())
}
pub fn availability(entry: &dto::SchemaCatalogEntry) -> &'static str {
    use dto::SchemaCatalogEntryAvailability::*;
    match entry.availability {
        Available => "Available to inspect",
        Active => "Active",
        Blocked => "Blocked",
        Withdrawn => "Withdrawn",
    }
}
pub fn approval(entry: &dto::SchemaCatalogEntry) -> &'static str {
    match entry.approval_basis {
        dto::SchemaCatalogEntryApprovalBasis::UpstreamRelease => "Supplied upstream release",
        dto::SchemaCatalogEntryApprovalBasis::VerifiedMaintainerReview => "Verified source review",
    }
}
pub fn definition_ref(r: &b::DefinitionRef) -> String {
    format!("{} / {}", r.namespace.0, r.code.0)
}
pub fn entity_ref(r: &b::EntityTypeRef) -> String {
    format!("{} / {} / {}", kind(&r.kind), r.namespace.0, r.code.0)
}
pub fn kind(kind: &b::EntityTypeRefKind) -> &'static str {
    match kind {
        b::EntityTypeRefKind::Object => "Object",
        b::EntityTypeRefKind::Collection => "Collection",
        b::EntityTypeRefKind::Dataset => "Dataset",
    }
}

pub type Release = Arc<dto::SchemaCatalogRelease>;
