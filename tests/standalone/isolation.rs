use super::*;

#[tokio::test]
async fn corrupt_and_foreign_stores_are_never_adopted() {
    let db = Cluster::new().await;
    let site = Site::new(&db, "isolation");
    let other = Cluster::new().await;
    Running::reject(site.command(&db, "serve", true).env(
        "OPENMIS_RESEARCH_OWNER_URL",
        other.url("om_research_owner", "om_data"),
    ))
    .await;
    assert_eq!(db.catalog().await.len(), 3);
    drop(site.start(&mut site.command(&db, "serve", true)).await);
    let mut pg = db.admin("om_data").await;
    let before = db.catalog().await;
    for (change, undo) in [
        (
            "ALTER TABLE openmis_research.space RENAME TO displaced",
            "ALTER TABLE openmis_research.displaced RENAME TO space",
        ),
        (
            "ALTER TABLE openmis_research.space DISABLE TRIGGER authorize_space",
            "ALTER TABLE openmis_research.space ENABLE TRIGGER authorize_space",
        ),
        (
            "GRANT SELECT ON openmis_research.space TO PUBLIC",
            "REVOKE SELECT ON openmis_research.space FROM PUBLIC",
        ),
        (
            "ALTER ROLE om_reader CREATEDB",
            "ALTER ROLE om_reader NOCREATEDB",
        ),
        (
            "UPDATE openmis_research.identity SET version=999",
            "UPDATE openmis_research.identity SET version=1",
        ),
        (
            "UPDATE openmis_research._sqlx_migrations SET success=false",
            "UPDATE openmis_research._sqlx_migrations SET success=true",
        ),
        (
            "ALTER DATABASE om_data OWNER TO fixture",
            "ALTER DATABASE om_data OWNER TO om_research_owner",
        ),
        (
            "REVOKE SELECT ON openmis_research.space FROM om_reader",
            "GRANT SELECT ON openmis_research.space TO om_reader",
        ),
    ] {
        sqlx::query(change).execute(&mut pg).await.unwrap();
        Running::reject(&mut site.command(&db, "serve", true)).await;
        sqlx::query(undo).execute(&mut pg).await.unwrap();
        assert_eq!(db.catalog().await, before);
    }
    let unbound = Site::new(&db, "overlap");
    Running::reject(
        unbound
            .command(&db, "serve", true)
            .args([
                "--set",
                "control.database_name=om_data",
                "--set",
                "standalone.database_name=om_control",
            ])
            .env("OPENMIS_RESEARCH_URL", db.url("om_reader", "om_control"))
            .env(
                "OPENMIS_CONTROL_DATABASE_URL",
                db.url("om_control", "om_data"),
            ),
    )
    .await;
    assert_eq!(db.catalog().await, before);
}
#[tokio::test]
async fn unreachable_never_means_missing() {
    let db = Cluster::new().await;
    let site = Site::new(&db, "offline");
    let before = db.catalog().await;
    let mut cmd = site.command(&db, "serve", false);
    for (name, role, db) in [
        ("OPENMIS_RESEARCH_URL", "om_reader", "om_data"),
        ("OPENMIS_CONTROL_DATABASE_URL", "om_control", "om_control"),
    ] {
        cmd.env(
            name,
            format!("postgresql://{role}:test-private@127.0.0.1:1/{db}"),
        );
    }
    let err = Running::reject(&mut cmd).await;
    assert!(
        err.contains("unreachable") && err.contains("inspect"),
        "{err}"
    );
    assert_eq!(db.catalog().await, before);
}

#[tokio::test]
async fn authentication_and_transport_failures() {
    let db = Cluster::new().await;
    let site = Site::new(&db, "transport");
    let before = db.catalog().await;
    let mut pg = db.admin("postgres").await;
    sqlx::query("ALTER ROLE om_reader NOLOGIN")
        .execute(&mut pg)
        .await
        .unwrap();
    let rejected = Running::reject(&mut site.command(&db, "serve", true)).await;
    assert!(rejected.contains("authentication_failed"), "{rejected}");
    sqlx::query("ALTER ROLE om_reader LOGIN")
        .execute(&mut pg)
        .await
        .unwrap();
    for tls in [true, false] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let mut command = site.command(&db, "serve", false);
        for (name, role, database) in [
            ("OPENMIS_RESEARCH_URL", "om_reader", "om_data"),
            ("OPENMIS_CONTROL_DATABASE_URL", "om_control", "om_control"),
        ] {
            command.env(
                name,
                format!("postgresql://{role}:test-private@{address}/{database}?sslmode=require"),
            );
        }
        let peer = async {
            let (socket, _) = listener.accept().await.unwrap();
            if tls {
                socket.writable().await.unwrap();
                socket.try_write(b"N").unwrap();
            } else {
                tokio::time::sleep(std::time::Duration::from_secs(9)).await
            }
        };
        let (err, _) = tokio::join!(Running::reject(&mut command), peer);
        assert!(
            err.contains(if tls {
                "unreachable"
            } else {
                "database_timeout"
            }),
            "{err}"
        );
    }
    assert_eq!(before, db.catalog().await);
    assert!(!site.dir.join("state").exists());
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT to_regnamespace('openmis_bootstrap') IS NULL")
            .fetch_one(&mut pg)
            .await
            .unwrap()
    );
}
