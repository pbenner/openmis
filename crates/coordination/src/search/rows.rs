//! Parameter-bound candidate planning. Reference predicates are deliberately
//! unknown at this boundary, including under NOT: permissions can redact them.
use super::{SearchError, Stamp, valid_id, valid_kind};
use crate::control::ControlStore;
use openmis_domain::search::{
    CompiledFilter, Direction, Field, Kind, Operand, Operator, Scalar, SortPlan,
    ValidatedExpression, Value,
};
use sqlx::{Postgres, QueryBuilder, Row};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub kind: String,
    pub id: String,
    pub source_revision: String,
    pub keys: Vec<Vec<u8>>,
}
pub struct CandidateQuery<'a> {
    pub kinds: &'a [String],
    pub filter: Option<&'a CompiledFilter>,
    pub sort: &'a SortPlan,
    pub query: Option<&'a str>,
    pub after: Option<&'a Candidate>,
    pub limit: u16,
}
impl Stamp {
    // A caller cannot reuse a selective readiness observation with a query
    // whose compiled predicates or ordering require another field.
    fn covers(&self, field: &Field) -> bool {
        !matches!(field, Field::Property(_))
            || self
                .fields
                .as_ref()
                .is_none_or(|fields| fields.contains(&field.name()))
    }

    fn covers_filter(&self, node: &ValidatedExpression) -> bool {
        use ValidatedExpression::*;
        match node {
            Predicate(p, _) => self.covers(&p.field),
            All(children) | Any(children) => children.iter().all(|n| self.covers_filter(n)),
            Not(child) => self.covers_filter(child),
        }
    }
}
fn key(index: usize) -> String {
    format!("coalesce(s{index}.order_key,decode('00','hex'))")
}
fn from(q: &mut QueryBuilder<Postgres>, sort: &SortPlan) {
    q.push(" FROM openmis_control.search_record r");
    for (index, term) in sort.terms().enumerate() {
        q.push(format!(" LEFT JOIN openmis_control.search_field s{index} ON s{index}.generation=r.generation AND s{index}.kind=r.kind AND s{index}.id=r.id AND s{index}.field="));
        q.push_bind(term.field.name());
    }
}
fn where_field(q: &mut QueryBuilder<Postgres>, field: String) {
    q.push(" FROM openmis_control.search_field f WHERE f.generation=r.generation AND f.kind=r.kind AND f.id=r.id AND f.field=").push_bind(field);
}
fn comparison(operator: Operator) -> Option<&'static str> {
    match operator {
        Operator::Lt => Some("<"),
        Operator::Lte => Some("<="),
        Operator::Gt => Some(">"),
        Operator::Gte => Some(">="),
        _ => None,
    }
}

// For a single positive range the field primary key admits at most one hit
// per record. In ID order we can limit that stream before joining revisions
// and sort keys. A cursor, additional predicate or different order must be
// applied before LIMIT, so those requests use the general planner below.
fn first_range_page(
    q: &mut QueryBuilder<Postgres>,
    generation: &str,
    input: &CandidateQuery<'_>,
) -> Result<bool, SearchError> {
    let ([kind], Some(ValidatedExpression::Predicate(p, definition))) =
        (input.kinds, input.filter.map(CompiledFilter::root))
    else {
        return Ok(false);
    };
    let (Some(op), Operand::One(value)) = (comparison(p.operator), &p.operand) else {
        return Ok(false);
    };
    let mut terms = input.sort.terms();
    let term = terms.next().ok_or(SearchError::Invalid)?;
    if definition.kind == Kind::Object
        || input.after.is_some()
        || input.query.is_some_and(|text| !text.is_empty())
        || term.field != Field::Id
        || terms.next().is_some()
    {
        return Ok(false);
    }
    q.push(" JOIN (SELECT f.generation,f.kind,f.id FROM openmis_control.search_field f WHERE f.generation=")
        .push_bind(generation.to_owned())
        .push(" AND f.kind=").push_bind(kind.clone())
        .push(" AND f.field=").push_bind(p.field.name())
        .push(" AND NOT f.is_null AND f.order_key").push(op)
        .push_bind(definition.order_key(Some(value))?)
        .push(" ORDER BY f.id ")
        .push(match term.direction {
            Direction::Asc => "ASC",
            Direction::Desc => "DESC",
        })
        .push(" LIMIT ").push_bind(i64::from(input.limit))
        .push(") hit ON hit.generation=r.generation AND hit.kind=r.kind AND hit.id=r.id");
    Ok(true)
}

