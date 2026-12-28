use openmis_compatibility::openbis_7_0::{
    lifecycle::{DeletionGraph, LifecycleNode, LifecycleSelection},
    mutations::MutationError,
    records::RecordKind,
};
use serde_json::Value;
use std::collections::BTreeSet;

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../fixtures/openbis-7.0.0/lifecycle-observations.json"
    ))
    .unwrap()
}
fn graph(state: &Value) -> DeletionGraph {
    let mut nodes = Vec::new();
    for (name, kind) in [
        ("experiment", RecordKind::Collections),
        ("sample", RecordKind::Objects),
        ("dataset", RecordKind::Datasets),
    ] {
        for r in state[name]["rows"].as_array().unwrap() {
            nodes.push(LifecycleNode {
                kind,
                key: r["id"].as_i64().unwrap(),
                deletion: r["del_id"].as_i64(),
                original_deletion: r["orig_del"].as_i64(),
                collection: r["expe_id"].as_i64(),
                object: r["samp_id"].as_i64(),
                container_object: r["samp_id_part_of"].as_i64(),
            });
        }
    }
    let known: BTreeSet<_> = nodes
        .iter()
        .filter(|n| n.kind == RecordKind::Datasets)
        .map(|n| n.key)
        .collect();
    let components = state["relations"]["data_set_relationships_all"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["relationship_id"] == 3 && r["del_id"].is_null())
        .map(|r| {
            (
                r["data_id_parent"].as_i64().unwrap(),
                r["data_id_child"].as_i64().unwrap(),
            )
        })
        .filter(|(p, c)| known.contains(p) || known.contains(c))
        .collect();
    DeletionGraph::new(nodes, components).unwrap()
}

#[test]
fn deletion_closures_match_every_captured_native_batch() {
    let fixture = fixture();
    let mut compared = 0;
    for (name, result) in fixture["results"].as_object().unwrap() {
        let Some(deletion) = result["result"]["techId"].as_i64() else {
            continue;
        };
        let before = &fixture["states"][format!("{name}_before")];
        let after = &fixture["states"][name];
        let mut roots = BTreeSet::new();
        let mut expected = BTreeSet::new();
        for (table, kind) in [
            ("experiment", RecordKind::Collections),
            ("sample", RecordKind::Objects),
            ("dataset", RecordKind::Datasets),
        ] {
            for r in after[table]["rows"].as_array().unwrap() {
                let key = (kind, r["id"].as_i64().unwrap());
                if r["orig_del"].as_i64() == Some(deletion) {
                    roots.insert(key);
                }
                if r["del_id"].as_i64() == Some(deletion) {
                    expected.insert(key);
                }
            }
        }
        assert_eq!(roots.len(), 1, "{name}");
        let actual = graph(before).delete(*roots.first().unwrap()).unwrap();
        assert_eq!(actual.members, expected, "{name}");
        assert_eq!(actual.roots, roots, "{name}");
        compared += 1;
    }
    assert!(
        compared >= 9,
        "All captured successful deletions must be compared"
    );
}

#[test]
fn native_component_owner_guard_and_previous_batches_are_preserved() {
    let f = fixture();
    let before = &f["states"]["component_without_container_before"];
    let key = before["dataset"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["code"].as_str().unwrap().ends_with("_B"))
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    assert_eq!(
        graph(before).delete((RecordKind::Datasets, key)),
        Err(MutationError::Conflict)
    );
    let state = &f["states"]["collection_with_predeleted_dataset"];
    let deletion = state["experiment"]["rows"][0]["del_id"].as_i64().unwrap();
    let selection = graph(state).restore(deletion).unwrap();
    let before_restore = graph(state);
    assert!(
        selection
            .members
            .iter()
            .all(|id| before_restore.node(*id).unwrap().deletion == Some(deletion))
    );
    assert_eq!(
        selection.members.len(),
        5,
        "The earlier independent dataset remains in its own batch"
    );
}

#[test]
fn shared_components_cycles_missing_edges_and_oversized_graphs_fail_closed() {
    let node = |key| LifecycleNode {
        kind: RecordKind::Datasets,
        key,
        deletion: None,
        original_deletion: None,
        collection: Some(1),
        object: None,
        container_object: None,
    };
    let graph = DeletionGraph::new(vec![node(1), node(2), node(3)], vec![(1, 3), (2, 3)]).unwrap();
    let result = graph.delete((RecordKind::Datasets, 1)).unwrap();
    assert_eq!(
        result,
        LifecycleSelection {
            roots: BTreeSet::from([(RecordKind::Datasets, 1)]),
            members: BTreeSet::from([(RecordKind::Datasets, 1)])
        }
    );
    assert!(matches!(
        DeletionGraph::new(vec![node(1)], vec![(1, 2)]),
        Err(MutationError::Unsupported)
    ));
    assert!(matches!(
        DeletionGraph::new(vec![node(1), node(2)], vec![(1, 2), (2, 1)]),
        Err(MutationError::Unsupported)
    ));
    assert!(matches!(
        DeletionGraph::new((1..=4097).map(node).collect(), vec![]),
        Err(MutationError::Unsupported)
    ));
}
