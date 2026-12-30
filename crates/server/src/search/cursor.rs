//! Opaque shared-store cursors bind query, principal, installation and generation.
//! The checkpoint retains the last projection identity/revision, not an unbounded
//! copy of its text properties. The projection must resolve that exact revision
//! before computing the next keyset boundary; a changed anchor is stale.
use super::PreparedQuery;
use openmis_contracts::dto;
use openmis_coordination::{control::ControlStore, operation::OperationError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorError {
    Invalid,
    Stale,
    Unavailable,
    Capacity,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub kind: dto::EntityKind,
    pub id: String,
    pub source_revision: String,
}
impl Position {
    pub fn verify(&self, current: Option<&Self>) -> Result<(), CursorError> {
        if current == Some(self) {
            Ok(())
        } else {
            Err(CursorError::Stale)
        }
    }
    fn valid(&self) -> bool {
        identity(&self.id, 1024) && identity(&self.source_revision, 16_384)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    version: u32,
    generation: String,
    after: Position,
}

#[derive(Clone)]
pub struct Cursors {
    control: ControlStore,
    installation: String,
}
impl Cursors {
    /// Validate principal/query before comparing generations, even while the
    /// replacement index has no usable schema or candidate rows yet.
    pub async fn validate_pending(
        &self,
        principal: &str,
        binding: &Value,
        generation: Option<&str>,
        token: &str,
    ) -> Result<(), CursorError> {
        let value = self
            .control
            .resolve_read_cursor(principal, &scope(&self.installation, binding)?, token)
            .await
            .map_err(store_error)?;
        let checkpoint: Checkpoint =
            serde_json::from_value(value).map_err(|_| CursorError::Unavailable)?;
        if checkpoint.version != 1
            || !identity(&checkpoint.generation, 512)
            || !checkpoint.after.valid()
        {
            return Err(CursorError::Unavailable);
        }
        if generation != Some(checkpoint.generation.as_str()) {
            return Err(CursorError::Stale);
        }
        Ok(())
    }
    pub fn validate_binding(&self, binding: &Value) -> Result<(), CursorError> {
        scope(&self.installation, binding).map(|_| ())
    }
    pub fn validate_query(&self, query: &PreparedQuery) -> Result<(), CursorError> {
        scope(&self.installation, query.binding()).map(|_| ())
    }
    pub fn new(control: ControlStore, installation: String) -> Result<Self, CursorError> {
        if !identity(&installation, 512) {
            return Err(CursorError::Invalid);
        }
        Ok(Self {
            control,
            installation,
        })
    }
    pub async fn save(
        &self,
        principal: &str,
        query: &PreparedQuery,
        generation: &str,
        position: Position,
    ) -> Result<String, CursorError> {
        let scope = scope(&self.installation, query.binding())?;
        let checkpoint = checkpoint(generation, position)?;
        self.control
            .save_read_cursor(principal, &scope, &checkpoint)
            .await
            .map_err(store_error)
    }
    pub async fn restore(
        &self,
        principal: &str,
        query: &PreparedQuery,
        generation: &str,
        token: &str,
    ) -> Result<Position, CursorError> {
        self.restore_binding(principal, query.binding(), generation, token)
            .await
    }
    pub async fn restore_binding(
        &self,
        principal: &str,
        binding: &Value,
        generation: &str,
        token: &str,
    ) -> Result<Position, CursorError> {
        let scope = scope(&self.installation, binding)?;
        let checkpoint = self
            .control
            .resolve_read_cursor(principal, &scope, token)
            .await
            .map_err(store_error)?;
        decode(checkpoint, generation)
    }
}
fn scope(installation: &str, query: &Value) -> Result<Value, CursorError> {
    if !identity(installation, 512) || !query.is_object() || query.get("cursor").is_some() {
        return Err(CursorError::Invalid);
    }
    let value = json!({"route":"search_entities","installation":installation,"query":query});
    if value.to_string().len() > 8192 {
        return Err(CursorError::Capacity);
    }
    Ok(value)
}
fn checkpoint(generation: &str, after: Position) -> Result<Value, CursorError> {
    if !identity(generation, 512) || !after.valid() {
        return Err(CursorError::Invalid);
    }
    let value = serde_json::to_value(Checkpoint {
        version: 1,
        generation: generation.into(),
        after,
    })
    .map_err(|_| CursorError::Unavailable)?;
    if value.to_string().len() > 16_384 {
        return Err(CursorError::Capacity);
    }
    Ok(value)
}
fn decode(value: Value, generation: &str) -> Result<Position, CursorError> {
    if !identity(generation, 512) {
        return Err(CursorError::Invalid);
    }
    let value: Checkpoint = serde_json::from_value(value).map_err(|_| CursorError::Unavailable)?;
    if value.version != 1 || !identity(&value.generation, 512) || !value.after.valid() {
        return Err(CursorError::Unavailable);
    }
    if value.generation != generation {
        return Err(CursorError::Stale);
    }
    Ok(value.after)
}
fn identity(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.contains('\0')
}
fn store_error(error: OperationError) -> CursorError {
    match error {
        OperationError::Invalid => CursorError::Invalid,
        OperationError::Capacity => CursorError::Capacity,
        _ => CursorError::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn position() -> Position {
        Position {
            kind: dto::EntityKind::Objects,
            id: "record".into(),
            source_revision: "r1".into(),
        }
    }
    #[test]
    fn index_generation_and_anchor_revision_cannot_be_reused_after_change() {
        let saved = checkpoint("generation-1", position()).unwrap();
        assert_eq!(decode(saved.clone(), "generation-1").unwrap(), position());
        assert_eq!(decode(saved, "generation-2"), Err(CursorError::Stale));
        assert_eq!(position().verify(None), Err(CursorError::Stale));
        let mut changed = position();
        changed.source_revision = "r2".into();
        assert_eq!(position().verify(Some(&changed)), Err(CursorError::Stale));
        assert!(position().verify(Some(&position())).is_ok());
    }
    #[test]
    fn cursor_scope_retains_all_query_options_and_installation() {
        let base = json!({"filter":{"kind":"predicate","field":"code","operator":"is_set"},"limit":50,"kinds":["objects"],"sort":[],"query":"a"});
        let original = scope("first", &base).unwrap();
        assert_ne!(original, scope("second", &base).unwrap());
        for field in ["filter", "limit", "kinds", "sort", "query"] {
            let mut changed = base.clone();
            changed[field] = Value::Null;
            assert_ne!(original, scope("first", &changed).unwrap());
        }
        assert!(scope("first", &json!({"cursor":"opaque"})).is_err());
    }
    #[test]
    fn malformed_or_future_checkpoints_do_not_guess_a_resume_position() {
        let good = checkpoint("g1", position()).unwrap();
        for field in ["version", "generation", "after"] {
            let mut invalid = good.clone();
            invalid[field] = json!(false);
            assert_eq!(decode(invalid, "g1"), Err(CursorError::Unavailable));
        }
        let mut future = good;
        future["version"] = json!(2);
        assert_eq!(decode(future, "g1"), Err(CursorError::Unavailable));
    }
}