fn filter(
    q: &mut QueryBuilder<Postgres>,
    node: &ValidatedExpression,
    positive: bool,
) -> Result<(), SearchError> {
    use ValidatedExpression::*;
    match node {
        Not(child) => filter(q, child, !positive)?,
        All(children) | Any(children) => {
            let all = matches!(node, All(_)) == positive;
            q.push("(");
            for (i, child) in children.iter().enumerate() {
                if i > 0 {
                    q.push(if all { " AND " } else { " OR " });
                }
                filter(q, child, positive)?;
            }
            q.push(")");
        }
        Predicate(p, definition) => {
            if definition.kind == Kind::Object {
                q.push("TRUE");
                return Ok(());
            }
            if !positive {
                q.push("NOT ");
            }
            q.push("EXISTS(SELECT 1");
            where_field(q, p.field.name());
            match p.operator {
                Operator::IsNull => {
                    q.push(" AND f.is_null");
                }
                Operator::IsSet => {
                    q.push(" AND NOT f.is_null");
                }
                op => {
                    q.push(" AND NOT f.is_null AND (");
                    let values = match &p.operand {
                        Operand::One(v) => std::slice::from_ref(v),
                        Operand::Many(v) => v.as_slice(),
                        Operand::None => return Err(SearchError::Invalid),
                    };
                    for (i, v) in values.iter().enumerate() {
                        if i > 0 {
                            q.push(" OR ");
                        }
                        match op {
                            Operator::Eq | Operator::In | Operator::Ne => {
                                let equal = definition.equality_key(v)?;
                                if op != Operator::Ne {
                                    q.push("(substring(f.equality_key FROM 1 FOR 128)=")
                                        .push_bind(equal[..equal.len().min(128)].to_vec())
                                        .push(" AND f.equality_key=")
                                        .push_bind(equal)
                                        .push(")");
                                } else {
                                    q.push("f.equality_key<>").push_bind(equal);
                                }
                            }
                            Operator::Lt | Operator::Lte | Operator::Gt | Operator::Gte => {
                                q.push("f.order_key")
                                    .push(comparison(op).ok_or(SearchError::Invalid)?)
                                    .push_bind(definition.order_key(Some(v))?);
                            }
                            Operator::Contains | Operator::StartsWith => {
                                let Value::Scalar(
                                    Scalar::Text(s)
                                    | Scalar::MultilineText(s)
                                    | Scalar::Hyperlink(s)
                                    | Scalar::Xml(s),
                                ) = v
                                else {
                                    return Err(SearchError::Invalid);
                                };
                                if op == Operator::Contains {
                                    q.push("position(")
                                        .push_bind(s.as_bytes().to_vec())
                                        .push(" in f.text_value)>0");
                                } else {
                                    q.push("substring(f.text_value FROM 1 FOR ")
                                        .push_bind(s.len() as i64)
                                        .push(")=")
                                        .push_bind(s.as_bytes().to_vec());
                                }
                            }
                            _ => return Err(SearchError::Invalid),
                        }
                    }
                    q.push(")");
                }
            }
            q.push(")");
        }
    }
    Ok(())
}
fn after(
    q: &mut QueryBuilder<Postgres>,
    sort: &SortPlan,
    anchor: &Candidate,
) -> Result<(), SearchError> {
    let terms = sort.terms().collect::<Vec<_>>();
    if anchor.keys.len() != terms.len() || !valid_kind(&anchor.kind) || !valid_id(&anchor.id, 1024)
    {
        return Err(SearchError::Invalid);
    }
    q.push(" AND (");
    for i in 0..=terms.len() {
        if i > 0 {
            q.push(" OR ");
        }
        q.push("(");
        for (j, value) in anchor.keys.iter().enumerate().take(i) {
            q.push(key(j))
                .push("=")
                .push_bind(value.clone())
                .push(" AND ");
        }
        if i == terms.len() {
            q.push("r.kind>").push_bind(anchor.kind.clone());
        } else {
            q.push(key(i))
                .push(if terms[i].direction == Direction::Asc {
                    ">"
                } else {
                    "<"
                })
                .push_bind(anchor.keys[i].clone());
        }
        q.push(")");
    }
    q.push(")");
    Ok(())
}
impl ControlStore {
    pub async fn search_candidates(
        &self,
        stamp: &Stamp,
        input: CandidateQuery<'_>,
    ) -> Result<Vec<Candidate>, SearchError> {
        if !(1..=256).contains(&input.limit)
            || input.kinds.is_empty()
            || input.kinds.len() > 5
            || input.kinds.iter().any(|k| !valid_kind(k))
            || input.query.is_some_and(|s| s.len() > 4096)
            || (stamp.fields.is_some() && input.query.is_some_and(|s| !s.is_empty()))
            || input.sort.terms().any(|term| !stamp.covers(&term.field))
            || input.filter.is_some_and(|f| !stamp.covers_filter(f.root()))
        {
            return Err(SearchError::Invalid);
        }
        self.search_recheck(stamp).await?;
        let mut q = select(input.sort);
        from(&mut q, input.sort);
        let limited = first_range_page(&mut q, &stamp.generation, &input)?;
        q.push(" WHERE r.generation=")
            .push_bind(stamp.generation.clone());
        if let [kind] = input.kinds {
            q.push(" AND r.kind=").push_bind(kind.clone());
        } else {
            q.push(" AND r.kind=ANY(")
                .push_bind(input.kinds.to_vec())
                .push(")");
        }
        if let Some(f) = input.filter.filter(|_| !limited) {
            q.push(" AND ");
            filter(&mut q, f.root(), true)?;
        }
        if let Some(text) = input.query.filter(|s| !s.is_empty()) {
            // Free text searches only public scalar text fields, never private
            // reference IDs, storage paths, JSON internals or vocabulary labels.
            q.push(" AND EXISTS(SELECT 1 FROM openmis_control.search_field t WHERE t.generation=r.generation AND t.kind=r.kind AND t.id=r.id AND position(").push_bind(text.as_bytes().to_vec()).push(" in t.text_value)>0)");
        }
        if let Some(anchor) = input.after {
            after(&mut q, input.sort, anchor)?;
        }
        q.push(" ORDER BY ");
        order(&mut q, input.sort);
        q.push(" LIMIT ").push_bind(i64::from(input.limit));
        let result = fetch(self, q).await?;
        self.search_recheck(stamp).await?;
        Ok(result)
    }
    pub async fn search_anchor(
        &self,
        stamp: &Stamp,
        sort: &SortPlan,
        kind: &str,
        id: &str,
        revision: &str,
    ) -> Result<Candidate, SearchError> {
        if !valid_kind(kind)
            || !valid_id(id, 1024)
            || !valid_id(revision, 2048)
            || sort.terms().any(|term| !stamp.covers(&term.field))
        {
            return Err(SearchError::Invalid);
        }
        self.search_recheck(stamp).await?;
        let mut q = select(sort);
        from(&mut q, sort);
        q.push(" WHERE r.generation=")
            .push_bind(stamp.generation.clone())
            .push(" AND r.kind=")
            .push_bind(kind.to_owned())
            .push(" AND r.id=")
            .push_bind(id.to_owned())
            .push(" AND r.source_revision=")
            .push_bind(revision.to_owned())
            // The projected revision may still be the old one until a
            // worker applies this exact record's completed edit.
            .push(
                " AND NOT EXISTS (SELECT 1 FROM openmis_control.search_pending p WHERE p.scopes ? ",
            )
            .push_bind(format!("record:{kind}:{}:{id}", id.len()))
            .push(")");
        let row = fetch(self, q).await?.pop().ok_or(SearchError::Stale)?;
        self.search_recheck(stamp).await?;
        Ok(row)
    }
}
fn select(sort: &SortPlan) -> QueryBuilder<Postgres> {
    let mut q =
        QueryBuilder::new("WITH candidates AS (SELECT r.kind,r.id,r.source_revision,ARRAY[");
    for (i, _) in sort.terms().enumerate() {
        if i > 0 {
            q.push(",");
        }
        q.push(key(i));
    }
    q.push("]::bytea[] AS keys,row_number() OVER(ORDER BY ");
    order(&mut q, sort);
    q.push(") AS ordinal");
    q
}
fn order(q: &mut QueryBuilder<Postgres>, sort: &SortPlan) {
    for (i, term) in sort.terms().enumerate() {
        if i > 0 {
            q.push(",");
        }
        // IDs are non-null UTF-8 text with C collation. Their order keys all
        // have the same scalar prefix, so the primary key gives this order.
        if term.field == Field::Id {
            q.push("r.id");
        } else {
            q.push(key(i));
        }
        q.push(if term.direction == Direction::Asc {
            " ASC"
        } else {
            " DESC"
        });
    }
    q.push(",r.kind ASC");
}
fn statement(
    q: &mut QueryBuilder<Postgres>,
) -> sqlx::query::Query<'_, Postgres, sqlx::postgres::PgArguments> {
    q.push(") SELECT kind,id,source_revision,CASE WHEN sum(pg_column_size(keys)::bigint) OVER()<=16777216 THEN keys END AS keys FROM candidates ORDER BY ordinal");
    // A type can match one record or an entire generation. A reusable
    // PostgreSQL generic plan can join and sort the whole generation for a
    // small first page. Keep parameters bound but plan with their values.
    q.build().persistent(false)
}
async fn fetch(
    store: &ControlStore,
    mut q: QueryBuilder<Postgres>,
) -> Result<Vec<Candidate>, SearchError> {
    let mut tx = store.pool.begin().await?;
    sqlx::query("SET LOCAL statement_timeout='5s'")
        .execute(&mut *tx)
        .await?;
    let rows = statement(&mut q).fetch_all(&mut *tx).await?;
    let result = rows
        .into_iter()
        .map(|r| {
            Ok(Candidate {
                kind: r.get("kind"),
                id: r.get("id"),
                source_revision: r.get("source_revision"),
                keys: r
                    .get::<Option<Vec<Vec<u8>>>, _>("keys")
                    .ok_or(SearchError::Capacity)?,
            })
        })
        .collect();
    tx.commit().await?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmis_domain::search::Schema;
    use sqlx::Execute;

    #[test]
    fn candidate_queries_do_not_reuse_plans_across_different_filter_values() {
        let schema = Schema::new(Default::default()).unwrap();
        let sort = SortPlan::compile(vec![], &schema).unwrap();
        let mut query = select(&sort);
        from(&mut query, &sort);
        query.push(" WHERE r.kind=").push_bind("objects");
        let mut statement = statement(&mut query);
        assert!(statement.take_arguments().unwrap().is_some());
        assert!(!Execute::persistent(&statement));
    }
}
