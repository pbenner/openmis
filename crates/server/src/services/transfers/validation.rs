use openmis_contracts::{
    Wire, dto,
    values::{Nullable, Presence},
};
use openmis_coordination::transfers::Error;
use openmis_domain::transfer::{FileInput, Limits, Manifest};
fn identifier(s: &str) -> Result<(), Error> {
    if s.is_empty() || s.len() > 512 || s.chars().any(char::is_control) {
        Err(Error::Invalid)
    } else {
        Ok(())
    }
}
/// Structural validation only. Native authorization, source review and workflow
/// requirements are checked through TransferAccess, then repeated at publication.
pub fn manifest(request: &dto::CreateTransferRequest, limits: Limits) -> Result<Manifest, Error> {
    let encoded = request.to_json().map_err(|_| Error::Invalid)?;
    if encoded.len() > limits.max_manifest_bytes {
        return Err(Error::Capacity);
    }
    match &request.target {
        dto::TransferTarget::DatasetRegistration {
            owner,
            type_code,
            process_context,
            ..
        } => {
            check_owner(owner)?;
            identifier(type_code)?;
            if let Presence::Present(context) = process_context {
                for id in [
                    &context.process_id.0,
                    &context.process_revision.0,
                    &context.node_id.0,
                    &context.binding.schema_release_id.0,
                ] {
                    identifier(id)?;
                }
                if context.binding.kind != dto::ProcessTypeRefKind::Datasets
                    || context.binding.type_code != *type_code
                {
                    return Err(Error::Invalid);
                }
            }
        }
        dto::TransferTarget::EntityFiles { owner, parent_id } => {
            check_owner(owner)?;
            if let Nullable::Value(id) = parent_id {
                identifier(&id.0)?;
            }
        }
        dto::TransferTarget::EntityFileReplacement {
            file_id,
            expected_revision,
        } => {
            identifier(&file_id.0)?;
            identifier(&expected_revision.0)?;
            if request.files.len() != 1 {
                return Err(Error::Invalid);
            }
        }
    }
    let inputs = request
        .files
        .iter()
        .map(|f| {
            Ok(FileInput {
                file_key: f.file_key.clone(),
                logical_path: f.logical_path.clone(),
                size_bytes: f.size_bytes.0.parse().map_err(|_| Error::Capacity)?,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    Manifest::build(inputs, limits).map_err(|e| {
        if e == openmis_domain::transfer::Error::Capacity {
            Error::Capacity
        } else {
            Error::Invalid
        }
    })
}
fn check_owner(owner: &dto::EntityRef) -> Result<(), Error> {
    identifier(&owner.id.0)?;
    if matches!(
        owner.kind,
        dto::EntityKind::Objects | dto::EntityKind::Collections
    ) {
        Ok(())
    } else {
        Err(Error::Invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn input(target: serde_json::Value) -> dto::CreateTransferRequest {
        serde_json::from_value(json!({"target":target,"files":[{"file_key":"f","logical_path":"file","size_bytes":"0"}]})).unwrap()
    }
    fn limits() -> Limits {
        Limits {
            max_files: 10_000,
            max_total_bytes: u64::MAX,
            max_manifest_bytes: 8_388_608,
        }
    }
    #[test]
    fn workflow_context_must_identify_the_exact_dataset_type() {
        let target = json!({"kind":"dataset_registration","owner":{"kind":"objects","id":"owner"},"type_code":"RAW","properties":{},"process_context":{"process_id":"p","process_revision":"r","node_id":"measure","binding_role":"output","binding":{"schema_release_id":"release","kind":"datasets","type_code":"RAW"}}});
        assert!(manifest(&input(target.clone()), limits()).is_ok());
        for (path, value) in [
            ("/process_context/binding/type_code", "OTHER"),
            ("/process_context/binding/kind", "objects"),
            ("/process_context/node_id", ""),
            ("/owner/kind", "datasets"),
        ] {
            let mut invalid = target.clone();
            *invalid.pointer_mut(path).unwrap() = json!(value);
            assert_eq!(
                manifest(&input(invalid), limits()).unwrap_err(),
                Error::Invalid
            );
        }
    }
    #[test]
    fn replacement_is_one_file_and_numeric_size_never_truncates() {
        let target =
            json!({"kind":"entity_file_replacement","file_id":"f","expected_revision":"r"});
        let mut request = input(target);
        request.files[0].size_bytes.0 = "9007199254740993".into();
        assert_eq!(
            manifest(&request, limits()).unwrap().total_bytes(),
            9_007_199_254_740_993
        );
        request.files[0].size_bytes.0 = "18446744073709551616".into();
        assert_eq!(manifest(&request, limits()).unwrap_err(), Error::Capacity);
        request.files[0].size_bytes.0 = "0".into();
        request.files.push(request.files[0].clone());
        assert_eq!(manifest(&request, limits()).unwrap_err(), Error::Invalid);
    }
}
