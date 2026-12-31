use super::{keys, kind, native_error};
use crate::{
    search::{PreparedQuery, cursor::Position, wire},
    services::{records::RecordServices, representation},
};
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    records::{ACCESS_RESOURCE, DEFINITION_RESOURCE, ReadBarrier, ReadError, record_resource},
};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::ControlStore,
    publication::Publication,
    search::{CandidateQuery, SearchError, Stamp},
};
use openmis_domain::{
    authorization::{Action, authorize_definition},
    search::Schema,
};
use std::{sync::Arc, time::Duration};

pub struct ProjectionReader {
    control: ControlStore,
    publication: Publication,
    access: AccessDirectory,
    records: Arc<RecordServices>,
    max_scan: usize,
    max_bytes: usize,
    deadline: Duration,
}
pub struct SearchPage {
    pub items: Vec<dto::Entity>,
    pub next: Option<Position>,
}
impl ProjectionReader {
    pub fn new(
        control: ControlStore,
        publication: Publication,
        access: AccessDirectory,
        records: Arc<RecordServices>,
        max_scan: usize,
        max_bytes: usize,
        deadline: Duration,
    ) -> Result<Self, SearchError> {
        if !(201..=65536).contains(&max_scan)
            || !(1024..=64 * 1024 * 1024).contains(&max_bytes)
            || deadline.is_zero()
            || deadline > Duration::from_secs(60)
        {
            return Err(SearchError::Invalid);
        }
        Ok(Self {
            control,
            publication,
            access,
            records,
            max_scan,
            max_bytes,
            deadline,
        })
    }
    pub async fn authorize(&self, actor: &str, now: i64) -> Result<(), SearchError> {
        let context = self
            .access
            .current(actor)
            .await
            .map_err(|_| SearchError::Unavailable)?
            .ok_or(SearchError::Unavailable)?;
        authorize_definition(&context, Action::Read, false, now)
            .map_err(|_| SearchError::Unavailable)
    }
    pub async fn page(
        &self,
        actor: &str,
        now: i64,
        stamp: &Stamp,
        query: &PreparedQuery,
        schema: &Schema,
        after: Option<&Position>,
    ) -> Result<SearchPage, SearchError> {
        tokio::time::timeout(
            self.deadline,
            self.read(actor, now, stamp, query, schema, after),
        )
        .await
        .map_err(|_| SearchError::Unavailable)?
    }
    async fn read(
        &self,
        actor: &str,
        now: i64,
        stamp: &Stamp,
        query: &PreparedQuery,
        schema: &Schema,
        after: Option<&Position>,
    ) -> Result<SearchPage, SearchError> {
        self.authorize(actor, now).await?;
        let mut resources = vec![ACCESS_RESOURCE.into(), DEFINITION_RESOURCE.into()];
        if let Some(position) = after {
            resources.push(record_resource(
                kind(wire::kind_name(&position.kind))?,
                &position.id,
            ));
        }
        let mut permit = self
            .publication
            .enter(resources)
            .await
            .map_err(native_error)?;
        let mut after = match after {
            Some(p) => Some(
                self.control
                    .search_anchor(
                        stamp,
                        &query.sort,
                        wire::kind_name(&p.kind),
                        &p.id,
                        &p.source_revision,
                    )
                    .await?,
            ),
            None => None,
        };
        let kinds = query
            .kinds
            .iter()
            .map(|k| wire::kind_name(k).to_owned())
            .collect::<Vec<_>>();
        let mut items = Vec::new();
        let mut scanned = 0_usize;
        let mut bytes = 0_usize;
        let mut last = None;
        let mut more = false;
        'pages: loop {
            let candidates = self
                .control
                .search_candidates(
                    stamp,
                    CandidateQuery {
                        kinds: &kinds,
                        filter: query.filter.as_ref(),
                        sort: &query.sort,
                        query: query.query.as_deref(),
                        after: after.as_ref(),
                        limit: 64,
                    },
                )
                .await?;
            let end = candidates.len() < 64;
            if !candidates.is_empty() {
                let resources = candidates
                    .iter()
                    .map(|row| Ok(record_resource(kind(&row.kind)?, &row.id)))
                    .collect::<Result<Vec<_>, SearchError>>()?;
                permit
                    .include_candidates(&self.publication, resources)
                    .await
                    .map_err(native_error)?;
            }
            let reader = self
                .records
                .page_reader(&mut permit)
                .map_err(native_error)?;
            for candidate in candidates {
                scanned += 1;
                if scanned > self.max_scan {
                    return Err(SearchError::Capacity);
                }
                let value = match reader
                    .detail(actor, now, kind(&candidate.kind)?, &candidate.id)
                    .await
                {
                    Ok(value) => {
                        representation::entity(&value).map_err(|_| SearchError::Unavailable)?
                    }
                    Err(ReadError::NotFound) => {
                        after = Some(candidate);
                        continue;
                    }
                    Err(error) => return Err(native_error(error)),
                };
                let record = wire::record(&value).map_err(|_| SearchError::Unavailable)?;
                if keys(&record, &query.sort, schema)? != candidate.keys {
                    return Err(SearchError::Stale);
                }
                if query.matches(&record)? {
                    if items.len() == query.limit as usize {
                        more = true;
                        break 'pages;
                    }
                    bytes = bytes.saturating_add(
                        value.to_json().map_err(|_| SearchError::Unavailable)?.len(),
                    );
                    if bytes > self.max_bytes {
                        return Err(SearchError::Capacity);
                    }
                    last = Some(Position {
                        kind: value.kind.clone(),
                        id: candidate.id.clone(),
                        source_revision: candidate.source_revision.clone(),
                    });
                    items.push(value);
                }
                after = Some(candidate);
            }
            if end {
                break;
            }
        }
        self.authorize(actor, now).await?;
        self.publication
            .finish(permit)
            .await
            .map_err(native_error)?;
        self.control.search_recheck(stamp).await?;
        Ok(SearchPage {
            items,
            next: if more { last } else { None },
        })
    }
}
