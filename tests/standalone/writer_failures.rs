use super::*;
use oidc_fixture::Fixture;
use support::fencing;
#[tokio::test]
async fn invalid_writer_or_capacity() {
    let db = Cluster::new().await;
    let site = Site::new(&db, "writer safety");
    let f = Fixture::start().await;
    site.configure(&f.issuer, None, true);
    let _server = site.start(&mut site.authorized(&db, "serve", true)).await;
    let token = site.login(&db, &f, "valid").await.unwrap();
    for setting in ["worker.max_running_jobs=81", "standalone.writer_role=other"] {
        Running::reject(
            site.authorized(&db, "worker", false)
                .args(["--set", setting]),
        )
        .await;
        assert!(!site.capabilities(&token).await);
        assert_ne!(site.save(&token, "LAB").await.status(), 202);
        fencing::empty(&db).await;
    }
    let mut control = db.admin("om_control").await;
    for (change, undo) in [
        (
            "UPDATE openmis_control.installation SET release_manifest=jsonb_set(release_manifest,'{database_versions}','{}')",
            "UPDATE openmis_control.installation SET release_manifest=jsonb_set(release_manifest,'{database_versions}','{\"om_data\":1}')",
        ),
        (
            "UPDATE openmis_control.installation SET release_manifest=jsonb_set(release_manifest,'{database_versions,extra}','1')",
            "UPDATE openmis_control.installation SET release_manifest=release_manifest #- '{database_versions,extra}'",
        ),
        (
            "INSERT INTO openmis_control.writer_fence(installation_id,old_epoch,inventory) SELECT id,epoch,'{}' FROM openmis_control.installation",
            "",
        ),
    ] {
        sqlx::query(change).execute(&mut control).await.unwrap();
        Running::reject(&mut site.authorized(&db, "worker", false)).await;
        assert!(!site.capabilities(&token).await);
        fencing::empty(&db).await;
        if !undo.is_empty() {
            sqlx::query(undo).execute(&mut control).await.unwrap();
        }
    }
}

#[tokio::test]
async fn interrupted_saves() {
    for stage in ["claimed", "writing", "prepared", "committed"] {
        eprintln!("interrupting {stage}");
        let db = Cluster::new().await;
        let site = Site::new(&db, "fenced recovery");
        let f = Fixture::start().await;
        site.configure(&f.issuer, None, true);
        let _server = site.start(&mut site.authorized(&db, "serve", true)).await;
        let token = site.login(&db, &f, "valid").await.unwrap();
        let mut c = db.admin("om_control").await;
        sqlx::raw_sql("CREATE ROLE om_recovery LOGIN NOINHERIT; GRANT om_writer TO om_recovery WITH INHERIT FALSE, SET TRUE;").execute(&mut c).await.unwrap();
        let mut worker = Running::spawn(&mut site.authorized(&db, "worker", false));
        for _ in 0..80 {
            if worker.0.try_wait().unwrap().is_some() {
                let errors = std::fs::read_to_string(db.root.join("pg.log")).unwrap();
                panic!(
                    "{stage}: {} {:?}",
                    worker.diagnostics(),
                    errors
                        .lines()
                        .filter(|l| l.contains("ERROR"))
                        .collect::<Vec<_>>()
                )
            }
            if site.capabilities(&token).await {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        }
        site.wait_admission(&token, true).await;
        let mut barrier = fencing::barrier(&db, stage).await;
        let stop = async {
            let pid = fencing::blocked(&mut barrier).await;
            drop(worker);
            sqlx::query("SELECT pg_terminate_backend($1,5000)")
                .bind(pid)
                .execute(&mut barrier)
                .await
                .unwrap();
            sqlx::query("SELECT pg_advisory_unlock_all()")
                .execute(&mut barrier)
                .await
                .unwrap();
        };
        let (response, _) = tokio::join!(site.save(&token, "LAB"), stop);
        sqlx::query(if stage == "writing" {
            "DROP FUNCTION openmis_research.pause_for_test() CASCADE"
        } else {
            "DROP FUNCTION openmis_control.pause_for_test() CASCADE"
        })
        .execute(&mut barrier)
        .await
        .unwrap();
        site.wait_admission(&token, false).await;
        let linked = stage != "claimed";
        let committed = stage == "committed";
        let (id, attempt, owner): (Option<String>, i64, Option<String>) =
            sqlx::query_as("SELECT operation_id,attempt,owner FROM openmis_control.job")
                .fetch_one(&mut c)
                .await
                .unwrap();
        assert_eq!(id.is_some(), linked, "{stage}");
        assert_eq!(attempt, 1);
        assert!(owner.is_some());
        if linked {
            assert_eq!(response.status(), 202, "{stage}");
            assert_eq!(
                response.json::<serde_json::Value>().await.unwrap()["id"],
                id.as_deref().unwrap()
            );
            let decision: Option<String> =
                sqlx::query_scalar("SELECT decision FROM openmis_control.operation")
                    .fetch_one(&mut c)
                    .await
                    .unwrap();
            assert_eq!(decision.as_deref(), committed.then_some("commit"));
        } else {
            assert_ne!(response.status(), 202)
        }
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pg_prepared_xacts")
                .fetch_one(&mut c)
                .await
                .unwrap(),
            i64::from(stage == "prepared"),
            "{stage}"
        );
        sqlx::query(
            "UPDATE openmis_control.job SET lease_until=clock_timestamp()-interval '1 second'",
        )
        .execute(&mut c)
        .await
        .unwrap();
        Running::reject(&mut site.authorized(&db, "worker", false)).await;
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT epoch FROM openmis_control.installation")
                .fetch_one(&mut c)
                .await
                .unwrap(),
            1
        );
        fencing::fence_and_resolve(
            &db,
            site.binding()["cluster"].as_str().unwrap(),
            id.as_deref(),
        )
        .await;
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pg_prepared_xacts")
                .fetch_one(&mut c)
                .await
                .unwrap(),
            0
        );
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM openmis_control.job WHERE (owner IS NOT NULL AND state<>'completed') OR lease_until IS NOT NULL").fetch_one(&mut c).await.unwrap(),0);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM openmis_research.space s JOIN openmis_research.enrollment e ON e.identity_id=s.actor WHERE operation_id=$1").bind(&id).fetch_one(&mut db.admin("om_data").await).await.unwrap(),i64::from(committed));
        if let Some(id) = id {
            let outcome: (String, String) =
                sqlx::query_as("SELECT state,decision FROM openmis_control.operation WHERE id=$1")
                    .bind(&id)
                    .fetch_one(&mut c)
                    .await
                    .unwrap();
            assert_eq!(
                outcome,
                if committed {
                    ("completed".into(), "commit".into())
                } else {
                    ("failed".into(), "abort".into())
                }
            );
            assert_eq!(
                site.save(&token, "LAB")
                    .await
                    .json::<serde_json::Value>()
                    .await
                    .unwrap()["id"],
                id
            );
            if committed {
                site.completed(&token, &id).await;
            }
        }
    }
}

