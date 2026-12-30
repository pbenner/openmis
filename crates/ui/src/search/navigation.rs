use super::*;
use std::collections::BTreeMap;
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Navigation {
    pub results: Option<View>,
    pub previous: Option<dto::EntityRef>,
}
impl Navigation {
    pub fn from_query(query: &str) -> Result<Self, &'static str> {
        if query.len() > 8192 {
            return Err("The saved view is too large. Open a new search.");
        }
        let query = query.trim_start_matches('?');
        let raw = query.as_bytes();
        for (i, b) in raw.iter().enumerate() {
            if *b == b'%'
                && (i + 2 >= raw.len()
                    || !raw[i + 1].is_ascii_hexdigit()
                    || !raw[i + 2].is_ascii_hexdigit())
            {
                return Err("The saved view address is invalid.");
            }
        }
        let mut fields = BTreeMap::new();
        for (k, v) in url::form_urlencoded::parse(raw) {
            if !matches!(k.as_ref(), "view" | "from_kind" | "from_id")
                || fields.insert(k.into_owned(), v.into_owned()).is_some()
            {
                return Err("The saved view address is ambiguous.");
            }
        }
        let results = fields
            .remove("view")
            .map(|s| serde_json::from_str::<View>(&s).map_err(|_| "The saved view is invalid."))
            .transpose()?;
        if let Some(view) = &results {
            view.request()?;
        }
        let previous = match (fields.remove("from_kind"), fields.remove("from_id")) {
            (None, None) => None,
            (Some(kind), Some(id)) if !id.is_empty() && id.len() <= 512 && !id.contains('\0') => {
                Some(dto::EntityRef {
                    kind: records::kind(&kind).ok_or("The previous record kind is invalid.")?,
                    id: dto::Id(id),
                })
            }
            _ => return Err("The previous record address is incomplete."),
        };
        Ok(Self { results, previous })
    }
    pub(super) fn url(&self, path: &str) -> Result<String, &'static str> {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        if let Some(results) = &self.results {
            results.request()?;
            query.append_pair(
                "view",
                &serde_json::to_string(results).map_err(|_| "The saved view is invalid.")?,
            );
        }
        if let Some(previous) = &self.previous {
            query
                .append_pair(
                    "from_kind",
                    crate::transport::records::entity_kind(&previous.kind),
                )
                .append_pair("from_id", &previous.id.0);
        }
        let query = query.finish();
        let url = if query.is_empty() {
            path.into()
        } else {
            format!("{path}?{query}")
        };
        if url.len() > 8192 {
            return Err(
                "This view is too large to retain during navigation. Use fewer or shorter filters.",
            );
        }
        Ok(url)
    }
    pub fn link(
        &self,
        target: &dto::EntityRef,
        source: &dto::EntityRef,
    ) -> Result<String, &'static str> {
        Self {
            results: self.results.clone(),
            previous: Some(source.clone()),
        }
        .url(&records::link(&target.kind, &target.id.0))
    }
    pub fn previous_link(&self) -> Result<Option<String>, &'static str> {
        self.previous
            .as_ref()
            .map(|previous| {
                Self {
                    results: self.results.clone(),
                    previous: None,
                }
                .url(&records::link(&previous.kind, &previous.id.0))
            })
            .transpose()
    }
    pub fn origin_link(&self, current: &dto::EntityRef) -> Result<Option<String>, &'static str> {
        match self
            .results
            .as_ref()
            .and_then(|view| view.selected.as_ref().map(|selected| (view, selected)))
        {
            Some((view, selected)) if selected != current => view.record_link(selected).map(Some),
            _ => Ok(None),
        }
    }
}
