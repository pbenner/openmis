use super::{MutationError, database_error, read_error, research, transaction};
use crate::openbis_7_0::{
    access::AccessDirectory,
    behaviors::{self, ValidationRequest},
    records::query::{self, Head},
};
use openmis_domain::{
    authorization::{AccessContext, Action, authorize as authorize_resource},
    entities::mutations::{Change, authorize_change},
    metadata::definitions::EntityKind,
};
use sqlx::{PgConnection, Row};

#[derive(Clone, Copy)]
pub(super) struct Tables {
    pub relations: &'static str,
    pub records: &'static str,
    pub parent: &'static str,
    pub child: &'static str,
    pub container_flag: &'static str,
    pub component_flag: &'static str,
}
impl Tables {
    pub fn for_kind(kind: EntityKind) -> Result<Self, MutationError> {
        match kind {
            EntityKind::Object => Ok(Self {
                relations: "sample_relationships_all",
                records: "samples_all",
                parent: "sample_id_parent",
                child: "sample_id_child",
                container_flag: "false",
                component_flag: "false",
            }),
            EntityKind::Dataset => Ok(Self {
                relations: "data_set_relationships_all",
                records: "data_all",
                parent: "data_id_parent",
                child: "data_id_child",
                container_flag: "frozen AND frozen_for_comps",
                component_flag: "frozen AND frozen_for_conts",
            }),
            _ => Err(MutationError::Invalid),
        }
    }
}
pub(super) struct End {
    pub head: Head,
    pub revision: String,
    definition: String,
}
pub(super) struct Ends {
    pub parent: End,
    pub child: End,
}
pub(super) fn authorize(
    context: &AccessContext,
    now: i64,
    kind: EntityKind,
    parent: &Head,
    child: &Head,
) -> Result<(), MutationError> {
    // Native parentIds and childIds updates permit either endpoint as the edited
    // record; both related identities must remain readable (checked by locks).
    for head in [parent, child] {
        authorize_resource(context, Action::Read, &head.scope, now)
            .map_err(|_| MutationError::NotFound)?;
    }
    let class = research::record_class(kind);
    if authorize_change(context, class, Change::Update, &parent.scope, now).is_err()
        && authorize_change(context, class, Change::Update, &child.scope, now).is_err()
    {
        return Err(MutationError::Forbidden);
    }
    Ok(())
}
async fn capture(
    c: &mut PgConnection,
    access: &AccessDirectory,
    actor: &str,
    now: i64,
    kind: EntityKind,
    head: Head,
) -> Result<End, MutationError> {
    let current = research::read(c, &head).await?;
    let type_code = head
        .type_code
        .as_deref()
        .ok_or(MutationError::Unsupported)?;
    if query::definition_bytes(c, head.kind, type_code)
        .await
        .map_err(read_error)?
        > 8_388_608
    {
        return Err(MutationError::Invalid);
    }
    let values = research::record_properties(&current)?;
    let validated = behaviors::validate_in(
        c,
        access,
        ValidationRequest {
            supplied: Some(&Default::default()),
            actor,
            now,
            kind,
            type_code,
            values,
            previous: Some((head.technical_id, values)),
        },
    )
    .await?;
    Ok(End {
        head,
        revision: current.revision().into(),
        definition: validated.definition_revision().into(),
    })
}
impl Ends {
    pub async fn capture(
        c: &mut PgConnection,
        access: &AccessDirectory,
        actor: &str,
        kind: EntityKind,
        parent: Head,
        child: Head,
    ) -> Result<Self, MutationError> {
        let (context, now) = transaction::context(c, access, actor).await?;
        authorize(&context, now, kind, &parent, &child)?;
        Ok(Self {
            parent: capture(c, access, actor, now, kind, parent).await?,
            child: capture(c, access, actor, now, kind, child).await?,
        })
    }
    pub async fn check_rows(&self, c: &mut PgConnection) -> Result<(), MutationError> {
        for end in [&self.parent, &self.child] {
            if query::head(c, end.head.kind, &end.head.id)
                .await
                .map_err(read_error)?
                .as_ref()
                != Some(&end.head)
                || research::read(c, &end.head).await?.revision() != end.revision
            {
                return Err(MutationError::Changed);
            }
        }
        Ok(())
    }
    pub async fn recheck(
        &self,
        c: &mut PgConnection,
        access: &AccessDirectory,
        actor: &str,
        kind: EntityKind,
    ) -> Result<(), MutationError> {
        self.check_rows(c).await?;
        let (context, now) = transaction::context(c, access, actor).await?;
        authorize(&context, now, kind, &self.parent.head, &self.child.head)?;
        for end in [&self.parent, &self.child] {
            // References are revalidated too, including fresh identity expiry.
            let current = capture(c, access, actor, now, kind, end.head.clone()).await?;
            if current.definition != end.definition {
                return Err(MutationError::Changed);
            }
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Flags {
    pub parent: bool,
    pub child: bool,
    pub container: bool,
    pub component: bool,
}
pub(super) async fn flags(
    c: &mut PgConnection,
    ends: &Ends,
    t: Tables,
) -> Result<Flags, MutationError> {
    let rows=sqlx::query(sqlx::AssertSqlSafe(format!("SELECT id,del_id IS NOT NULL AS deleted,frozen AND frozen_for_children AS parent,frozen AND frozen_for_parents AS child,{} AS container,{} AS component FROM {} WHERE id IN ($1,$2)",t.container_flag,t.component_flag,t.records)))
        .bind(ends.parent.head.technical_id).bind(ends.child.head.technical_id).fetch_all(c).await.map_err(database_error)?;
    if rows.len() != 2 || rows.iter().any(|r| r.get::<bool, _>("deleted")) {
        return Err(MutationError::NotFound);
    }
    let parent = rows
        .iter()
        .find(|r| r.get::<i64, _>("id") == ends.parent.head.technical_id)
        .ok_or(MutationError::Changed)?;
    let child = rows
        .iter()
        .find(|r| r.get::<i64, _>("id") == ends.child.head.technical_id)
        .ok_or(MutationError::Changed)?;
    let flags = Flags {
        parent: parent.get("parent"),
        child: child.get("child"),
        container: parent.get("container"),
        component: child.get("component"),
    };
    if flags.parent || flags.child {
        return Err(MutationError::Protected);
    }
    Ok(flags)
}
pub(super) async fn acyclic(
    c: &mut PgConnection,
    t: Tables,
    relationship: i64,
    parent: i64,
    child: i64,
) -> Result<(), MutationError> {
    let reachable:Vec<i64>=sqlx::query_scalar(sqlx::AssertSqlSafe(format!("WITH RECURSIVE reach(id) AS (SELECT $2::bigint UNION SELECT r.{}::bigint FROM {} r JOIN reach p ON p.id=r.{} JOIN {} a ON a.id=r.{} JOIN {} b ON b.id=r.{} WHERE r.relationship_id=$1 AND r.del_id IS NULL AND a.del_id IS NULL AND b.del_id IS NULL) SELECT id FROM reach LIMIT 65537",t.child,t.relations,t.parent,t.records,t.parent,t.records,t.child)))
        .bind(relationship).bind(child).fetch_all(c).await.map_err(database_error)?;
    if reachable.len() > 65536 {
        return Err(MutationError::Unsupported);
    }
    if reachable.contains(&parent) {
        return Err(MutationError::Invalid);
    }
    Ok(())
}
