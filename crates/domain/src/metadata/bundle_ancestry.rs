use super::*;

fn linearize(
    key: &Key,
    index: &Index<'_>,
    environment: &dyn BundleEnvironment,
    active: &mut BTreeSet<Key>,
    cache: &mut BTreeMap<Key, Vec<Key>>,
) -> Result<Vec<Key>> {
    if let Some(value) = cache.get(key) {
        return Ok(value.clone());
    }
    if active.len() >= 256 || !active.insert(key.clone()) {
        return Err(SemanticError::Ancestry);
    }
    let entity = index
        .entities
        .get(key)
        .ok_or(SemanticError::MissingReference)?;
    let parents = entity
        .ancestry
        .declared_parents
        .iter()
        .map(|r| entity_key(environment, r))
        .collect::<Result<Vec<_>>>()?;
    if parents.iter().any(|parent| parent.0 != key.0)
        || parents.iter().collect::<BTreeSet<_>>().len() != parents.len()
    {
        return Err(SemanticError::Ancestry);
    }
    let mut sequences = Vec::new();
    for parent in &parents {
        let mut sequence = vec![parent.clone()];
        sequence.extend(linearize(parent, index, environment, active, cache)?);
        sequences.push(sequence);
    }
    sequences.push(parents);
    let mut result = Vec::new();
    loop {
        sequences.retain(|s| !s.is_empty());
        if sequences.is_empty() {
            break;
        }
        let candidate = sequences
            .iter()
            .map(|s| &s[0])
            .find(|head| !sequences.iter().any(|s| s[1..].contains(head)))
            .cloned()
            .ok_or(SemanticError::Ancestry)?;
        result.push(candidate.clone());
        for sequence in &mut sequences {
            if sequence.first() == Some(&candidate) {
                sequence.remove(0);
            }
        }
    }
    let declared = entity
        .ancestry
        .linearization
        .iter()
        .map(|r| entity_key(environment, r))
        .collect::<Result<Vec<_>>>()?;
    if result != declared {
        return Err(SemanticError::Ancestry);
    }
    active.remove(key);
    cache.insert(key.clone(), result.clone());
    Ok(result)
}

fn assignments_equal(left: &PropertyAssignment, right: &PropertyAssignment) -> Result<bool> {
    let mut left = semantic_value(left)?;
    let mut right = semantic_value(right)?;
    for value in [&mut left, &mut right] {
        let object = value.as_object_mut().ok_or(SemanticError::Assignment)?;
        for field in ["id", "ownerType", "origin", "sourceAssignment", "overrides"] {
            object.remove(field);
        }
    }
    Ok(left == right)
}

pub(super) fn validate(index: &Index<'_>, environment: &dyn BundleEnvironment) -> Result<()> {
    let mut cache = BTreeMap::new();
    for key in index.entities.keys() {
        linearize(key, index, environment, &mut BTreeSet::new(), &mut cache)?;
    }
    let mut owners: BTreeMap<Key, BTreeMap<Key, &PropertyAssignment>> = BTreeMap::new();
    for assignment in index.assignments.values() {
        let owner = entity_key(environment, &assignment.owner_type)?;
        let property = key(environment, DefinitionKind::Property, &assignment.property)?;
        if owners
            .entry(owner)
            .or_default()
            .insert(property, assignment)
            .is_some()
        {
            return Err(SemanticError::Assignment);
        }
    }
    for (owner, entity) in &index.entities {
        let actual = owners.get(owner).cloned().unwrap_or_default();
        let actual_ids: BTreeSet<_> = actual.values().map(|a| a.id.0.as_str()).collect();
        let effective: BTreeSet<_> = entity
            .ancestry
            .effective_assignments
            .iter()
            .map(|i| i.0.as_str())
            .collect();
        if actual_ids != effective || effective.len() != entity.ancestry.effective_assignments.len()
        {
            return Err(SemanticError::Assignment);
        }
        let declared: BTreeSet<_> = actual
            .values()
            .filter(|a| a.origin != PropertyAssignmentOrigin::Inherited)
            .map(|a| a.id.0.as_str())
            .collect();
        let listed: BTreeSet<_> = entity
            .ancestry
            .declared_assignments
            .iter()
            .map(|i| i.0.as_str())
            .collect();
        if declared != listed || listed.len() != entity.ancestry.declared_assignments.len() {
            return Err(SemanticError::Assignment);
        }
        // First declaration in C3 order wins. Explicit overrides may replace a
        // property's code; they must name real ancestral declarations.
        let lineage = cache.get(owner).ok_or(SemanticError::Ancestry)?;
        let order = std::iter::once(owner).chain(lineage.iter());
        let mut expected = BTreeMap::new();
        let mut overridden = BTreeSet::new();
        for ancestor in order {
            if let Some(assignments) = owners.get(ancestor) {
                for (property, assignment) in assignments {
                    if assignment.origin == PropertyAssignmentOrigin::Inherited {
                        continue;
                    }
                    if entity_key(environment, &assignment.declared_in)? != *ancestor {
                        return Err(SemanticError::Assignment);
                    }
                    if !overridden.contains(&assignment.id.0) {
                        expected.entry(property.clone()).or_insert(*assignment);
                    }
                    for target in &assignment.overrides {
                        let source = index
                            .assignments
                            .get(&target.0)
                            .ok_or(SemanticError::MissingReference)?;
                        if !cache
                            .get(ancestor)
                            .ok_or(SemanticError::Ancestry)?
                            .contains(&entity_key(environment, &source.owner_type)?)
                            || source.origin == PropertyAssignmentOrigin::Inherited
                        {
                            return Err(SemanticError::Assignment);
                        }
                        overridden.insert(target.0.clone());
                    }
                    match assignment.origin {
                        PropertyAssignmentOrigin::Declared
                            if assignment.overrides.is_empty()
                                && nullable(&assignment.source_assignment).is_none() => {}
                        PropertyAssignmentOrigin::Override
                            if !assignment.overrides.is_empty()
                                && nullable(&assignment.source_assignment)
                                    == assignment.overrides.first() => {}
                        _ => return Err(SemanticError::Assignment),
                    }
                }
            }
        }
        if expected.keys().collect::<Vec<_>>() != actual.keys().collect::<Vec<_>>() {
            return Err(SemanticError::Assignment);
        }
        for (property, source) in expected {
            let value = actual.get(&property).ok_or(SemanticError::Assignment)?;
            if entity_key(environment, &source.owner_type)? != *owner {
                if value.origin != PropertyAssignmentOrigin::Inherited
                    || !value.overrides.is_empty()
                    || nullable(&value.source_assignment).map(|s| s.0.as_str())
                        != Some(source.id.0.as_str())
                    || value.source != source.source
                    || !assignments_equal(value, source)?
                {
                    return Err(SemanticError::Assignment);
                }
            } else if value.id != source.id {
                return Err(SemanticError::Assignment);
            }
        }
    }
    Ok(())
}
