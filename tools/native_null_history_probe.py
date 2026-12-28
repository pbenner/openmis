"""Reproduce nullable-array history using only the pinned native Java API."""

import json
from pathlib import Path

from native_fixture import digest, write_json
from native_oracle import AS_API_URL, NativeOracle, dto, request_identities, type_id


def run(
    reference,
    output,
    *,
    space,
    project,
    collection,
    datatype="ARRAY_STRING",
    expect_failure=True,
    observe=None,
):
    cases = {
        "ARRAY_STRING": (["", None], ["native-only update"]),
        "ARRAY_INTEGER": ([None, -2, 9007199254740993], [7]),
        "ARRAY_REAL": ([None, -1.25, 1000.0], [2.5]),
        "ARRAY_TIMESTAMP": ([None, "2026-01-02 03:04:05 +0000"], ["2026-02-03 04:05:06 +0000"]),
    }
    if datatype not in cases:
        raise ValueError("Unsupported native array diagnostic")
    initial, updated_value = cases[datatype]
    property_code = "OM_FIXTURE_" + datatype
    if not output.is_absolute() or output.exists():
        raise ValueError("Select a fresh absolute native diagnostic output")
    output.mkdir(mode=0o700)
    source = Path(__file__)
    (output / source.name).write_bytes(source.read_bytes())
    oracle = NativeOracle(reference, {"namespace": "OM_FIXTURE"}, client_directory="client")
    token = reference.login()
    result = {
        "origin": "native-api-only",
        "compatibility_certified": False,
        "datatype": datatype,
        "expect_failure": expect_failure,
        "steps": [],
    }

    def request(label, method, params):
        payload = {
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": request_identities([token, *params]),
        }
        oracle.write_client("null-history-request.json", json.dumps(payload))
        reply = reference.execute(
            "as",
            [
                "curl",
                "--max-time",
                "30",
                "--fail",
                "--silent",
                "--show-error",
                "-H",
                "Content-Type: application/json",
                "--data-binary",
                "@" + oracle.client_mount + "/null-history-request.json",
                AS_API_URL,
            ],
        )
        response = reference.sanitize(json.loads(reply.stdout))
        entry = {
            "label": label,
            "method": method,
            "params_without_token": params,
            "response": response,
        }
        result["steps"].append(entry)
        write_json(output / "observation.json", result)
        return response

    try:
        creation = dto(
            "sample.create.SampleCreation",
            typeId=type_id("OM_FIXTURE_RECORD"),
            spaceId=dto("space.id.SpacePermId", permId=space),
            projectId=dto("project.id.ProjectPermId", permId=project),
            experimentId=dto("experiment.id.ExperimentPermId", permId=collection),
            properties={property_code: initial},
        )
        created = request("native-create", "createSamples", [[creation]])
        if created.get("error") or len(created["result"]) != 1:
            raise ValueError("Native diagnostic creation failed")
        identity = created["result"][0]
        options = dto(
            "sample.fetchoptions.SampleFetchOptions",
            properties=dto("property.fetchoptions.PropertyFetchOptions"),
            history=dto(
                "history.fetchoptions.HistoryEntryFetchOptions",
                author=dto("person.fetchoptions.PersonFetchOptions"),
            ),
        )
        before = request("native-history-before-update", "getSamples", [[identity], options])
        if before.get("error"):
            raise ValueError("The native diagnostic already failed before the update")
        if observe is not None:
            result["initial_differential"] = observe(identity["permId"], "initial")
        updated = request(
            "native-update",
            "updateSamples",
            [
                [
                    dto(
                        "sample.update.SampleUpdate",
                        sampleId=identity,
                        properties={property_code: updated_value},
                    )
                ]
            ],
        )
        if updated.get("error"):
            raise ValueError("Native diagnostic update failed")
        without = dict(options)
        without.pop("history")
        current = request("native-properties-after-update", "getSamples", [[identity], without])
        history = request("native-history-after-update", "getSamples", [[identity], options])
        error = history.get("error", {}).get("data", {})
        result["native_only_reproduced"] = (
            "result" in current
            and error.get("exceptionTypeName") == "java.lang.RuntimeException"
            and "NullPointerException" in json.dumps(error)
            and "HistoryPropertyRecordDataObjectBinding.convertToArray" in json.dumps(error)
        )
        literal = "'" + identity["permId"].replace("'", "''") + "'"
        result["native_history_rows"] = reference.rows(
            "openbis_prod",
            f"SELECT to_jsonb(h) AS row FROM sample_properties_history h JOIN samples_all s ON s.id=h.samp_id WHERE s.perm_id={literal} ORDER BY h.id",
        )
        write_json(output / "observation.json", result)
        if expect_failure:
            if not result["native_only_reproduced"]:
                raise ValueError("The native-only result differs from the observed failure")
        else:
            from compatibility_comparison import Graph, native_timestamp

            if "error" in history or "error" in current:
                raise ValueError("The patched native API still fails")
            key = identity["permId"]
            before_graph, history_graph = Graph(before["result"]), Graph(history["result"])
            old_value = before_graph.object(before["result"][key])["properties"][property_code]
            entries = [
                history_graph.object(item)
                for item in history_graph.object(history["result"][key])["history"]
            ]
            property_entries = [
                item for item in entries if item.get("propertyName") == property_code
            ]
            closed = [item for item in property_entries if item["validTo"] is not None]
            live = [item for item in property_entries if item["validTo"] is None]
            values = [json.loads(item["propertyValue"]) for item in closed]

            def normalized(items):
                return [
                    native_timestamp(item)
                    if item is not None and datatype == "ARRAY_TIMESTAMP"
                    else item
                    for item in items
                ]

            if len(values) != 1 or normalized(values[0]) != normalized(old_value):
                raise ValueError("Patched native history did not preserve the exact old array")
            if (
                len(live) != 1
                or json.loads(live[0]["propertyValue"]) != updated_value
                or closed[0]["validTo"] != live[0]["validFrom"]
            ):
                raise ValueError("Native historical and current intervals are inconsistent")
            current_graph = Graph(current["result"])
            actual_current = current_graph.object(current["result"][key])["properties"][
                property_code
            ]
            if actual_current != updated_value:
                raise ValueError("The native update's current value differs")
            result.update(
                patched_history_preserved=True,
                historical_value=values[0],
                current_value=actual_current,
            )
            if observe is not None:
                result["updated_differential"] = observe(identity["permId"], "updated")
        deleted = request(
            "native-probe-delete",
            "deleteSamples",
            [
                [identity],
                dto(
                    "sample.delete.SampleDeletionOptions",
                    reason="Native nullable-array history diagnostic",
                ),
            ],
        )
        if deleted.get("error"):
            raise ValueError("Native diagnostic cleanup could not delete its record")
        confirmed = request(
            "native-probe-confirm-delete", "confirmDeletions", [[deleted["result"]]]
        )
        if confirmed.get("error"):
            raise ValueError("Native diagnostic cleanup could not confirm deletion")
        result["probe_record_removed"] = True
        result["source_sha256"] = digest(output / source.name)
        write_json(output / "observation.json", result)
    finally:
        oracle.request("logout", [token])
    return result
