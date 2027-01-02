use super::*;
#[tokio::test]
async fn inspection_worker_and_foreign_targets_do_not_provision() {
    let db = Cluster::new().await;
    let site = Site::new(&db, "boundary");
    let before = db.catalog().await;
    let out = site.command(&db, "config check", true).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(!String::from_utf8_lossy(&out.stdout).contains("test-private"));
    assert!(!site.dir.join("state").exists());
    let err = Running::reject(
        site.command(&db, "worker", true)
            .env("OPENMIS_SETUP_URL", "bad"),
    )
    .await;
    assert!(err.contains("not_ready"), "{err}");
    Running::reject(
        site.command(&db, "serve", true)
            .args(["--set", "standalone.expected_installation_id=existing"]),
    )
    .await;
    Running::reject(
        site.command(&db, "serve", true)
            .args(["--set", "storage.cache_root=state"]),
    )
    .await;
    Running::reject(
        site.command(&db, "serve", true)
            .args(["--set", "installation.mode=openbis"]),
    )
    .await;
    assert_eq!(before, db.catalog().await);
    let mut pg = db.admin("postgres").await;
    sqlx::query("CREATE DATABASE om_data")
        .execute(&mut pg)
        .await
        .unwrap();
    let before = db.catalog().await;
    let err = Running::reject(&mut site.command(&db, "serve", true)).await;
    assert!(
        err.contains("unexpected_store") || err.contains("inspection_required"),
        "{err}"
    );
    assert_eq!(before, db.catalog().await);
    let present: bool =
        sqlx::query_scalar("SELECT to_regnamespace('openmis_bootstrap') IS NOT NULL")
            .fetch_one(&mut pg)
            .await
            .unwrap();
    assert!(!present);
    assert!(!site.dir.join("state").exists());
}
