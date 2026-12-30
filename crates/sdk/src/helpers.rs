//! Explicit polling, typed filters and bounded paginated iteration.
use crate::{
    Client, Error, Result, Wire, dto,
    values::{Nullable, Presence},
};
use std::{
    collections::{BTreeSet, VecDeque},
    future::Future,
    time::Duration,
};

#[derive(Clone, Debug)]
pub struct WaitOptions {
    pub timeout: Duration,
    pub poll_interval: Duration,
}
impl Default for WaitOptions {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(60),
            poll_interval: Duration::from_millis(100),
        }
    }
}
impl Client {
    pub async fn wait_operation(
        &self,
        id: &str,
        options: &WaitOptions,
    ) -> Result<dto::OperationResult> {
        if options.timeout.is_zero()
            || options.timeout > Duration::from_secs(86400)
            || options.poll_interval.is_zero()
        {
            return Err(Error::Configuration("polling limits"));
        }
        tokio::time::timeout(options.timeout, async {
            loop {
                let operation = self.get_operation(id).await?;
                match operation.state {
                    dto::OperationState::Completed => {
                        if let Presence::Present(true) = operation.result_pruned {
                            let Presence::Present(identity) = operation.result_identity else {
                                return Err(protocol("Operation result_identity"));
                            };
                            return Err(Error::ResultPruned(identity));
                        }
                        let Presence::Present(result) = operation.result else {
                            return Err(protocol("Operation result"));
                        };
                        return Ok(result);
                    }
                    dto::OperationState::Failed => {
                        let Presence::Present(problem) = operation.error else {
                            return Err(protocol("Operation error"));
                        };
                        return Err(Error::Problem(Box::new(problem)));
                    }
                    dto::OperationState::Cancelled => {
                        return Err(Error::OperationCancelled(operation.id.0));
                    }
                    _ => tokio::time::sleep(options.poll_interval).await,
                }
            }
        })
        .await
        .map_err(|_| Error::Timeout {
            operation: "get_operation",
        })?
    }
}

pub fn predicate(
    field: impl Into<String>,
    operator: dto::TypedFilterOperator,
    value: Option<dto::PropertyValue>,
    values: Option<Vec<dto::PropertyValue>>,
) -> Result<dto::FilterExpression> {
    checked(dto::FilterExpression::Variant1(dto::TypedFilter {
        kind: dto::TypedFilterKind::Predicate,
        field: field.into(),
        operator,
        value: value.map(Presence::Present).unwrap_or_default(),
        values: values.map(Presence::Present).unwrap_or_default(),
    }))
}
pub fn all_of(filters: Vec<dto::FilterExpression>) -> Result<dto::FilterExpression> {
    checked(dto::FilterExpression::Variant2(
        dto::FilterExpressionVariant2 {
            kind: dto::FilterExpressionVariant2Kind::All,
            filters,
        },
    ))
}
pub fn any_of(filters: Vec<dto::FilterExpression>) -> Result<dto::FilterExpression> {
    checked(dto::FilterExpression::Variant2(
        dto::FilterExpressionVariant2 {
            kind: dto::FilterExpressionVariant2Kind::Any,
            filters,
        },
    ))
}
pub fn negate(filter: dto::FilterExpression) -> Result<dto::FilterExpression> {
    checked(dto::FilterExpression::Variant3(
        dto::FilterExpressionVariant3 {
            kind: dto::FilterExpressionVariant3Kind::Not,
            filter: Box::new(filter),
        },
    ))
}
fn checked(value: dto::FilterExpression) -> Result<dto::FilterExpression> {
    value.to_json().map_err(|error| Error::Protocol {
        schema: dto::FilterExpression::SCHEMA,
        path: error.path,
    })?;
    Ok(value)
}
fn protocol(schema: &'static str) -> Error {
    Error::Protocol {
        schema,
        path: String::new(),
    }
}

#[derive(Clone, Debug)]
pub struct PaginationOptions {
    pub page_size: u32,
    pub max_pages: usize,
}
impl Default for PaginationOptions {
    fn default() -> Self {
        Self {
            page_size: 200,
            max_pages: 1000,
        }
    }
}

/// Implemented by every public page DTO, so closures retain their concrete item type.
pub trait Page {
    type Item;
    fn into_parts(self) -> (Vec<Self::Item>, dto::PageInfo);
}
macro_rules! page {
    ($page:ident,$item:ident) => {
        impl Page for dto::$page {
            type Item = dto::$item;
            fn into_parts(self) -> (Vec<Self::Item>, dto::PageInfo) {
                (self.items, self.page)
            }
        }
    };
}

