use openmis_compatibility::openbis_7_0::organization::{project_in, space_in, spaces_after};
use sqlx::{
    ConnectOptions, PgPool, Row,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::str::FromStr;

async fn pool() -> PgPool {
    let url = std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
        .expect("Explicit isolated native fixture required");
    let options = PgConnectOptions::from_str(&url)
        .unwrap()
        .disable_statement_logging();
    PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .expect("Native fixture connection")
}

#[tokio::test]
async fn native_organization_identity_scope_attribution_and_paging_are_lossless() {
    let pool = pool().await;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let rows = sqlx::query("SELECT id,code,description,pers_id_registerer::text AS actor,(extract(epoch FROM registration_timestamp)*1000000)::bigint AS at FROM spaces ORDER BY id").fetch_all(&mut *tx).await.unwrap();
    assert!(rows.len() >= 3);
    let mut last = 0;
    for row in rows {
        let expected_id: i64 = row.get("id");
        let page = spaces_after(&mut tx, last, 1).await.unwrap();
        assert_eq!(page.len(), 1);
        let mapped = space_in(&mut tx, row.get("code")).await.unwrap().unwrap();
        assert_eq!(page[0], mapped);
        assert_eq!(mapped.technical_id, expected_id);
        assert_eq!(mapped.scope.space_id, Some(expected_id.to_string()));
        assert_eq!(mapped.scope.project_id, None);
        assert_eq!(mapped.entity.id, row.get::<String, _>("code"));
        assert_eq!(mapped.entity.code, mapped.entity.id);
        assert_eq!(
            mapped.entity.description,
            row.get::<Option<String>, _>("description")
        );
        assert_eq!(
            mapped.entity.created.actor_id,
            row.get::<String, _>("actor")
        );
        assert_eq!(
            mapped.entity.created.at_unix_micros,
            row.get::<i64, _>("at")
        );
        assert!(!mapped.entity.revision.is_empty());
        sqlx::query("SET LOCAL TIME ZONE 'Pacific/Auckland'")
            .execute(&mut *tx)
            .await
            .unwrap();
        assert_eq!(
            space_in(&mut tx, row.get("code")).await.unwrap().unwrap(),
            mapped
        );
        sqlx::query("SET LOCAL TIME ZONE 'UTC'")
            .execute(&mut *tx)
            .await
            .unwrap();
        last = expected_id;
    }
    assert!(spaces_after(&mut tx, last, 1).await.unwrap().is_empty());
    assert!(spaces_after(&mut tx, 0, 0).await.is_err());
    assert!(spaces_after(&mut tx, 0, 257).await.is_err());
    let projects=sqlx::query("SELECT p.id,p.perm_id,p.code,p.description,p.space_id,s.code AS space,p.pers_id_leader::text AS leader,p.pers_id_modifier::text AS modifier,(extract(epoch FROM p.modification_timestamp)*1000000)::bigint AS modified FROM projects p JOIN spaces s ON s.id=p.space_id ORDER BY p.id").fetch_all(&mut *tx).await.unwrap();
    assert!(projects.len() >= 2);
    for row in projects {
        let mapped = project_in(&mut tx, row.get("perm_id"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(mapped.technical_id, row.get::<i64, _>("id"));
        assert_eq!(mapped.entity.id, row.get::<String, _>("perm_id"));
        assert_eq!(mapped.entity.code, row.get::<String, _>("code"));
        assert_eq!(
            mapped.entity.code_key(),
            (mapped.entity.space.as_str(), mapped.entity.code.as_str())
        );
        assert_eq!(mapped.entity.space, row.get::<String, _>("space"));
        assert_eq!(
            mapped.entity.description,
            row.get::<Option<String>, _>("description")
        );
        assert_eq!(
            mapped.entity.leader_id,
            row.get::<Option<String>, _>("leader")
        );
        assert_eq!(
            mapped.entity.modified.actor_id,
            row.get::<Option<String>, _>("modifier")
        );
        assert_eq!(
            mapped.entity.modified.at_unix_micros,
            row.get::<Option<i64>, _>("modified")
        );
        assert_eq!(
            mapped.scope.space_id,
            Some(row.get::<i64, _>("space_id").to_string())
        );
        assert_eq!(
            mapped.scope.project_id,
            Some(mapped.technical_id.to_string())
        );
    }
    for missing in ["missing", "' OR true --", "om_fixture"] {
        assert!(space_in(&mut tx, missing).await.unwrap().is_none());
    }
    assert!(project_in(&mut tx, "PROJECT").await.unwrap().is_none());
    tx.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn changing_description_or_ownership_changes_revision_without_rewriting_identity() {
    let pool = pool().await;
    let mut tx = pool.begin().await.unwrap();
    let before = space_in(&mut tx, "OM_FIXTURE").await.unwrap().unwrap();
    sqlx::query("UPDATE spaces SET description='' WHERE id=$1")
        .bind(before.technical_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let empty = space_in(&mut tx, "OM_FIXTURE").await.unwrap().unwrap();
    assert_eq!(empty.entity.description, Some(String::new()));
    assert_ne!(before.entity.revision, empty.entity.revision);
    sqlx::query("UPDATE spaces SET description='研究 ü' WHERE id=$1")
        .bind(before.technical_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let unicode = space_in(&mut tx, "OM_FIXTURE").await.unwrap().unwrap();
    assert_eq!(unicode.entity.description, Some("研究 ü".into()));
    assert_ne!(empty.entity.revision, unicode.entity.revision);
    let id: String =
        sqlx::query_scalar("SELECT perm_id FROM projects WHERE space_id=$1 AND code='PROJECT'")
            .bind(before.technical_id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let original = project_in(&mut tx, &id).await.unwrap().unwrap();
    let other = space_in(&mut tx, "OM_FIXTURE_OTHER")
        .await
        .unwrap()
        .unwrap();
    sqlx::query("UPDATE projects SET space_id=$1 WHERE id=$2")
        .bind(other.technical_id)
        .bind(original.technical_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let moved = project_in(&mut tx, &id).await.unwrap().unwrap();
    assert_eq!(original.entity.id, moved.entity.id);
    assert_eq!(original.entity.code, moved.entity.code);
    assert_eq!(moved.entity.space, other.entity.id);
    assert_eq!(moved.scope.space_id, other.scope.space_id);
    assert_ne!(original.entity.revision, moved.entity.revision);
    tx.rollback().await.unwrap();
    let mut check = pool.begin().await.unwrap();
    assert_eq!(
        space_in(&mut check, "OM_FIXTURE").await.unwrap().unwrap(),
        before
    );
    assert_eq!(
        project_in(&mut check, &id).await.unwrap().unwrap(),
        original
    );
    check.rollback().await.unwrap();
    pool.close().await;
}
