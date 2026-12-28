//! Native sample-property translation hides inaccessible references without
//! hiding the authorized subject. Ownership/container dependencies stay required.
use super::CanonicalRecord;
use openmis_domain::entities::values::{Properties, ScalarValue};
use std::collections::BTreeSet;

fn properties(values: &mut Properties, hidden: &BTreeSet<String>) {
    values.retain(|_, property| {
        let initial = property.values.len();
        property
            .values
            .retain(|value| !matches!(value, ScalarValue::Object(id) if hidden.contains(id)));
        // Preserve genuine empty arrays; omit only a reference property whose
        // entire value became inaccessible.
        property.values.len() == initial || !property.values.is_empty()
    });
}

pub(super) fn record(record: &mut CanonicalRecord, hidden: &BTreeSet<String>) {
    match record {
        CanonicalRecord::Collection(r) => properties(&mut r.entity.properties, hidden),
        CanonicalRecord::Object(r) => properties(&mut r.entity.properties, hidden),
        CanonicalRecord::Dataset(r) => properties(&mut r.entity.properties, hidden),
        CanonicalRecord::Space(_) | CanonicalRecord::Project(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmis_domain::entities::values::{Multiplicity, PropertyValue};

    #[test]
    fn hidden_references_are_removed_without_losing_visible_values_or_empty_arrays() {
        let make = |values| PropertyValue {
            native_datatype: "SAMPLE".into(),
            multiplicity: Multiplicity::UnorderedSet,
            values,
        };
        let mut values = Properties::from([
            (
                "hidden".into(),
                make(vec![ScalarValue::Object("outside".into())]),
            ),
            (
                "mixed".into(),
                make(vec![
                    ScalarValue::Object("inside".into()),
                    ScalarValue::Object("outside".into()),
                ]),
            ),
            (
                "text".into(),
                make(vec![ScalarValue::Text("outside".into())]),
            ),
            ("empty".into(), make(vec![])),
        ]);
        properties(&mut values, &BTreeSet::from(["outside".into()]));
        assert!(!values.contains_key("hidden"));
        assert_eq!(
            values["mixed"].values,
            vec![ScalarValue::Object("inside".into())]
        );
        assert_eq!(
            values["text"].values,
            vec![ScalarValue::Text("outside".into())]
        );
        assert!(values["empty"].values.is_empty());
    }
}
