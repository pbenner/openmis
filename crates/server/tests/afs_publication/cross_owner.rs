//! Executes the native-observed cross-owner semantics through all configured
//! participants. Uses fixture identities; this is not public API acceptance.
use super::*;
use openmis_compatibility::openbis_7_0::afs::AfsAccess;
use openmis_coordination::storage_participant::{StorageParticipant, StorageTree};
use openmis_server::services::files::AfsStager;
use sha2::{Digest, Sha256};

fn files(tree: &StorageTree) -> BTreeMap<String, String> {
    tree.entries()
        .iter()
        .filter(|(_, v)| !v.is_directory())
        .map(|(p, v)| {
            let v = serde_json::to_value(v).unwrap();
            (
                p.strip_prefix(tree.root()).unwrap().into(),
                v["digest"].as_str().unwrap().into(),
            )
        })
        .collect()
}
async fn catalog(f: &model_fixture::Fixture, owner: &str) -> Option<Value> {
    sqlx::query_scalar("SELECT jsonb_build_object('dataset',to_jsonb(d),'physical',to_jsonb(e),'owner',to_jsonb(s)) FROM data_all d JOIN external_data e ON e.id=d.id JOIN samples_all s ON s.id=d.samp_id WHERE d.code=$1").bind(owner).fetch_optional(&f.native).await.unwrap()
}
struct Verify<'a> {
    f: &'a model_fixture::Fixture,
    aux: &'a [fixture::Auxiliary],
    driver: &'a StorageParticipant,
    owners: [&'a str; 2],
    locations: [&'a CommittedLocation; 2],
    catalogs: [Option<Value>; 2],
    before: [BTreeMap<String, String>; 2],
    after: [BTreeMap<String, String>; 2],
    messages: i64,
}
impl ResultVerifier for Verify<'_> {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        let committed = v.outcome == Outcome::Commit;
        let mut registered = 0;
        for i in 0..2 {
            let actual = catalog(self.f, self.owners[i]).await;
            if committed && self.catalogs[i].is_none() {
                let actual = actual.unwrap();
                assert_eq!(actual["dataset"]["code"], self.owners[i]);
                assert_eq!(actual["dataset"]["afs_data"], true);
                assert_eq!(
                    actual["dataset"]["pers_id_registerer"].to_string(),
                    self.f.actor
                );
                assert_eq!(actual["owner"]["perm_id"], self.owners[i]);
                registered += 1;
            } else {
                assert_eq!(actual, self.catalogs[i]);
            }
            let selected = OwnerTree::capture(self.driver, self.locations[i], 128, 65536)
                .await
                .unwrap();
            // An absent initial hierarchy is captured at an ancestor, with no files.
            let tree = self
                .driver
                .inspect_tree(selected.location(), 128, 65536)
                .await;
            let actual = match tree {
                Ok(tree) => files(&tree),
                Err(_) => {
                    assert!(self.catalogs[i].is_none() && !committed);
                    BTreeMap::new()
                }
            };
            assert_eq!(
                actual,
                if committed {
                    &self.after[i]
                } else {
                    &self.before[i]
                }
                .clone()
            );
        }
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM messages")
                .fetch_one(&self.aux[0].pool)
                .await
                .unwrap(),
            self.messages + registered
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM data_sets WHERE code=ANY($1)")
                .bind(self.owners.to_vec())
                .fetch_one(&self.aux[1].pool)
                .await
                .unwrap(),
            0
        );
        Ok(())
    }
}
pub async fn run(
    f: &model_fixture::Fixture,
    aux: &[fixture::Auxiliary],
    coordinator: &Coordinator,
    driver: &StorageParticipant,
    service: Arc<AfsCatalog>,
    first: &str,
    stager: &AfsStager,
) {
    let second: String = sqlx::query_scalar("SELECT s.perm_id FROM samples_all s JOIN sample_types t ON t.id=s.saty_id WHERE s.space_id IS NOT NULL AND s.expe_id IS NULL AND s.del_id IS NULL AND NOT s.frozen AND NOT t.is_managed_internally AND s.immutable_data_timestamp IS NULL AND s.perm_id<>$1 AND NOT EXISTS(SELECT 1 FROM data_all d WHERE d.code=s.perm_id) ORDER BY s.id LIMIT 1").bind(first).fetch_one(&f.native).await.unwrap();
    let owners = [first, second.as_str()];
    let digest = format!("{:x}", Sha256::digest(b"coordinated native content"));
    let history = ["2025_01_01_00_00_00_000", "2025_01_01_00_00_00_001"];
    let mut before = [
        BTreeMap::from([("/folder/file".into(), digest.clone())]),
        BTreeMap::new(),
    ];
    before[0].extend(history.map(|name| {
        (
            format!("/folder/.afs.snapshots/file/{name}"),
            digest.clone(),
        )
    }));
    for (index, copy, reverse, abort, source, target) in [
        (0, true, false, true, "/folder/file", "/copied"),
        (1, true, false, false, "/folder/file", "/copied"),
        (2, true, false, false, "/folder", "/copied-folder"),
        (3, false, false, false, "/folder", "/moved-folder"),
        (4, false, true, false, "/moved-folder/file", "/moved"),
    ] {
        let (src, dst) = if reverse { (1, 0) } else { (0, 1) };
        let source_place = Place {
            owner: owners[src].into(),
            path: LogicalPath::parse(source).unwrap(),
        };
        let target_place = Place {
            owner: owners[dst].into(),
            path: LogicalPath::parse(target).unwrap(),
        };
        let command = if copy {
            Command::Copy {
                source: source_place,
                target: target_place,
            }
        } else {
            Command::Move {
                source: source_place,
                target: target_place,
            }
        };
        let owner = |i: usize| Owner {
            kind: RecordClass::Object,
            id: owners[i].into(),
        };
        let staged = stager
            .stage(
                &f.actor,
                chrono::Utc::now().timestamp(),
                BTreeMap::from([(owners[0].into(), owner(0)), (owners[1].into(), owner(1))]),
                command,
                |_| unreachable!(),
                None,
            )
            .await
            .unwrap_or_else(|e| panic!("cross-owner staging {index}: {e}"));
        let locations: Vec<_> = owners
            .iter()
            .map(|id| {
                staged
                    .owners
                    .iter()
                    .find(|o| o.owner.id == *id)
                    .unwrap()
                    .location
                    .clone()
            })
            .collect();
        let locations = [&locations[0], &locations[1]];
        assert_eq!(
            staged
                .owners
                .iter()
                .find(|o| o.owner.id == owners[src])
                .unwrap()
                .access,
            if copy {
                AfsAccess::Read
            } else {
                AfsAccess::Write
            }
        );
        assert_eq!(
            staged
                .owners
                .iter()
                .find(|o| o.owner.id == owners[dst])
                .unwrap()
                .access,
            AfsAccess::Write
        );
        let mut after = before.clone();
        if index <= 1 {
            after[1].insert("/copied".into(), digest.clone());
        } else if index <= 3 {
            if !copy {
                after[0].clear();
            }
            after[1].insert(format!("{target}/file"), digest.clone());
            after[1].extend(history.map(|name| {
                (
                    format!("{target}/.afs.snapshots/file/{name}"),
                    digest.clone(),
                )
            }));
        } else {
            after[0].insert(target.into(), digest.clone());
            after[0].extend(
                history.map(|name| (format!("/.afs.snapshots/moved/{name}"), digest.clone())),
            );
            if !copy {
                after[1].retain(|p, _| !p.starts_with("/moved-folder/"));
            }
        }
        let verify = Verify {
            f,
            aux,
            driver,
            owners,
            locations,
            catalogs: [catalog(f, first).await, catalog(f, &second).await],
            before: before.clone(),
            after: after.clone(),
            messages: sqlx::query_scalar("SELECT count(*) FROM messages")
                .fetch_one(&aux[0].pool)
                .await
                .unwrap(),
        };
        let work = mutation::Work {
            catalog: service.clone(),
            actor: f.actor.clone(),
            owner: owner(dst),
            location: locations[dst].clone(),
            sources: staged
                .owners
                .into_iter()
                .filter(|o| o.owner.id != owners[dst])
                .collect(),
            storage: Some(staged.publication),
            plan: None,
            expire: abort,
            extension: None,
        };
        let request = OperationRequest {
            principal: f.actor.clone(),
            idempotency_key: format!("cross-owner-publication-{index}"),
            identity: RequestIdentity {
                operation_id: if copy {
                    "copy_entity_file"
                } else {
                    "move_entity_file"
                }
                .into(),
                target: owners[dst].into(),
                payload: json!({"fixture_cross_owner":true}),
                preconditions: BTreeMap::new(),
            },
        };
        let Execution::Resolved(proof) = coordinator
            .execute(request.clone(), work, &verify)
            .await
            .unwrap()
        else {
            panic!("cross-owner plan must resolve")
        };
        let receipt = f.publication.publish(proof).await.unwrap();
        assert_eq!(
            receipt.state,
            if abort {
                OperationState::Failed
            } else {
                OperationState::Completed
            }
        );
        assert_eq!(f.store.participants(&receipt.id, 1).await.unwrap().len(), 4);
        assert!(matches!(
            coordinator
                .execute(request, ReplayOnly, &verify)
                .await
                .unwrap(),
            Execution::Replay(_)
        ));
        if !abort {
            before = after;
        }
    }
}
