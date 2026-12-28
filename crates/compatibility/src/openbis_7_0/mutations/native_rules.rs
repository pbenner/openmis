//! Rules selected from inspected native configuration by the trusted installation
//! adapter. These settings are not accepted from record-mutation request bodies.
use super::MutationError;
use crate::openbis_7_0::behaviors::CodeGeneration;
use std::collections::BTreeSet;

#[derive(Debug, Clone)]
enum Collections {
    Required,
    OptionalForAll,
    OptionalForTypes(BTreeSet<String>),
    Unverified,
}
#[derive(Debug, Clone)]
pub struct NativeMutationRules {
    pub(super) object_codes: CodeGeneration,
    collections: Collections,
}
impl Default for NativeMutationRules {
    fn default() -> Self {
        Self {
            object_codes: CodeGeneration::Unverified,
            collections: Collections::Unverified,
        }
    }
}
impl NativeMutationRules {
    /// `create-continuous-sample-codes` and
    /// `data-set-types-with-no-experiment-needed` from the inspected installation.
    /// The second native setting is a Java regex list. Only independently
    /// understood literal lists and `.*` are accepted here; other expressions
    /// remain unverified instead of being silently reinterpreted as Rust regexes.
    pub fn from_native_settings(
        continuous_codes: Option<bool>,
        without_collection: Option<&str>,
    ) -> Self {
        Self {
            object_codes: if continuous_codes == Some(true) {
                CodeGeneration::ContinuousByPrefix
            } else {
                CodeGeneration::Unverified
            },
            collections: parse_collections(without_collection),
        }
    }
    pub(super) fn check_dataset(
        &self,
        type_code: &str,
        has_object: bool,
        has_space: bool,
        has_collection: bool,
    ) -> Result<(), MutationError> {
        if has_object && !has_space {
            return Err(MutationError::Invalid);
        }
        if has_collection {
            return Ok(());
        }
        if !has_object {
            return Err(MutationError::Invalid);
        }
        match &self.collections {
            Collections::OptionalForAll => Ok(()),
            Collections::OptionalForTypes(codes) if codes.contains(type_code) => Ok(()),
            Collections::Unverified => Err(MutationError::Unsupported),
            _ => Err(MutationError::Invalid),
        }
    }
}
fn parse_collections(setting: Option<&str>) -> Collections {
    let Some(setting) = setting else {
        return Collections::Required;
    };
    if setting.len() > 65_536 {
        return Collections::Unverified;
    }
    let mut codes = BTreeSet::new();
    let mut all = false;
    for expression in setting.split(',') {
        // Match Java String.trim(), not a wider Unicode whitespace rule which
        // could turn an unrecognized expression into the permissive `.*`.
        let expression = expression.trim_matches(|c: char| c <= ' ');
        if expression.is_empty() {
            continue;
        }
        if expression == ".*" {
            all = true;
            continue;
        }
        if expression.len() > 256
            || !expression
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Collections::Unverified;
        }
        codes.insert(expression.into());
    }
    if all {
        Collections::OptionalForAll
    } else if codes.is_empty() {
        Collections::Required
    } else {
        Collections::OptionalForTypes(codes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dataset_owner_rules_preserve_required_shared_and_unverified_distinctions() {
        let any = NativeMutationRules::from_native_settings(Some(true), Some(".*"));
        assert_eq!(any.check_dataset("DATA", true, true, false), Ok(()));
        assert_eq!(
            any.check_dataset("DATA", true, false, false),
            Err(MutationError::Invalid)
        );
        assert_eq!(
            any.check_dataset("DATA", false, true, false),
            Err(MutationError::Invalid)
        );
        let required = NativeMutationRules::from_native_settings(None, None);
        assert_eq!(
            required.check_dataset("DATA", true, true, false),
            Err(MutationError::Invalid)
        );
        assert_eq!(required.check_dataset("DATA", false, true, true), Ok(()));
        let exact = NativeMutationRules::from_native_settings(Some(false), Some("DATA, IMAGE, "));
        assert_eq!(exact.check_dataset("DATA", true, true, false), Ok(()));
        assert_eq!(
            exact.check_dataset("data", true, true, false),
            Err(MutationError::Invalid)
        );
        for expression in ["DATA.*", "(?i)DATA", "\u{2003}.*\u{2003}", ".*,INVALID["] {
            let rules = NativeMutationRules::from_native_settings(None, Some(expression));
            assert_eq!(
                rules.check_dataset("DATA", true, true, false),
                Err(MutationError::Unsupported)
            );
        }
        assert_eq!(
            NativeMutationRules::default().check_dataset("DATA", true, true, false),
            Err(MutationError::Unsupported)
        );
        assert_eq!(required.object_codes, CodeGeneration::Unverified);
        assert_eq!(any.object_codes, CodeGeneration::ContinuousByPrefix);
    }
}
