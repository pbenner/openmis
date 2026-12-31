//! Search boundary conversion and opaque continuation. Canonical readers still
//! own permission checks; a projection must never become an access authority.
pub mod cursor;
mod normalize;
pub mod projection;
mod service;
pub use service::{SearchFailure, SearchServices, SearchView};
pub mod wire;
use openmis_contracts::{Wire, dto, values::Presence};
use openmis_domain::search::{
    CompiledFilter, Direction, Error, Field, Number, Schema, SortPlan, SortTerm,
};
use serde_json::{Value, json};

pub struct PreparedQuery {
    pub filter: Option<CompiledFilter>,
    pub sort: SortPlan,
    pub limit: u32,
    pub kinds: Vec<dto::EntityKind>,
    pub query: Option<String>,
    pub cursor: Option<String>,
    binding: Value,
}
impl PreparedQuery {
    /// Free text can inspect any property. Typed predicates, including those
    /// under NOT, and explicit ordering have a finite set of dependencies.
    fn properties(request: &dto::SearchRequest) -> Option<Vec<String>> {
        use std::collections::BTreeSet;
        if matches!(&request.query, Presence::Present(text) if !text.is_empty()) {
            return None;
        }
        let mut fields = BTreeSet::new();
        if let Presence::Present(terms) = &request.sort {
            fields.extend(terms.iter().map(|term| term.field.clone()));
        }
        if let Presence::Present(root) = &request.filter {
            let mut pending: Vec<&dto::FilterExpression> = vec![root];
            while let Some(node) = pending.pop() {
                match node {
                    dto::FilterExpression::Variant1(p) => {
                        fields.insert(p.field.clone());
                    }
                    dto::FilterExpression::Variant2(group) => pending.extend(group.filters.iter()),
                    dto::FilterExpression::Variant3(negation) => pending.push(&negation.filter),
                }
            }
        }
        Some(
            fields
                .into_iter()
                .filter(|name| name.starts_with("property:"))
                .collect(),
        )
    }

    pub fn matches(&self, record: &openmis_domain::search::Record) -> Result<bool, Error> {
        use openmis_domain::search::{Scalar, Value as SearchValue};
        if let Some(filter) = &self.filter
            && !filter.matches(record)?
        {
            return Ok(false);
        }
        let Some(query) = &self.query else {
            return Ok(true);
        };
        Ok(record.id.contains(query) || record.fields().values().any(|v| {
            matches!(v, SearchValue::Scalar(Scalar::Text(s)|Scalar::MultilineText(s)|Scalar::Hyperlink(s)|Scalar::Xml(s)) if s.contains(query))
        }))
    }
    pub fn new(request: &dto::SearchRequest, schema: &Schema) -> Result<Self, Error> {
        let normalized = normalize::Normalized::new(request)?;
        let filter = match &request.filter {
            Presence::Missing => None,
            Presence::Present(f) => Some(CompiledFilter::compile(wire::expression(f)?, schema)?),
        };
        Ok(Self {
            filter,
            sort: SortPlan::compile(normalized.terms, schema)?,
            limit: normalized.limit,
            kinds: normalized.kinds,
            query: normalized.query,
            cursor: normalized.cursor,
            binding: normalized.binding,
        })
    }
    pub fn request_binding(request: &dto::SearchRequest) -> Result<Value, Error> {
        Ok(normalize::Normalized::new(request)?.binding)
    }
    /// Internal normalized query, without the caller's continuation token.
    pub fn binding(&self) -> &Value {
        &self.binding
    }
}

#[cfg(test)]
mod tests;
