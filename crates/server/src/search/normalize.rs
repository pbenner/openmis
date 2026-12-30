//! Schema-independent binding validation remains available during an index rebuild.
use super::*;
pub(super) struct Normalized {
    pub terms: Vec<SortTerm>,
    pub limit: u32,
    pub kinds: Vec<dto::EntityKind>,
    pub query: Option<String>,
    pub cursor: Option<String>,
    pub binding: Value,
}
impl Normalized {
    pub fn new(request: &dto::SearchRequest) -> Result<Self, Error> {
        let encoded = request.to_json().map_err(|_| Error::InvalidExpression)?;
        let mut binding: Value =
            serde_json::from_str(&encoded).map_err(|_| Error::InvalidExpression)?;
        let terms = match &request.sort {
            Presence::Missing => vec![],
            Presence::Present(values) => values
                .iter()
                .map(|v| {
                    Ok(SortTerm {
                        field: Field::parse(&v.field)?,
                        direction: match v.direction {
                            dto::SearchRequestSortItemDirection::Asc => Direction::Asc,
                            dto::SearchRequestSortItemDirection::Desc => Direction::Desc,
                        },
                    })
                })
                .collect::<Result<Vec<_>, Error>>()?,
        };
        let ordered = SortPlan::normalized_terms(terms.clone())?;
        let limit = match &request.limit {
            Presence::Missing => 50,
            Presence::Present(n) => Number::parse(&n.to_string())?
                .as_u64()
                .filter(|n| (1..=200).contains(n))
                .ok_or(Error::InvalidValue)? as u32,
        };
        let mut kinds = match &request.kinds {
            Presence::Missing => vec![
                dto::EntityKind::Spaces,
                dto::EntityKind::Projects,
                dto::EntityKind::Collections,
                dto::EntityKind::Objects,
                dto::EntityKind::Datasets,
            ],
            Presence::Present(k) => k.clone(),
        };
        kinds.sort_by_key(wire::kind_name);
        let query = match &request.query {
            Presence::Present(q) if !q.is_empty() => Some(q.clone()),
            _ => None,
        };
        let cursor = match &request.cursor {
            Presence::Present(c) => Some(c.clone()),
            Presence::Missing => None,
        };
        let object = binding.as_object_mut().ok_or(Error::InvalidExpression)?;
        object.remove("cursor");
        object.remove("query");
        if let Some(query) = &query {
            object.insert("query".into(), json!(query));
        }
        object.insert("limit".into(), json!(limit));
        object.insert("kinds".into(), json!(kinds));
        object.insert(
            "sort".into(),
            serde_json::to_value(ordered).map_err(|_| Error::InvalidSort)?,
        );
        Ok(Self {
            terms,
            limit,
            kinds,
            query,
            cursor,
            binding,
        })
    }
}
