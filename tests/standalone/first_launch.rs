use super::*;
#[tokio::test]
async fn first_launch() {
    let db = Cluster::new().await;
    let site = Site::new(&db, "new");
    let _server = site.start(&mut site.command(&db, "serve", true)).await;
    let id = site.binding()["installation_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let row: (String, String, i64, String, bool) = sqlx::query_as(
        "SELECT id,active_family,epoch,mode,admission_open FROM openmis_control.installation",
    )
    .fetch_one(&mut db.admin("om_control").await)
    .await
    .unwrap();
    assert_eq!(
        row,
        (id.clone(), "openmis".into(), 1, "read_only".into(), false)
    );
    let reserved:Vec<String>=sqlx::query_scalar("SELECT target FROM openmis_bootstrap.reservation WHERE installation_id=$1 AND phase='sealed' ORDER BY target").bind(&id).fetch_all(&mut db.admin("postgres").await).await.unwrap();
    assert_eq!(reserved, ["om_control", "om_data"]);
    let mut data = db.admin("om_data").await;
    let empty:bool=sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM openmis_research.space) AND NOT EXISTS(SELECT 1 FROM openmis_research.enrollment) AND NOT has_table_privilege('om_reader','openmis_research.space','INSERT')").fetch_one(&mut data).await.unwrap();
    assert!(empty);
    let active:i64=sqlx::query_scalar("SELECT count(*) FROM pg_stat_activity WHERE usename IN ('om_setup','om_control_owner','om_research_owner')").fetch_one(&mut data).await.unwrap();
    assert_eq!(active, 0);
    for path in ["capabilities", "entities/spaces"] {
        let response = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("{}/api/v1/{path}", site.origin))
            .send()
            .await
            .unwrap();
        assert!(!response.status().is_success());
    }
}
#[tokio::test]
async fn foreign_registry_and_missing_privilege_rejected_before_creation() {
    let db = Cluster::new().await;
    let site = Site::new(&db, "foreign");
    let mut conn = db.admin("postgres").await;
    let initial = db.catalog().await;
    sqlx::query("ALTER ROLE om_setup NOCREATEDB")
        .execute(&mut conn)
        .await
        .unwrap();
    Running::reject(&mut site.command(&db, "serve", true)).await;
    assert_eq!(initial, db.catalog().await);
    sqlx::raw_sql("ALTER ROLE om_setup CREATEDB; CREATE SCHEMA openmis_bootstrap; CREATE TABLE openmis_bootstrap.sentinel(id int);").execute(&mut conn).await.unwrap();
    Running::reject(&mut site.command(&db, "serve", true)).await;
    assert_eq!(initial, db.catalog().await);
}