#[tokio::test]
async fn registration_loss_and_stale_generation() {
    for fault in ["zero", "registration", "stale", "open"] {
        let db = Cluster::with_capacity(if fault == "zero" { 0 } else { 80 }).await;
        let site = Site::new(&db, fault);
        let f = Fixture::start().await;
        site.configure(&f.issuer, None, true);
        let _server = site.start(&mut site.authorized(&db, "serve", true)).await;
        let token = site.login(&db, &f, "valid").await.unwrap();
        let mut pg = db.admin("om_control").await;
        if fault == "zero" {
            let diagnostic = Running::reject(&mut site.authorized(&db, "worker", false)).await;
            assert!(diagnostic.contains("capacity"), "{diagnostic}");
            fencing::empty(&db).await;
        } else {
            if fault == "open" {
                sqlx::raw_sql("CREATE FUNCTION openmis_control.block_open() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN NEW.release_manifest=jsonb_set(NEW.release_manifest,'{database_versions,extra}','1'); RETURN NEW; END $$; CREATE TRIGGER change_inventory BEFORE UPDATE ON openmis_control.installation FOR EACH ROW EXECUTE FUNCTION openmis_control.block_open()").execute(&mut pg).await.unwrap();
                let e = Running::reject(&mut site.authorized(&db, "worker", false)).await;
                assert!(e.contains("coordinator_unavailable"), "{e}");
                fencing::empty(&db).await;
                sqlx::raw_sql("DROP FUNCTION openmis_control.block_open() CASCADE; UPDATE openmis_control.installation SET release_manifest=release_manifest #- '{database_versions,extra}'").execute(&mut pg).await.unwrap();
            }
            let _worker = Running::spawn(&mut site.authorized(&db, "worker", false));
            site.wait_admission(&token, true).await;
            if fault == "stale" {
                sqlx::query("UPDATE openmis_control.installation SET epoch=epoch+1")
                    .execute(&mut pg)
                    .await
                    .unwrap();
            } else {
                sqlx::query("SELECT pg_terminate_backend(pid,5000) FROM pg_stat_activity WHERE application_name='openmis-standalone-worker'").execute(&mut pg).await.unwrap();
            }
            site.wait_admission(&token, false).await;
        }
        assert!(!site.capabilities(&token).await);
        assert_ne!(site.save(&token, "LAB").await.status(), 202);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT (SELECT count(*) FROM openmis_control.job)+(SELECT count(*) FROM openmis_control.operation)+(SELECT count(*) FROM pg_prepared_xacts)").fetch_one(&mut pg).await.unwrap(),0);
        assert!(site.spaces(&token).await.is_empty());
    }
}
