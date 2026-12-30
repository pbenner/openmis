use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefinitionRow {
    pub selection: Selection,
    pub title: String,
    pub scope: String,
    pub summary: String,
    search: String,
}
#[derive(Clone, PartialEq, Eq)]
pub struct DefinitionWindow {
    pub total: usize,
    pub offset: usize,
    pub rows: Vec<DefinitionRow>,
}
pub struct CatalogIndex {
    pub release: Release,
    rows: [Vec<DefinitionRow>; 6],
}
impl CatalogIndex {
    pub fn new(release: Release) -> Self {
        let d = &release.bundle.0.definitions;
        let mut rows: [Vec<DefinitionRow>; 6] = Default::default();
        let mut add =
            |category: Category, index: usize, title: &str, scope: String, summary: String| {
                rows[category as usize].push(DefinitionRow {
                    selection: Selection { category, index },
                    search: format!("{title} {scope} {summary}").to_lowercase(),
                    title: title.into(),
                    scope,
                    summary,
                });
            };
        for (i, t) in d.entity_types.iter().enumerate() {
            add(
                Category::Types,
                i,
                &t.r#ref.code.0,
                entity_ref(&t.r#ref),
                t.description.r#default.clone(),
            );
        }
        for (i, p) in d.property_definitions.iter().enumerate() {
            add(
                Category::Properties,
                i,
                &p.r#ref.code.0,
                p.r#ref.namespace.0.clone(),
                format!("{} · {:?}", p.label.r#default, p.data_type),
            );
        }
        for (i, a) in d.property_assignments.iter().enumerate() {
            add(
                Category::Assignments,
                i,
                &a.property.code.0,
                entity_ref(&a.owner_type),
                format!(
                    "{} · {}",
                    if a.required { "Required" } else { "Optional" },
                    a.section.r#default
                ),
            );
        }
        for (i, v) in d.vocabularies.iter().enumerate() {
            add(
                Category::Vocabularies,
                i,
                &v.r#ref.code.0,
                v.r#ref.namespace.0.clone(),
                v.description.r#default.clone(),
            );
        }
        for (i, t) in d.vocabulary_terms.iter().enumerate() {
            add(
                Category::Terms,
                i,
                &t.code.0,
                definition_ref(&t.vocabulary),
                t.label.r#default.clone(),
            );
        }
        for (i, b) in d.behavior_references.iter().enumerate() {
            add(
                Category::Behaviors,
                i,
                &b.r#ref.code.0,
                b.r#ref.namespace.0.clone(),
                b.required_capability.0.clone(),
            );
        }
        Self { release, rows }
    }
    pub fn count(&self, category: Category) -> usize {
        self.rows[category as usize].len()
    }
    /// Search only the selected definition family. Scope links compare exact
    /// typed identities, so similarly named namespaces/types cannot be mixed.
    pub fn window(
        &self,
        category: Category,
        query: &str,
        focus: Option<&Focus>,
        offset: usize,
    ) -> DefinitionWindow {
        let needle = query.trim().to_lowercase();
        let matches = |row: &&DefinitionRow| {
            row.search.contains(&needle) && self.in_focus(row.selection, focus)
        };
        let total = self.rows[category as usize].iter().filter(matches).count();
        let offset =
            offset.min(total.saturating_sub(1) / DEFINITION_PAGE_SIZE * DEFINITION_PAGE_SIZE);
        let rows = self.rows[category as usize]
            .iter()
            .filter(matches)
            .skip(offset)
            .take(DEFINITION_PAGE_SIZE)
            .cloned()
            .collect();
        DefinitionWindow {
            total,
            offset,
            rows,
        }
    }
    fn in_focus(&self, selection: Selection, focus: Option<&Focus>) -> bool {
        let Some(focus) = focus else {
            return true;
        };
        if focus.category() != selection.category {
            return false;
        }
        let d = &self.release.bundle.0.definitions;
        match focus {
            Focus::Assignments(r) => &d.property_assignments[selection.index].owner_type == r,
            Focus::Terms(r) => &d.vocabulary_terms[selection.index].vocabulary == r,
            Focus::Property(r) => &d.property_definitions[selection.index].r#ref == r,
            Focus::Vocabulary(r) => &d.vocabularies[selection.index].r#ref == r,
            Focus::Type(r) => &d.entity_types[selection.index].r#ref == r,
        }
    }
    pub fn json(&self, selection: Selection) -> Option<String> {
        let d = &self.release.bundle.0.definitions;
        match selection.category {
            Category::Types => serde_json::to_string_pretty(d.entity_types.get(selection.index)?),
            Category::Properties => {
                serde_json::to_string_pretty(d.property_definitions.get(selection.index)?)
            }
            Category::Assignments => {
                serde_json::to_string_pretty(d.property_assignments.get(selection.index)?)
            }
            Category::Vocabularies => {
                serde_json::to_string_pretty(d.vocabularies.get(selection.index)?)
            }
            Category::Terms => {
                serde_json::to_string_pretty(d.vocabulary_terms.get(selection.index)?)
            }
            Category::Behaviors => {
                serde_json::to_string_pretty(d.behavior_references.get(selection.index)?)
            }
        }
        .ok()
    }
}
