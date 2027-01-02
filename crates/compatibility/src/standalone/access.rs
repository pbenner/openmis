//! An immutable initial mapping and a separately revocable authorization grant.
use openmis_domain::authorization::{AccessContext, Grant, Identity, Role, Scope};
use sqlx::{Connection, PgConnection, PgPool, Row};

#[derive(Clone, PartialEq, Eq)]
pub struct Enrollment {
    pub provider: String,
    pub subject: String,
    pub writer: Option<String>,
}
pub async fn stored(c: &mut PgConnection) -> Result<Option<Enrollment>, sqlx::Error> {
    let row=sqlx::query("SELECT provider,subject,writer_role::text FROM openmis_research.enrollment WHERE singleton").fetch_optional(c).await?;
    Ok(row.map(|r| Enrollment {
        provider: r.get(0),
        subject: r.get(1),
        writer: r.get(2),
    }))
}

pub async fn restricted(c: &mut PgConnection, role: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT FROM pg_roles WHERE rolname=$1 AND rolcanlogin AND NOT (rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls) AND NOT EXISTS(SELECT FROM pg_auth_members WHERE member=pg_roles.oid))").bind(role).fetch_one(c).await
}

pub async fn enroll(
    c: &mut PgConnection,
    binding: &serde_json::Value,
    mapping: &Enrollment,
    initializing: bool,
) -> Result<(), sqlx::Error> {
    let mut tx = c.begin().await?;
    let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM openmis_research.identity WHERE binding=$1 AND state=$2 AND binding->>'research_owner'=current_user AND current_user=session_user AND current_database()=binding->>'research' AND binding->>'cluster'=(SELECT system_identifier::text FROM pg_control_system()) FOR UPDATE)").bind(binding).bind(if initializing{"initializing"}else{"ready"}).fetch_one(&mut *tx).await?;
    if !valid {
        return Err(sqlx::Error::Protocol("wrong enrollment authority".into()));
    }
    if let Some(old) = stored(&mut tx).await? {
        if initializing && old == *mapping {
            return Ok(());
        }
        return Err(sqlx::Error::Protocol("already enrolled".into()));
    }
    let id:String=sqlx::query_scalar("INSERT INTO openmis_research.enrollment(provider,subject,writer_role) VALUES($1,$2,$3) RETURNING identity_id").bind(&mapping.provider).bind(&mapping.subject).bind(&mapping.writer).fetch_one(&mut *tx).await?;
    sqlx::query("INSERT INTO openmis_research.administrator(identity_id) VALUES($1)")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if let Some(role) = &mapping.writer {
        if ["reader", "runtime", "control_owner", "research_owner"]
            .iter()
            .any(|key| binding[key] == *role)
            || !restricted(&mut tx, role).await?
        {
            return Err(sqlx::Error::Protocol("unsafe writer".into()));
        }
        sqlx::query("SELECT set_config('openmis.writer',$1,true)")
            .bind(role)
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(
            "DO $$ DECLARE writer text:=current_setting('openmis.writer'); BEGIN
        EXECUTE format('GRANT USAGE ON SCHEMA openmis_research TO %I',writer);
        EXECUTE format('GRANT SELECT ON ALL TABLES IN SCHEMA openmis_research TO %I',writer);
        EXECUTE format('GRANT INSERT ON openmis_research.space TO %I',writer);
        END $$;",
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

pub async fn resolve(
    pool: &PgPool,
    provider: &str,
    subject: &str,
) -> Result<Option<Identity>, sqlx::Error> {
    let id=sqlx::query_scalar("SELECT identity_id FROM openmis_research.enrollment JOIN openmis_research.administrator USING(identity_id) WHERE provider=$1 AND subject=$2").bind(provider).bind(subject).fetch_optional(pool).await?;
    Ok(id.map(|id| Identity {
        id,
        user_name: subject.into(),
        active: true,
        expires_at: None,
    }))
}
pub async fn current(pool: &PgPool, id: &str) -> Result<Option<AccessContext>, sqlx::Error> {
    let name=sqlx::query_scalar("SELECT subject FROM openmis_research.enrollment JOIN openmis_research.administrator USING(identity_id) WHERE identity_id=$1").bind(id).fetch_optional(pool).await?;
    Ok(name.map(|user_name| AccessContext {
        identity: Identity {
            id: id.into(),
            user_name,
            active: true,
            expires_at: None,
        },
        grants: vec![Grant {
            role: Role::Admin,
            scope: Scope::Instance,
        }],
        project_authorization: false,
    }))
}
