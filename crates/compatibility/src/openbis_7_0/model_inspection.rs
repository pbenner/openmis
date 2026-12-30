//! Read-only native impact inspection inside the caller's authorized snapshot.
//! The caller holds publication/ownership permits; commit repeats these checks
//! under native locks. An inspection never authorizes or performs activation.
pub mod guidance;
mod impact;
mod reader;
mod references;
pub use reader::ModelInspector;
mod revision;
mod snapshot;
use super::records::ReadError;
use openmis_domain::metadata::preview::{
    DefinitionKey, NativeState, Observation, TargetDefinition,
};
use sqlx::PgConnection;
use std::collections::{BTreeMap, BTreeSet};

pub use revision::revision_in;
/// Internal mutation planning lookup, under the same retained definition locks
/// as impact inspection. Technical IDs never become client-selected write keys.
pub(crate) async fn identities_in(
    connection: &mut PgConnection,
    keys: &[DefinitionKey],
    max_bytes: usize,
) -> Result<BTreeMap<DefinitionKey, i64>, ReadError> {
    let keys = keys.iter().collect();
    Ok(snapshot::load(connection, &keys, max_bytes)
        .await?
        .into_iter()
        .filter_map(|(key, cell)| cell.id.map(|id| (key, id)))
        .collect())
}
pub async fn inspect_in(
    connection: &mut PgConnection,
    desired: &[TargetDefinition],
    managed: &[DefinitionKey],
    max_bytes: usize,
) -> Result<NativeState, ReadError> {
    if !(1024..=64 * 1024 * 1024).contains(&max_bytes)
        || desired.len() > 65_536
        || managed.len() > 65_536
    {
        return Err(ReadError::Capacity);
    }
    let wanted: BTreeMap<_, _> = desired.iter().map(|d| (&d.key, d)).collect();
    if wanted.len() != desired.len()
        || managed.iter().collect::<BTreeSet<_>>().len() != managed.len()
    {
        return Err(ReadError::Invalid);
    }
    let keys: BTreeSet<_> = wanted.keys().copied().chain(managed).collect();
    if keys.len() > 65_536
        || serde_json::to_vec(desired)
            .map_err(|_| ReadError::Invalid)?
            .len()
            > max_bytes
    {
        return Err(ReadError::Capacity);
    }
    for key in &keys {
        if key.code.is_empty()
            || key.code.len() > 512
            || key.code.contains('\0')
            || key
                .owner
                .as_ref()
                .is_some_and(|s| s.len() > 1024 || s.contains('\0'))
        {
            return Err(ReadError::Invalid);
        }
    }
    let revision = revision_in(connection, max_bytes).await?;
    let cells = snapshot::load(connection, &keys, max_bytes).await?;
    let mut missing = references::missing(connection, desired, max_bytes).await?;
    let mut observations = Vec::new();
    for key in keys {
        let cell = cells.get(key).ok_or(ReadError::Unavailable)?;
        let requested = wanted.get(key).copied();
        let mut current = cell.current.clone();
        if let (Some(current), Some(requested)) = (&mut current, requested) {
            // Unspecified source ordering/flags preserve native values. The
            // model revision still includes their exact underlying row bytes.
            for name in ["ordinal", "unique", "internal"] {
                if requested
                    .native
                    .get(name)
                    .is_some_and(serde_json::Value::is_null)
                    && current.native.get(name).is_some()
                {
                    current.native[name] = serde_json::Value::Null;
                }
            }
        }
        let counts = impact::counts(connection, key, cell, requested.is_none()).await?;
        let changed = current.as_ref() != requested;
        let mut blockers = missing.remove(key).unwrap_or_default();
        if changed
            && key.kind == openmis_domain::metadata::preview::DefinitionKind::Assignment
            && requested.is_some_and(|d| d.native["internal"] == true)
        {
            blockers.push("Activation of internally managed assignments has no verified implementation in this profile.".into());
        }
        if key.kind == openmis_domain::metadata::preview::DefinitionKind::Term
            && current
                .as_ref()
                .is_some_and(|d| d.native["official"] == true)
            && requested.is_some_and(|d| d.native["official"] == false)
        {
            blockers.push("Native official vocabulary terms cannot be made unofficial.".into());
        }
        if changed && cell.protected {
            blockers.push(
                "Native internally managed metadata cannot be changed by this activation.".into(),
            );
        }
        if key.kind == openmis_domain::metadata::preview::DefinitionKind::Assignment
            && let (Some(before), Some(after)) = (&cell.current, requested)
            && after
                .native
                .get("unique")
                .is_some_and(|v| !v.is_null() && Some(v) != before.native.get("unique"))
        {
            blockers.push("Native assignment updates preserve their existing uniqueness flag; changing it has no verified activation path.".into());
        }
        if changed && cell.unverified {
            blockers.push(
                "Existing native constraints have no verified implementation for this change."
                    .into(),
            );
        }
        let (invalid_values, validation_complete) =
            impact::validate(connection, key, cell, requested, &counts).await?;
        observations.push(Observation {
            key: key.clone(),
            current,
            records: counts.records,
            values_present: counts.present,
            missing_required: counts.missing,
            invalid_values,
            dependent_references: counts.references,
            validation_complete,
            blockers,
        });
    }
    Ok(NativeState {
        revision,
        observations,
    })
}
