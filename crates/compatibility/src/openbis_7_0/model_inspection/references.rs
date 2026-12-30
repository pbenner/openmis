use super::*;
use crate::openbis_7_0::definitions::{self, DefinitionQuery};
use crate::openbis_7_0::records::RecordKind;
use openmis_domain::metadata::preview::DefinitionKind;

/// A semantic environment may know a deployment vocabulary's identity. This
/// additional check proves the referenced definition actually exists in this
/// native snapshot or is included in the proposed projection.
pub(super) async fn missing(
    connection: &mut PgConnection,
    desired: &[TargetDefinition],
    max_bytes: usize,
) -> Result<BTreeMap<DefinitionKey, Vec<String>>, ReadError> {
    let wanted: BTreeSet<_> = desired.iter().map(|d| d.key.clone()).collect();
    let mut resolved = BTreeMap::new();
    let mut result = BTreeMap::new();
    for d in desired {
        let mut refs = Vec::new();
        if let Some(code) = &d.constraints.reference_target {
            refs.push(DefinitionKey {
                kind: DefinitionKind::Object,
                code: code.clone(),
                owner: None,
            });
        }
        if let Some(code) = &d.constraints.vocabulary {
            refs.push(DefinitionKey {
                kind: DefinitionKind::Vocabulary,
                code: code.clone(),
                owner: None,
            });
        }
        if d.key.kind == DefinitionKind::Assignment {
            refs.push(DefinitionKey {
                kind: DefinitionKind::Property,
                code: d.key.code.clone(),
                owner: None,
            });
            let (kind, code) = snapshot::type_kind(&d.key)?;
            let kind = match kind {
                RecordKind::Objects => DefinitionKind::Object,
                RecordKind::Collections => DefinitionKind::Collection,
                RecordKind::Datasets => DefinitionKind::Dataset,
                _ => return Err(ReadError::Invalid),
            };
            refs.push(DefinitionKey {
                kind,
                code,
                owner: None,
            });
        }
        if d.key.kind == DefinitionKind::Term {
            refs.push(DefinitionKey {
                kind: DefinitionKind::Vocabulary,
                code: d.key.owner.clone().ok_or(ReadError::Invalid)?,
                owner: None,
            });
        }
        for key in refs {
            if wanted.contains(&key) {
                continue;
            }
            let exists = if let Some(exists) = resolved.get(&key) {
                *exists
            } else {
                let query = match key.kind {
                    DefinitionKind::Object => DefinitionQuery::Types(RecordKind::Objects),
                    DefinitionKind::Collection => DefinitionQuery::Types(RecordKind::Collections),
                    DefinitionKind::Dataset => DefinitionQuery::Types(RecordKind::Datasets),
                    DefinitionKind::Property => DefinitionQuery::Properties,
                    DefinitionKind::Vocabulary => DefinitionQuery::Vocabularies,
                    _ => return Err(ReadError::Invalid),
                };
                let exists = definitions::lookup_in(connection, &query, &key.code, max_bytes)
                    .await?
                    .is_some();
                resolved.insert(key.clone(), exists);
                exists
            };
            if !exists {
                result
                    .entry(d.key.clone())
                    .or_insert_with(Vec::new)
                    .push(format!(
                        "Required native {:?} definition {} is unavailable.",
                        key.kind, key.code
                    ));
            }
        }
    }
    Ok(result)
}
