"""Public immutable datasets and mutable attachments against actual native APIs."""

from files_crash import sha
from files_data import prepare
from files_dataset_states import DatasetStates
from files_lifecycle_observations import (
    comparison,
    directory,
    native_tree,
    oracle,
    path,
    preserved,
    rust_tree,
    upload,
)
from native_fixture import write_json


def run(fixture, client, size):
    data = prepare(fixture, client)
    owner = data["owner"]["id"]
    upload(fixture, client, owner, {"mutable ü.bin": b"A" * size})
    directory(fixture, client, owner, "directory ü")
    rust_afs = rust_tree(client, owner)
    states = DatasetStates(fixture, client, data)
    try:
        states.prepare()
        # Obtain independent AFS observations with Java as the exclusive writer.
        fixture.leave()
        native = oracle(fixture)
        try:
            native_afs = native_tree(native, owner)
        finally:
            fixture.reference.rpc("logout", [native.token])
        fixture.enter()
        client.rebind(fixture.ready)
        assert rust_tree(client, owner) == rust_afs
        baseline = fixture.preserve()
        comparisons, availability = {}, {}
        for label, name in (("afs_file", "/mutable ü.bin"), ("afs_directory", "/directory ü")):
            comparisons[label] = comparison({name: native_afs[name]}, {name: rust_afs[name]})
        expected_availability = {
            "physical_dss": "available",
            "missing_bytes": "unavailable",
            "archived_bytes": "archived",
            "linked_dataset": "external",
            "container_dataset": "container",
        }
        observations = {}
        for label, dataset in states.datasets.items():
            observed = states.observation(label)
            observations[label] = {k: v for k, v in observed.items() if k != "download"}
            actual_availability = (
                observed["page"]["storage"]["availability"]
                if observed["list_status"] == 200
                else "unavailable"
            )
            assert actual_availability == expected_availability[label], (label, observed)
            n = states.native[label]
            canonical = {
                "dataset_id": dataset["id"],
                "availability": {"LINK": "external", "CONTAINER": "container"}.get(
                    n["metadata"]["kind"],
                    "archived"
                    if n["metadata"]["status"] == "ARCHIVED"
                    else "available"
                    if n["download_success"]
                    else "unavailable",
                ),
                "download_success": n["download_success"],
            }
            public = {
                "dataset_id": dataset["id"],
                "availability": actual_availability,
                "download_success": observed["download_status"] == 200,
            }
            if label == "physical_dss":
                canonical["sha256"] = n["sha256"]
                public["sha256"] = sha(observed["download"])
            else:
                assert observed["download_status"] >= 400
                availability[label] = {
                    "reported_as_empty": observed["list_status"] == 200
                    and actual_availability == "available"
                    and not observed["page"]["items"],
                    "download_success": False,
                    "list_status": observed["list_status"],
                    "download_status": observed["download_status"],
                }
            comparisons[label] = comparison(canonical, public)
        write_json(fixture.root / "public-dataset-states.json", observations)
        immutable = {"before_sha256": comparisons["physical_dss"]["openmis"]["sha256"]}
        file = states.datasets["physical_dss"]["file"]
        move = {
            "destination_owner": {"kind": "objects", "id": owner},
            "destination_parent_id": None,
            "name": "attempt.bin",
        }
        for action, method, url, body in (
            (
                "replace",
                "POST",
                "/transfers",
                {
                    "target": {
                        "kind": "entity_file_replacement",
                        "file_id": file["id"],
                        "expected_revision": "immutable",
                    },
                    "files": [{"file_key": "0", "logical_path": "attempt.bin", "size_bytes": "1"}],
                },
            ),
            ("move", "POST", path(file["id"]) + "/move", move),
            ("rename", "POST", path(file["id"]) + "/move", dict(move, name="renamed.bin")),
            ("trash", "DELETE", path(file["id"]), None),
            (
                "restore",
                "POST",
                path(file["id"]) + "/restore",
                {"destination_parent_id": None, "name": "restored.bin"},
            ),
            ("purge", "DELETE", path(file["id"]) + "/trash", None),
        ):
            before = fixture.preserve()
            status, problem = client.request(method, url, body, "immutable")
            assert 400 <= status < 500, (action, status, problem)
            after = fixture.preserve()
            assert before == after, action
            immutable[action] = {
                "status": status,
                "native_effects": 0,
                "native_before": before,
                "native_after": after,
            }
        final = states.observation("physical_dss")
        assert final["download_status"] == 200
        immutable["after_sha256"] = sha(final["download"])
        result = {
            "comparisons": comparisons,
            "availability": availability,
            "immutable_dataset": immutable,
            "availability_fixture_scope": "Java updateDataSets marks a newly registered dataset archived; its bytes and another new dataset's bytes are retained outside the native store during reads, then restored exactly. Archive backend execution is not qualified.",
            **preserved(fixture, baseline, {owner}),
        }
    finally:
        states.restore()
    result["injected_missing_bytes_restored"] = True
    return result
