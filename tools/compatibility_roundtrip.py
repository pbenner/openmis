"""Measured native-record cycle steps; no step self-certifies compatibility."""

import json
from copy import deepcopy

from compatibility_generation import command, read_snapshot
from native_fixture import write_json


def legacy_edits(reference, created, output, *, cycle):
    """Use native Java operations on the Rust-created hierarchy and retain replies."""
    from native_oracle import NativeOracle, dto, type_id

    output.mkdir(mode=0o700)
    oracle = NativeOracle(reference, {"namespace": "OM_FIXTURE"}, client_directory="client")
    token = reference.login()
    receipts = []

    def identity(label, kind):
        return dto(
            f"{kind}.id.{kind.capitalize()}PermId", permId=created[label]["result"]["value"]["id"]
        )

    def request(label, method, values):
        write_json(output / (label + "-request.json"), {"method": method, "values": values})
        result = oracle.request(method, [token, values])
        receipt = {"label": label, "method": method, "result": result}
        write_json(output / (label + "-reply.json"), receipt)
        receipts.append(receipt)
        write_json(
            output / "edits.json",
            {"origin": "native-api", "compatibility_certified": False, "receipts": receipts},
        )
        return result

    try:
        sample = identity("object", "sample")
        project = identity("project", "project")
        collection = identity("collection", "experiment")
        space = identity("space", "space")
        request(
            "project-description",
            "updateProjects",
            [
                dto(
                    "project.update.ProjectUpdate",
                    projectId=project,
                    description=dto(
                        "common.update.FieldUpdateValue",
                        isModified=True,
                        value=f"Native Java cycle {cycle} ü",
                    ),
                )
            ],
        )
        request(
            "typed-properties",
            "updateSamples",
            [
                dto(
                    "sample.update.SampleUpdate",
                    sampleId=sample,
                    properties={
                        "OM_FIXTURE_VARCHAR": f"Native Java update {cycle}",
                        "OM_FIXTURE_ARRAY_STRING": [None, "", f"native ü {cycle}"],
                        "OM_FIXTURE_JSON": '{"large":9007199254740993,"native_cycle":'
                        + str(cycle)
                        + "}",
                    },
                    metaData=dto(
                        "common.update.ListUpdateMapValues",
                        actions=[
                            dto(
                                "common.update.ListUpdateActionSet",
                                items=[{"source": "native Java", "cycle": str(cycle)}],
                            ),
                        ],
                    ),
                )
            ],
        )
        request(
            "native-parent",
            "updateSamples",
            [
                dto(
                    "sample.update.SampleUpdate",
                    sampleId=sample,
                    parentIds=dto(
                        "common.update.IdListUpdateValue",
                        actions=[
                            dto(
                                "common.update.ListUpdateActionAdd",
                                items=[identity("peer", "sample")],
                            ),
                        ],
                    ),
                )
            ],
        )
        request(
            "native-created-reference",
            "createSamples",
            [
                dto(
                    "sample.create.SampleCreation",
                    code=f"NATIVE_CYCLE_{cycle}",
                    typeId=type_id("OM_FIXTURE_REFERENCE"),
                    spaceId=space,
                    projectId=project,
                    experimentId=collection,
                )
            ],
        )
    finally:
        oracle.request("logout", [token])
    return receipts