pub(crate) struct Pagination {
    pub(crate) size: u32,
    remaining: usize,
    pub(crate) cursor: Option<String>,
    seen: BTreeSet<String>,
    generation: Presence<String>,
    started: bool,
    pub(crate) done: bool,
}
impl Pagination {
    pub(crate) fn new(options: PaginationOptions) -> Result<Self> {
        if !(1..=200).contains(&options.page_size) || !(1..=100_000).contains(&options.max_pages) {
            return Err(Error::Configuration("pagination limits"));
        }
        Ok(Self {
            size: options.page_size,
            remaining: options.max_pages,
            cursor: None,
            seen: BTreeSet::new(),
            generation: Presence::Missing,
            started: false,
            done: false,
        })
    }
    pub(crate) fn before(&mut self) -> Result<()> {
        if self.remaining == 0 {
            return Err(protocol("Pagination page budget"));
        }
        self.remaining -= 1;
        Ok(())
    }
    pub(crate) fn accept(&mut self, count: usize, page: dto::PageInfo) -> Result<()> {
        if count > self.size as usize
            || matches!(page.index_status,Presence::Present(ref status) if *status!=dto::PageInfoIndexStatus::Ready)
            || (self.started && page.index_generation != self.generation)
        {
            return Err(protocol("PageInfo"));
        }
        self.started = true;
        self.generation = page.index_generation;
        match (page.has_more, page.next_cursor) {
            (true, Nullable::Value(cursor))
                if !cursor.is_empty() && self.seen.insert(cursor.clone()) =>
            {
                self.cursor = Some(cursor)
            }
            (false, Nullable::Null) => self.done = true,
            _ => return Err(protocol("PageInfo cursor")),
        }
        Ok(())
    }
}

/// A lazy pager retaining one page at a time. Capture fixed filters in `fetch`.
pub struct Pager<T, F> {
    state: Pagination,
    items: VecDeque<T>,
    fetch: F,
}
impl<T, F> Pager<T, F> {
    pub fn new(options: PaginationOptions, fetch: F) -> Result<Self> {
        Ok(Self {
            state: Pagination::new(options)?,
            items: VecDeque::new(),
            fetch,
        })
    }
    pub async fn next<P, Fut>(&mut self) -> Result<Option<T>>
    where
        P: Page<Item = T>,
        F: FnMut(Option<String>, u32) -> Fut,
        Fut: Future<Output = Result<P>>,
    {
        loop {
            if let Some(item) = self.items.pop_front() {
                return Ok(Some(item));
            }
            if self.state.done {
                return Ok(None);
            }
            self.state.before()?;
            let (items, page) = (self.fetch)(self.state.cursor.clone(), self.state.size)
                .await?
                .into_parts();
            self.state.accept(items.len(), page)?;
            self.items = items.into();
        }
    }
}

#[cfg(feature = "blocking")]
pub struct BlockingPager<T, F> {
    state: Pagination,
    items: VecDeque<T>,
    fetch: F,
}
#[cfg(feature = "blocking")]
impl<T, F> BlockingPager<T, F> {
    pub fn new(options: PaginationOptions, fetch: F) -> Result<Self> {
        Ok(Self {
            state: Pagination::new(options)?,
            items: VecDeque::new(),
            fetch,
        })
    }
}
#[cfg(feature = "blocking")]
impl<T, F, P> Iterator for BlockingPager<T, F>
where
    P: Page<Item = T>,
    F: FnMut(Option<String>, u32) -> Result<P>,
{
    type Item = Result<T>;
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(item) = self.items.pop_front() {
                return Some(Ok(item));
            }
            if self.state.done {
                return None;
            }
            let result = (|| {
                self.state.before()?;
                let (items, page) =
                    (self.fetch)(self.state.cursor.clone(), self.state.size)?.into_parts();
                self.state.accept(items.len(), page)?;
                self.items = items.into();
                Ok(())
            })();
            if let Err(error) = result {
                self.state.done = true;
                return Some(Err(error));
            }
        }
    }
}
page!(EntityPage, Entity);
page!(RelationPage, Relation);
page!(HistoryPage, HistoryEntry);
page!(TypePage, EntityType);
page!(PropertyDefinitionPage, PropertyDefinition);
page!(VocabularyPage, Vocabulary);
page!(VocabularyTermPage, VocabularyTerm);
page!(ModelPage, InstalledModel);
page!(ModelApplicationPage, ModelApplication);
page!(IdentityPage, Identity);
page!(GroupPage, Group);
page!(MembershipPage, Membership);
page!(GrantPage, Grant);
page!(RolePage, RoleDefinition);
page!(DatasetFilePage, DatasetFile);
page!(EntityFilePage, EntityFile);
page!(SnapshotPage, Snapshot);
page!(SnapshotEntryPage, SnapshotEntry);
page!(TransferChunkPage, TransferChunk);
page!(OperationPage, Operation);
page!(SchemaCatalogPage, SchemaCatalogEntry);
page!(ProcessPage, ProcessDefinition);
page!(SchemaProposalPage, SchemaProposal);
