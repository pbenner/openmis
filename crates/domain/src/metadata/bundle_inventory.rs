use super::*;

fn count(value: &serde_json::Number, actual: usize) -> Result<()> {
    if value.as_u64() == Some(actual as u64) {
        Ok(())
    } else {
        Err(SemanticError::Inventory)
    }
}
pub(super) fn validate(bundle: &ModelBundle) -> Result<()> {
    let inventory = &bundle.inventory;
    let d = &bundle.definitions;
    if !inventory.skipped_definitions.is_empty()
        || !inventory.unrecognized_required_semantics.is_empty()
    {
        return Err(SemanticError::RequiredSemantics);
    }
    let n = &inventory.normalized_counts;
    for (number, actual) in [
        (&n.entity_types, d.entity_types.len()),
        (&n.property_definitions, d.property_definitions.len()),
        (&n.property_assignments, d.property_assignments.len()),
        (&n.vocabularies, d.vocabularies.len()),
        (&n.vocabulary_terms, d.vocabulary_terms.len()),
        (&n.behavior_references, d.behavior_references.len()),
    ] {
        count(number, actual)?;
    }
    let mut targets: BTreeMap<String, (&SourceLocation, InventoryMappingSourceKind)> =
        BTreeMap::new();
    let add = |category: &str,
               index: usize,
               source: &SourceLocation,
               kind: InventoryMappingSourceKind| {
        // Store owned locations to avoid assigning a lifetime to this closure.
        (
            format!("/definitions/{category}/{index}"),
            source.clone(),
            kind,
        )
    };
    let mut rows = Vec::new();
    for (i, v) in d.entity_types.iter().enumerate() {
        rows.push(add(
            "entityTypes",
            i,
            &v.source,
            InventoryMappingSourceKind::EntityType,
        ));
    }
    for (i, v) in d.property_definitions.iter().enumerate() {
        rows.push(add(
            "propertyDefinitions",
            i,
            &v.source,
            InventoryMappingSourceKind::PropertyAssignment,
        ));
    }
    for (i, v) in d.property_assignments.iter().enumerate() {
        rows.push(add(
            "propertyAssignments",
            i,
            &v.source,
            InventoryMappingSourceKind::PropertyAssignment,
        ));
    }
    for (i, v) in d.vocabularies.iter().enumerate() {
        rows.push(add(
            "vocabularies",
            i,
            &v.source,
            InventoryMappingSourceKind::Vocabulary,
        ));
    }
    for (i, v) in d.vocabulary_terms.iter().enumerate() {
        rows.push(add(
            "vocabularyTerms",
            i,
            &v.source,
            InventoryMappingSourceKind::VocabularyTerm,
        ));
    }
    for (i, v) in d.behavior_references.iter().enumerate() {
        rows.push(add(
            "behaviorReferences",
            i,
            &v.source,
            InventoryMappingSourceKind::BehaviorReference,
        ));
    }
    for (pointer, source, kind) in &rows {
        targets.insert(pointer.clone(), (source, kind.clone()));
    }
    let files: BTreeSet<_> = inventory
        .source_files
        .iter()
        .map(|p| p.0.as_str())
        .collect();
    if files.len() != inventory.source_files.len() {
        return Err(SemanticError::Inventory);
    }
    let mut covered = BTreeSet::new();
    let mut symbols = BTreeSet::new();
    let mut declared = 0;
    for mapping in &inventory.mappings {
        if !files.contains(mapping.source.path.0.as_str())
            || mapping.normalized_pointers.is_empty()
            || !symbols.insert((
                &mapping.source.path.0,
                &mapping.source.symbol,
                format!("{:?}", mapping.source_kind),
            ))
        {
            return Err(SemanticError::Inventory);
        }
        if mapping.source_kind == InventoryMappingSourceKind::PropertyAssignment {
            declared += 1;
        }
        let mut unique = BTreeSet::new();
        for pointer in &mapping.normalized_pointers {
            let (source, kind) = targets.get(pointer).ok_or(SemanticError::Inventory)?;
            if !unique.insert(pointer) || *kind != mapping.source_kind {
                return Err(SemanticError::Inventory);
            }
            if pointer.starts_with("/definitions/propertyDefinitions/") {
                let i = pointer
                    .rsplit('/')
                    .next()
                    .and_then(|v| v.parse::<usize>().ok())
                    .ok_or(SemanticError::Inventory)?;
                let property = d
                    .property_definitions
                    .get(i)
                    .ok_or(SemanticError::Inventory)?;
                let corresponding = mapping
                    .normalized_pointers
                    .iter()
                    .filter_map(|p| p.strip_prefix("/definitions/propertyAssignments/"))
                    .filter_map(|p| p.parse::<usize>().ok())
                    .filter_map(|i| d.property_assignments.get(i))
                    .any(|a| a.property == property.r#ref && a.source == mapping.source);
                if !corresponding {
                    return Err(SemanticError::Inventory);
                }
            } else if **source != mapping.source {
                return Err(SemanticError::Inventory);
            }
            covered.insert(pointer.clone());
        }
    }
    if covered.len() != targets.len() {
        return Err(SemanticError::Inventory);
    }
    let source = &inventory.source_counts;
    count(
        &source.object_definitions,
        d.entity_types
            .iter()
            .filter(|v| v.r#ref.kind == EntityTypeRefKind::Object)
            .count(),
    )?;
    count(
        &source.collection_definitions,
        d.entity_types
            .iter()
            .filter(|v| v.r#ref.kind == EntityTypeRefKind::Collection)
            .count(),
    )?;
    count(
        &source.dataset_definitions,
        d.entity_types
            .iter()
            .filter(|v| v.r#ref.kind == EntityTypeRefKind::Dataset)
            .count(),
    )?;
    count(&source.vocabulary_definitions, d.vocabularies.len())?;
    count(&source.vocabulary_terms, d.vocabulary_terms.len())?;
    count(&source.declared_property_assignments, declared)?;
    Ok(())
}