def create_records(reference, worker, baseline, output, *, space, cycle):
    """Create all five kinds through the durable dispatcher, retaining each result."""
    output.mkdir(mode=0o700, exist_ok=True)
    completed = {"space": space}

    def create(label, kind, payload, *, attempt=1):
        request = {
            "actor": "fixture_admin",
            "idempotency_key": f"cycle-{cycle}-create-{label}-{attempt:06}",
            "operation": "create_entity",
            "target": "records:" + kind,
            "payload": payload,
            "if_match": None,
        }
        result_path = output / (
            f"create-{label}.json" if attempt == 1 else f"create-{label}-{attempt}.json"
        )
        if result_path.exists():
            if (
                json.loads(result_path.with_name(result_path.stem + "-request.json").read_text())
                != request
            ):
                raise ValueError("A resumed record creation changed its intent")
            result = json.loads(result_path.read_text())
        else:
            result = command(reference, worker, request, result_path)
        if result["state"] != "completed" or result["result"]["kind"] != "entity":
            raise ValueError(f"Native fixture creation did not complete: {label}")
        completed[label] = result
        write_json(
            output / "created.json", {"compatibility_certified": False, "receipts": completed}
        )
        return result["result"]["value"]["id"]

    space_id = space["result"]["value"]["id"]
    project = create(
        "project",
        "projects",
        {"code": "CYCLE_PROJECT", "placement": {"kind": "space", "parent_id": space_id}},
    )
    collection = create(
        "collection",
        "collections",
        {
            "code": "CYCLE_COLLECTION",
            "type_code": "OM_FIXTURE_COLLECTION",
            "placement": {"kind": "project", "parent_id": project},
        },
    )
    placement = {"kind": "collection", "parent_id": collection}
    parents = [
        create(
            label,
            "objects",
            {"code": label.upper(), "type_code": "OM_FIXTURE_REFERENCE", "placement": placement},
        )
        for label in ("parent", "peer")
    ]
    properties = deepcopy(
        next(v for v in baseline["records"]["objects"] if v["code"] == "OM1")["properties"]
    )
    properties["OM_FIXTURE_UNIQUE"] = {"kind": "text", "value": f"native-cycle-{cycle}-unique"}
    properties["OM_FIXTURE_SAMPLE"] = {
        "kind": "object",
        "value": {"kind": "objects", "id": parents[0]},
    }
    properties["OM_FIXTURE_MULTI_SAMPLE"] = {
        "kind": "array",
        "element_kind": "object",
        "values": [
            {"kind": "object", "value": {"kind": "objects", "id": parent}} for parent in parents
        ],
    }
    properties["OM_FIXTURE_XML"] = {
        "kind": "xml",
        "value": '<measurement unit="K">273.15</measurement>',
    }
    properties["OM_FIXTURE_ARRAY_STRING"] = {
        "kind": "array",
        "element_kind": "text",
        "values": [{"kind": "text", "value": ""}, None],
    }
    # Omit code deliberately: allocation and the native type's generated prefix
    # must determine the result, rather than a fixture-assigned permanent ID.
    child = create(
        "object",
        "objects",
        {"type_code": "OM_FIXTURE_RECORD", "placement": placement, "properties": properties},
        attempt=2,
    )
    create(
        "dataset",
        "datasets",
        {"type_code": "OM_FIXTURE_DATA", "placement": {"kind": "object", "parent_id": child}},
    )
    return completed


