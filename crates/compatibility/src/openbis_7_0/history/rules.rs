//! The release's rewrite rules are the history writer. Verify their presence,
//! enabled state and exact definitions before admitting or preparing a mutation.
use crate::openbis_7_0::mutations::MutationError;
use serde_json::Value;
use sqlx::{PgConnection, Row};
use std::sync::OnceLock;
const SELECT: &str = "SELECT c.relname AS relation,r.rulename AS name,r.ev_enabled::text AS enabled,pg_get_ruledef(r.oid,false) AS definition FROM pg_rewrite r JOIN pg_class c ON c.oid=r.ev_class JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='public' AND r.rulename<>'_RETURN' AND pg_get_ruledef(r.oid,false) LIKE '%_history%' ORDER BY c.relname,r.rulename";
fn expected() -> &'static Vec<Value> {
    static RULES: OnceLock<Vec<Value>> = OnceLock::new();
    RULES.get_or_init(|| {
        serde_json::from_str(include_str!("rules.json"))
            .expect("Bundled native rule catalog must parse")
    })
}
fn validate(rows: &[Value]) -> Result<(), MutationError> {
    if rows != expected() {
        Err(MutationError::Unsupported)
    } else {
        Ok(())
    }
}
pub async fn verify_in(c: &mut PgConnection) -> Result<(), MutationError> {
    let size=sqlx::query(sqlx::AssertSqlSafe(format!("SELECT count(*)::bigint AS n,coalesce(sum(octet_length(definition)),0)::bigint AS bytes FROM ({SELECT}) rules"))).fetch_one(&mut *c).await.map_err(|_|MutationError::Unavailable)?;
    if size.get::<i64, _>("n") != expected().len() as i64 || size.get::<i64, _>("bytes") > 1_048_576
    {
        return Err(MutationError::Unsupported);
    }
    let rows: Vec<Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT to_jsonb(rules) FROM ({SELECT}) rules"
    )))
    .fetch_all(c)
    .await
    .map_err(|_| MutationError::Unavailable)?;
    validate(&rows)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn altered_disabled_missing_or_extra_history_rules_reject_writes() {
        assert_eq!(expected().len(), 53);
        assert!(validate(expected()).is_ok());
        let mut rows = expected().clone();
        rows.pop();
        assert_eq!(validate(&rows), Err(MutationError::Unsupported));
        let mut rows = expected().clone();
        rows[0]["enabled"] = Value::String("D".into());
        assert_eq!(validate(&rows), Err(MutationError::Unsupported));
        let mut rows = expected().clone();
        rows[0]["definition"] = Value::String("changed rule".into());
        assert_eq!(validate(&rows), Err(MutationError::Unsupported));
        let mut rows = expected().clone();
        rows.push(rows[0].clone());
        assert_eq!(validate(&rows), Err(MutationError::Unsupported));
    }
}
