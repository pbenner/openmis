use super::*;
use support::barriers;
#[tokio::test]
async fn interrupted_setup() {
    if std::env::var_os("INTERRUPT_PHASE").is_some() {
        barriers::crash_child().await;
        return;
    }
    for stage in [
        "reserved",
        "creating_control",
        "control_created",
        "control_migrated",
        "control_marked",
        "control_bound",
        "creating_research",
        "research_created",
        "research_marked",
        "pair_bound",
        "sealed",
        "research_ready",
        "control_ready",
    ] {
        let db = Cluster::new().await;
        let site = Site::new(&db, "retry");
        barriers::interrupt(&db, stage);
        let mut pg = db.admin("postgres").await;
        let id: String = sqlx::query_scalar(
            "SELECT DISTINCT installation_id FROM openmis_bootstrap.reservation",
        )
        .fetch_one(&mut pg)
        .await
        .unwrap();
        let before = db.catalog().await;
        Running::reject(&mut site.command(&db, "serve", false)).await;
        assert_eq!(before, db.catalog().await);
        if matches!(
            stage,
            "creating_control"
                | "control_created"
                | "control_migrated"
                | "creating_research"
                | "research_created"
        ) {
            let e = Running::reject(&mut site.command(&db, "serve", true)).await;
            assert!(
                e.contains("inspection") || e.contains("unexpected_store"),
                "{stage}: {e}"
            );
            assert_eq!(before, db.catalog().await);
            continue;
        }
        let mut cmd = site.command(&db, "serve", true);
        if stage == "control_ready" {
            cmd.args([
                "--set",
                &format!("standalone.expected_installation_id={id}"),
            ]);
        } else {
            Running::reject(
                site.command(&db, "serve", true)
                    .env_remove("OPENMIS_CONTROL_OWNER_URL"),
            )
            .await;
            assert_eq!(before, db.catalog().await);
        }
        if before.len() == 5 {
            sqlx::query("ALTER ROLE om_setup NOCREATEDB")
                .execute(&mut pg)
                .await
                .unwrap();
        }
        let _server = site.start(&mut cmd).await;
        assert_eq!(site.binding()["installation_id"], id, "{stage}");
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
#[tokio::test]
async fn race() {
    let db = Cluster::new().await;
    let a = Site::new(&db, "one");
    let b = Site::new(&db, "two");
    let mut lock = db.admin("postgres").await;
    sqlx::query("SELECT pg_advisory_lock(hashtextextended('openmis/bootstrap/om_control',0))")
        .execute(&mut lock)
        .await
        .unwrap();
    let mut first = a.command(&db, "serve", true);
    let mut second = b.command(&db, "serve", true);
    let release = async {
        for _ in 0..150 {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_locks WHERE locktype='advisory' AND NOT granted",
            )
            .fetch_one(&mut lock)
            .await
            .unwrap();
            if waiting == 2 {
                sqlx::query("SELECT pg_advisory_unlock_all()")
                    .execute(&mut lock)
                    .await
                    .unwrap();
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
        panic!("both starters must contend on the same pair");
    };
    let (_a, _b, ()) = tokio::join!(a.start(&mut first), b.start(&mut second), release);
    assert_eq!(a.binding(), b.binding());
}

#[tokio::test]
async fn maintenance_loss_competing_creator_and_partial_reservation() {
    for step in ["lock_loss", "duplicate", "missing", "grants", "overlap"] {
        let db = Cluster::new().await;
        let site = Site::new(&db, "reservation");
        barriers::interrupt(
            &db,
            match step {
                "missing" | "grants" | "overlap" => "control_bound",
                other => other,
            },
        );
        let mut pg = db.admin("postgres").await;
        let before = db.catalog().await;
        assert_eq!(before.len(), 4);
        let mut command = site.command(&db, "serve", true);
        match step {
            "missing" => {
                sqlx::query("DELETE FROM openmis_bootstrap.reservation WHERE target='om_data'")
                    .execute(&mut pg)
                    .await
                    .unwrap();
            }
            "grants" => {
                sqlx::query("GRANT UPDATE ON openmis_bootstrap.reservation TO om_reader")
                    .execute(&mut pg)
                    .await
                    .unwrap();
            }
            "overlap" => {
                command
                    .args(["--set", "standalone.database_name=other"])
                    .env("OPENMIS_RESEARCH_URL", db.url("om_reader", "other"))
                    .env(
                        "OPENMIS_RESEARCH_OWNER_URL",
                        db.url("om_research_owner", "other"),
                    );
            }
            "lock_loss" => {
                assert_eq!(
                    sqlx::query_scalar::<_, String>(
                        "SELECT DISTINCT phase FROM openmis_bootstrap.reservation"
                    )
                    .fetch_one(&mut pg)
                    .await
                    .unwrap(),
                    "creating_control"
                );
                let _server = site.start(&mut command).await;
                continue;
            }
            "duplicate" => {
                assert!(
                    sqlx::query_scalar::<_, bool>(
                        "SELECT to_regnamespace('openmis_control') IS NULL"
                    )
                    .fetch_one(&mut db.admin("om_control").await)
                    .await
                    .unwrap()
                );
            }
            _ => unreachable!(),
        }
        Running::reject(&mut command).await;
        assert_eq!(before, db.catalog().await);
        assert!(!site.dir.join("state").exists());
    }
}