def mutate_records(reference, worker, created, output, *, cycle):
    output.mkdir(mode=0o700, exist_ok=True)
    child = created["object"]["result"]["value"]["id"]
    parent = created["parent"]["result"]["value"]["id"]
    results = {}

    def snapshot(label):
        path = output / f"{label}.json"
        return (
            json.loads(path.read_text())
            if path.exists()
            else read_snapshot(reference, worker, path)
        )

    def record(state, kind, identity):
        return next(v for v in state["records"][kind] if v["id"] == identity)

    def target(kind, identity):
        return f"record:{kind}:{len(identity.encode())}:{identity}"

    def run(
        label, operation, selected, payload, *, revision=None, actor="fixture_admin", accepted=True
    ):
        before = snapshot("before-" + label)
        request = {
            "actor": actor,
            "idempotency_key": f"cycle-{cycle}-{label}-000001",
            "operation": operation,
            "target": selected,
            "payload": payload,
            "if_match": revision(before) if callable(revision) else revision,
        }
        path = output / f"{label}-receipt.json"
        if path.exists():
            if json.loads(path.with_name(path.stem + "-request.json").read_text()) != request:
                raise ValueError("Resumed mutation has a different intent")
            result = json.loads(path.read_text())
        else:
            result = command(reference, worker, request, path)
        if accepted != (result["state"] == "completed"):
            raise ValueError(f"Unexpected native mutation outcome: {label}/{result['state']}")
        after = snapshot("after-" + label)
        if not accepted and before != after:
            raise ValueError(f"Rejected mutation changed observable native state: {label}")
        results[label] = {
            "receipt": result,
            "request": request,
            "before": str(output / f"before-{label}.json"),
            "after": str(output / f"after-{label}.json"),
        }
        write_json(output / "mutations.json", {"compatibility_certified": False, "cases": results})
        return result

    def current(state):
        return record(state, "objects", child)["revision"]

    run(
        "update",
        "update_entity",
        target("objects", child),
        {
            "properties": {
                "OM_FIXTURE_VARCHAR": {
                    "kind": "text",
                    "value": "Rust update before legacy handback",
                },
                "OM_FIXTURE_HYPERLINK": None,
            },
            "metadata": '{"cycle":"Rust ü"}',
        },
        revision=current,
    )
    edge = {
        "kind": "parent_child",
        "source": {"kind": "objects", "id": parent},
        "target": {"kind": "objects", "id": child},
    }
    relation = run("link", "create_relation", "relations", edge)["result"]["value"]["id"]

    def relation_revision(state):
        return next(
            r["revision"]
            for values in state["relations"].values()
            for r in values
            if r["id"] == relation
        )

    run("unlink", "delete_relation", "relation:" + relation, {}, revision=relation_revision)
    # Keep one real edge during trash/restore so native relation-history intervals
    # expose those transitions; no synthetic lifecycle history event is invented.
    run("link-for-lifecycle", "create_relation", "relations", edge)
    run("delete", "delete_entity", target("objects", child), {}, revision=current)
    run("restore", "restore_entity", target("objects", child), {}, revision=current)
    run(
        "observer-edit",
        "update_entity",
        target("objects", child),
        {"metadata": "{}"},
        revision=current,
        actor="fixture_observer",
        accepted=False,
    )
    run(
        "stale-revision",
        "update_entity",
        target("objects", child),
        {"metadata": "{}"},
        revision=created["object"]["result"]["value"]["revision"],
        accepted=False,
    )
    run(
        "internal-type",
        "create_entity",
        "records:datasets",
        {"type_code": "FILES", "placement": {"kind": "object", "parent_id": child}},
        accepted=False,
    )
    state = snapshot("before-frozen-record")
    frozen = next(v for v in state["records"]["objects"] if v["code"] == "RESTORABLE")
    run(
        "frozen-record",
        "update_entity",
        target("objects", frozen["id"]),
        {"metadata": "{}"},
        revision=frozen["revision"],
        accepted=False,
    )
    child_record = record(state, "objects", child)
    run(
        "unique-value",
        "create_entity",
        "records:objects",
        {
            "type_code": "OM_FIXTURE_RECORD",
            "placement": child_record["placement"],
            "properties": {"OM_FIXTURE_UNIQUE": child_record["properties"]["OM_FIXTURE_UNIQUE"]},
        },
        accepted=False,
    )
    run(
        "invalid-reference",
        "update_entity",
        target("objects", child),
        {
            "properties": {
                "OM_FIXTURE_SAMPLE": {
                    "kind": "object",
                    "value": {"kind": "objects", "id": "99999999999999999-999999"},
                }
            }
        },
        revision=current,
        accepted=False,
    )
    run(
        "protected-delete",
        "delete_entity",
        target("objects", frozen["id"]),
        {},
        revision=frozen["revision"],
        accepted=False,
    )
    replay_path = output / "update-replay.json"
    replay = (
        json.loads(replay_path.read_text())
        if replay_path.exists()
        else command(reference, worker, results["update"]["request"], replay_path)
    )
    if (
        not replay["replayed"]
        or replay["operation_id"] != results["update"]["receipt"]["operation_id"]
        or replay["result"] != results["update"]["receipt"]["result"]
    ):
        raise ValueError("Native retry did not retain the original result")
    return results
