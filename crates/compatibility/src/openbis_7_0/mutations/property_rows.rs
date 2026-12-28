//! Native property-row reuse, independent of SQL, authorization and allocation.
//! The pinned Hibernate mapping orders property rows by technical ID. Vocabulary
//! updates reuse those positions; SAMPLE references match existing target identity.
use super::MutationError;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowMode {
    Positional,
    SampleReference,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExistingRow {
    pub key: i64,
    pub reference: Option<i64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowChoice {
    Reuse(i64),
    Allocate,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowPlan {
    pub rows: Vec<RowChoice>,
    pub removed: Vec<i64>,
}

/// Plan only explicitly supplied properties. Do not feed untouched canonical
/// multivalue output back into this function: reads sort set membership, whereas
/// native row IDs retain their separate storage order. This plan grants no right
/// to write or allocate, and its inputs must come from locked validated records.
/// Each incoming item represents one native row: a scalar or ordered array uses
/// one `None`, a vocabulary set uses one `None` per term, and SAMPLE values carry
/// resolved target keys. An unset property has no incoming rows.
pub fn plan_rows(
    mode: RowMode,
    existing: &[ExistingRow],
    incoming: &[Option<i64>],
) -> Result<RowPlan, MutationError> {
    if existing.len() > 4096
        || incoming.len() > 4096
        || existing.iter().any(|r| r.key <= 0)
        || existing.windows(2).any(|p| p[0].key >= p[1].key)
    {
        return Err(MutationError::Invalid);
    }
    let rows = match mode {
        RowMode::Positional => {
            if existing.iter().any(|r| r.reference.is_some())
                || incoming.iter().any(Option::is_some)
            {
                return Err(MutationError::Invalid);
            }
            incoming
                .iter()
                .enumerate()
                .map(|(i, _)| {
                    existing
                        .get(i)
                        .map_or(RowChoice::Allocate, |r| RowChoice::Reuse(r.key))
                })
                .collect::<Vec<_>>()
        }
        RowMode::SampleReference => {
            let mut by_reference = BTreeMap::new();
            for row in existing {
                let reference = row
                    .reference
                    .filter(|v| *v > 0)
                    .ok_or(MutationError::Invalid)?;
                if by_reference.insert(reference, row.key).is_some() {
                    return Err(MutationError::Invalid);
                }
            }
            let mut seen = BTreeSet::new();
            let mut rows = Vec::with_capacity(incoming.len());
            for reference in incoming {
                let reference = reference.filter(|v| *v > 0).ok_or(MutationError::Invalid)?;
                if !seen.insert(reference) {
                    return Err(MutationError::Invalid);
                }
                rows.push(
                    by_reference
                        .get(&reference)
                        .map_or(RowChoice::Allocate, |key| RowChoice::Reuse(*key)),
                );
            }
            rows
        }
    };
    let reused: BTreeSet<_> = rows
        .iter()
        .filter_map(|row| match row {
            RowChoice::Reuse(key) => Some(*key),
            RowChoice::Allocate => None,
        })
        .collect();
    let removed = existing
        .iter()
        .filter(|row| !reused.contains(&row.key))
        .map(|row| row.key)
        .collect();
    Ok(RowPlan { rows, removed })
}
