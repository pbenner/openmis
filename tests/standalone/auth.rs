use super::*;
use oidc_fixture::{Fixture, REDIRECT, SECRET};
use serde_json::{Value, json};
use std::{fs, process::Command};

impl Site {
    pub fn configure(&self, issuer: &str, pin: Option<&str>, writes: bool) {
        fs::write(
            self.dir.join("providers.toml"),
            format!(
                r#"
origin="https://research.example"
[[providers]]
id="lab"
label="Lab"
kind="oidc"
endpoint="{issuer}"
client_id="fixture-client"
client_secret_env="LAB_SECRET"
redirect_uri="{REDIRECT}"
allow_loopback_plaintext=true
"#
            ),
        )
        .unwrap();
        let mut cfg = fs::read_to_string(&self.config).unwrap();
        if !cfg.contains("admin_provider") {
            cfg=cfg.replace("[standalone]","[standalone]\nadmin_provider='lab'\nadmin_subject='stable-subject'\nwriter_role='om_writer'");
            cfg.push_str("\n[auth]\nproviders_file='providers.toml'\n");
        }
        if let Some(id) = pin {
            cfg = cfg.replace(
                "[standalone]",
                &format!("[standalone]\nexpected_installation_id='{id}'"),
            );
        }
        if writes {
            cfg = cfg.replace("write_admission = false", "write_admission = true");
        }
        fs::write(&self.config, cfg).unwrap();
    }
    pub fn authorized(&self, db: &Cluster, action: &str, setup: bool) -> Command {
        let mut cmd = self.command(db, action, setup);
        cmd.env("LAB_SECRET", SECRET);
        if action == "worker" {
            cmd.env(
                "OPENMIS_WORKER_DATABASE_URL",
                db.url("om_writer", "om_data"),
            );
        }
        if action == "standalone enroll-admin" {
            cmd.env(
                "OPENMIS_RESEARCH_OWNER_URL",
                db.url("om_research_owner", "om_data"),
            );
        }
        cmd
    }
    pub async fn login(&self, db: &Cluster, fixture: &Fixture, variant: &str) -> Option<String> {
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let post = |path: &str| {
            client
                .post(format!("{}/api/v1/auth/{path}", self.origin))
                .header("origin", "https://research.example")
        };
        let challenge:Value=post("sessions").json(&json!({"provider_id":"lab","mode":"browser_redirect","session_mode":"bearer","redirect_uri":REDIRECT})).send().await.unwrap().json().await.unwrap();
        let id = challenge["challenge_id"]
            .as_str()
            .unwrap_or_else(|| panic!("{challenge}"));
        let transient: Value =
            sqlx::query_scalar("SELECT transient FROM openmis_control.login_challenge WHERE id=$1")
                .bind(id)
                .fetch_one(&mut db.admin("om_control").await)
                .await
                .unwrap();
        fixture.response(&serde_json::from_value(transient).unwrap(), variant);
        let url = url::Url::parse(challenge["authorization_url"].as_str().unwrap()).unwrap();
        let state = url.query_pairs().find(|p| p.0 == "state").unwrap().1;
        let response=post("sessions/complete").json(&json!({"challenge_id":id,"provider_response":{"state":state,"code":"fixture-code"}})).send().await.unwrap();
        if !response.status().is_success() {
            assert!(
                response.status().is_client_error(),
                "{:?}",
                response.status()
            );
            return None;
        }
        Some(
            response.json::<Value>().await.unwrap()["access_token"]
                .as_str()
                .unwrap()
                .into(),
        )
    }
    pub fn get(&self, token: &str, path: &str) -> reqwest::RequestBuilder {
        reqwest::Client::new()
            .get(format!("{}/api/v1/{path}", self.origin))
            .bearer_auth(token)
    }
}
#[tokio::test]
async fn offline_enrollment() {
    let db = Cluster::new().await;
    let site = Site::new(&db, "offline enrollment");
    let f = Fixture::start().await;
    let server = site.start(&mut site.command(&db, "serve", true)).await;
    let binding = site.binding();
    site.configure(
        &f.issuer,
        Some(binding["installation_id"].as_str().unwrap()),
        false,
    );
    let enroll = || site.authorized(&db, "standalone enroll-admin", false);
    assert!(
        Running::reject(&mut enroll())
            .await
            .contains("services_active")
    );
    drop(server);
    assert!(
        Running::reject(&mut site.authorized(&db, "serve", false))
            .await
            .contains("enrollment_required")
    );
    Running::reject(enroll().args(["--set", "standalone.expected_installation_id=other"])).await;
    Running::reject(enroll().env("OPENMIS_RESEARCH_OWNER_URL", db.url("om_writer", "om_data")))
        .await;
    Running::reject(enroll().args(["--set", "standalone.writer_role=fixture"])).await;
    let mut owner = db.admin("om_data").await;
    sqlx::query("ALTER TABLE openmis_research.administrator ADD CONSTRAINT refuse CHECK(false)")
        .execute(&mut owner)
        .await
        .unwrap();
    Running::reject(&mut enroll()).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM openmis_research.enrollment")
            .fetch_one(&mut owner)
            .await
            .unwrap(),
        0
    );
    sqlx::query("ALTER TABLE openmis_research.administrator DROP CONSTRAINT refuse")
        .execute(&mut owner)
        .await
        .unwrap();
    let a = Running::spawn(&mut enroll());
    let b = Running::spawn(&mut enroll());
    let outcomes = [a, b].map(|mut p| p.0.wait().unwrap().success());
    assert_eq!(outcomes.iter().filter(|v| **v).count(), 1);
    Running::reject(&mut enroll()).await;
    let _server = site.start(&mut site.authorized(&db, "serve", false)).await;
    assert!(site.login(&db, &f, "valid").await.is_some());
}
#[tokio::test]
async fn first_admin_and_revocation() {
    let db = Cluster::new().await;
    let site = Site::new(&db, "first admin");
    let f = Fixture::start().await;
    site.configure(&f.issuer, None, false);
    let server = site.start(&mut site.authorized(&db, "serve", true)).await;
    assert!(site.login(&db, &f, "signature").await.is_none());
    assert!(site.login(&db, &f, "unrelated").await.is_none());
    let token = site.login(&db, &f, "valid").await.unwrap();
    assert!(
        site.get(&token, "auth/session")
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    assert_eq!(
        reqwest::Client::new()
            .post(format!("{}/api/v1/standalone/enroll-admin", site.origin))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    let mut pg = db.admin("om_data").await;
    assert_eq!(
        sqlx::query("DELETE FROM openmis_research.administrator")
            .execute(&mut pg)
            .await
            .unwrap()
            .rows_affected(),
        1
    );
    assert_eq!(
        site.get(&token, "auth/session")
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    drop(server);
    Running::reject(
        site.authorized(&db, "serve", false)
            .args(["--set", "standalone.admin_subject=other"]),
    )
    .await;
    site.configure(
        &f.issuer,
        Some(site.binding()["installation_id"].as_str().unwrap()),
        false,
    );
    Running::reject(&mut site.authorized(&db, "standalone enroll-admin", false)).await;
    let _restart = site.start(&mut site.authorized(&db, "serve", false)).await;
    assert!(site.login(&db, &f, "valid").await.is_none());
}
