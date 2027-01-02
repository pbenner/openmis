use super::*;
async fn snapshot(db: &Cluster) -> (i64, i64, String) {
    let control = sqlx::query_scalar("SELECT count(*) FROM openmis_control._sqlx_migrations")
        .fetch_one(&mut db.admin("om_control").await)
        .await
        .unwrap();
    let data = sqlx::query_scalar("SELECT count(*) FROM openmis_research._sqlx_migrations")
        .fetch_one(&mut db.admin("om_data").await)
        .await
        .unwrap();
    let id =
        sqlx::query_scalar("SELECT binding->>'installation_id' FROM openmis_research.identity")
            .fetch_one(&mut db.admin("om_data").await)
            .await
            .unwrap();
    (control, data, id)
}
#[tokio::test]
async fn restart_and_replacement() {
    let db = Cluster::new().await;
    let site = Site::new(&db, "original");
    drop(site.start(&mut site.command(&db, "serve", true)).await);
    let before = snapshot(&db).await;
    assert!(before.0 > 0 && before.1 > 0);
    let original = db.catalog().await;
    let server = site.start(&mut site.command(&db, "serve", false)).await;
    let mut worker = Running::spawn(&mut site.command(&db, "worker", false));
    tokio::time::sleep(std::time::Duration::from_millis(450)).await;
    assert!(worker.0.try_wait().unwrap().is_none());
    drop(worker);
    drop(server);
    let replacement = Site::new(&db, "replacement");
    let pin = format!("standalone.expected_installation_id={}", before.2);
    drop(
        replacement
            .start(
                replacement
                    .command(&db, "serve", false)
                    .args(["--set", &pin]),
            )
            .await,
    );
    assert_eq!(site.binding(), replacement.binding());
    assert_eq!(snapshot(&db).await, before);
    assert_eq!(original, db.catalog().await);
    let fresh = Site::new(&db, "empty");
    let mut pg = db.admin("postgres").await;
    for drop_sql in [
        "DROP DATABASE om_data WITH (FORCE)",
        "DROP DATABASE om_control WITH (FORCE)",
    ] {
        sqlx::query(drop_sql).execute(&mut pg).await.unwrap();
        let lost = db.catalog().await;
        for cmd in [
            &mut fresh.command(&db, "serve", true),
            fresh.command(&db, "serve", true).args(["--set", &pin]),
            &mut site.command(&db, "serve", true),
        ] {
            Running::reject(cmd).await;
            assert_eq!(lost, db.catalog().await);
        }
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM openmis_bootstrap.reservation WHERE phase='sealed'"
            )
            .fetch_one(&mut pg)
            .await
            .unwrap(),
            2
        );
    }
}
