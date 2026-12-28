use super::*;
use openmis_domain::entities::history::{HistoryChange, HistoryEntry, HistoryValue};
pub fn history(entry: &HistoryEntry) -> Result<dto::HistoryEntry, RepresentationError> {
    let (action, state) = match &entry.change {
        HistoryChange::Property {
            code,
            datatype,
            value,
        } => {
            let value = match value {
                HistoryValue::Text(v) => json!({"kind":"native_text","value":v}),
                HistoryValue::VocabularyLabel(v) => json!({"kind":"vocabulary_label","value":v}),
                HistoryValue::Object(v) => json!({"kind":"object","id":v}),
                HistoryValue::Json(v) => json!({"kind":"json","value":v}),
                HistoryValue::Array(v) => json!({"kind":"native_array","values":v}),
                HistoryValue::RedactedReference => json!({"kind":"redacted_reference"}),
                HistoryValue::Absent => json!({"kind":"absent"}),
            };
            (
                "native_property_interval",
                json!({"code":code,"datatype":datatype,"value":value}),
            )
        }
        HistoryChange::Relationship {
            relation,
            ordinal,
            native_kind,
            related_id,
            annotations_json,
            redacted,
        } => (
            "native_relationship_interval",
            json!({"relation":relation,"ordinal":ordinal,"native_kind":native_kind,"related_id":related_id,"annotations_json":annotations_json,"redacted":redacted}),
        ),
        HistoryChange::ContentCopy {
            content_copy_id,
            external_code,
            path,
            git_commit_hash,
            git_repository_id,
            external_management_id,
            external_management_code,
            external_management_label,
            external_management_address,
        } => (
            "native_content_copy_interval",
            json!({"content_copy_id":content_copy_id,"external_code":external_code,"path":path,"git_commit_hash":git_commit_hash,"git_repository_id":git_repository_id,"external_management_id":external_management_id,"external_management_code":external_management_code,"external_management_label":external_management_label,"external_management_address":external_management_address}),
        ),
    };
    let metadata = json!({"representation":"validity_interval","valid_from":timestamp(entry.valid_from_unix_micros)?,"valid_until":entry.valid_until_unix_micros.map(timestamp).transpose()?,"state":state,"source_table":entry.provenance.table,"current_property":entry.provenance.current_property});
    typed(
        json!({"id":entry.id,"entity":{"kind":entry.entity_kind,"id":entry.entity_id},"actor_id":entry.actor_id,"at":timestamp(entry.valid_from_unix_micros)?,"action":action,"changes":[],"native_metadata":metadata.to_string()}),
    )
}
