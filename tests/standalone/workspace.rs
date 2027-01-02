use super::*;
use oidc_fixture::Fixture;
use serde_json::{Value, json};
use std::time::Duration;
impl Site {
    pub async fn capabilities(&self, token: &str) -> bool {
        let v: Value = self
            .get(token, "capabilities")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(v["entity_kinds"], json!(["spaces"]), "{v}");
        let ops = v["operations"].as_array().unwrap();
        assert!(!ops.contains(&json!("update_entity")));
        let enabled = v["write_mode"] == "enabled";
        assert_eq!(ops.contains(&json!("create_entity")), enabled);
        enabled
    }
    pub async fn wait_admission(&self, token: &str, enabled: bool) {
        for _ in 0..100 {
            if self.capabilities(token).await == enabled {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("admission never reached {enabled}");
    }
    pub async fn save(&self, token: &str, code: &str) -> reqwest::Response {
        reqwest::Client::new()
            .post(format!("{}/api/v1/entities/spaces", self.origin))
            .bearer_auth(token)
            .header("idempotency-key", "standalone-space-0001")
            .json(&json!({"code":code,"description":"Research"}))
            .send()
            .await
            .unwrap()
    }
    pub async fn spaces(&self, token: &str) -> Vec<Value> {
        let v: Value = self
            .get(token, "entities/spaces")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        v["items"]
            .as_array()
            .unwrap_or_else(|| panic!("{v}"))
            .clone()
    }
    pub async fn completed(&self, token: &str, id: &str) -> Value {
        for _ in 0..120 {
            let op: Value = self
                .get(token, &format!("operations/{id}"))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(op["id"], id, "{op}");
            if op["state"] == "completed" {
                return op;
            }
            assert_ne!(op["state"], "failed", "{op}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("operation did not complete");
    }
}
#[tokio::test]
async fn first_save_and_replay() {
    for offline in [false, true] {
        let db = Cluster::new().await;
        let site = Site::new(&db, "workspace");
        let f = Fixture::start().await;
        if offline {
            drop(site.start(&mut site.command(&db, "serve", true)).await);
            site.configure(
                &f.issuer,
                Some(site.binding()["installation_id"].as_str().unwrap()),
                false,
            );
            assert!(
                site.authorized(&db, "standalone enroll-admin", false)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        }
        site.configure(&f.issuer, None, true);
        let server = site
            .start(&mut site.authorized(&db, "serve", !offline))
            .await;
        let token = site.login(&db, &f, "valid").await.unwrap();
        assert!(site.spaces(&token).await.is_empty());
        assert!(!site.capabilities(&token).await);
        assert_ne!(site.save(&token, "LAB").await.status(), 202);
        let mut worker = Running::spawn(&mut site.authorized(&db, "worker", false));
        for _ in 0..100 {
            if let Some(status) = worker.0.try_wait().unwrap() {
                panic!("worker {status}: {}", worker.diagnostics());
            }
            if site.capabilities(&token).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        site.wait_admission(&token, true).await;
        let r = site.save(&token, "LAB").await;
        assert_eq!(r.status(), 202, "{}", r.text().await.unwrap());
        let op = r.json::<Value>().await.unwrap();
        let id = op["id"].as_str().unwrap();
        let original = site.completed(&token, id).await;
        let spaces = site.spaces(&token).await;
        assert_eq!(spaces.len(), 1);
        let space = spaces[0]["id"].as_str().unwrap();
        assert!(
            site.get(&token, &format!("entities/spaces/{space}"))
                .send()
                .await
                .unwrap()
                .status()
                .is_success()
        );
        drop(worker);
        site.wait_admission(&token, false).await;
        drop(server);
        let _server = site.start(&mut site.authorized(&db, "serve", false)).await;
        let _worker = Running::spawn(&mut site.authorized(&db, "worker", false));
        site.wait_admission(&token, true).await;
        assert_eq!(
            site.save(&token, "LAB")
                .await
                .json::<Value>()
                .await
                .unwrap()["id"],
            id
        );
        assert_eq!(site.completed(&token, id).await, original);
        assert_eq!(site.save(&token, "OTHER").await.status(), 409);
        assert_eq!(site.spaces(&token).await, spaces);
        let rows:Vec<(String,String,bool)>=sqlx::query_as("SELECT s.id,s.operation_id,s.actor=e.identity_id FROM openmis_research.space s CROSS JOIN openmis_research.enrollment e").fetch_all(&mut db.admin("om_data").await).await.unwrap();
        assert_eq!(rows, [(space.to_owned(), id.to_owned(), true)]);
    }
}
