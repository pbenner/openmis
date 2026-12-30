"""G01–G14 through installed public SDK methods and controlled source review."""

from copy import deepcopy

from forms_fixture import mutation
from governance_activation import approve
from governance_cases import (
    authority,
    blocked_preview,
    catalog,
    process_draft,
    revisions,
    source_checks,
    update_quality_catalog,
)
from governance_http import segment
from governance_native import apply
from sdk_record_cases import ready_page


def missing_field(quality, code):
    bundle = deepcopy(quality["bundle"])
    definitions = bundle["definitions"]
    source = {"path": "models/quality.json", "symbol": "/types/0/properties/2", "line": None}
    prop = deepcopy(definitions["propertyDefinitions"][0])
    prop.update(ref={"namespace": "openbis", "code": code}, dataType="VARCHAR", source=source)
    prop["label"]["default"] = "Missing specimen context"
    definitions["propertyDefinitions"].append(prop)
    assignment = deepcopy(definitions["propertyAssignments"][0])
    assignment.update(
        id="quality/QUALITY_SPECIMEN/" + code,
        property=prop["ref"],
        required=False,
        ordinal=3,
        source=source,
    )
    definitions["propertyAssignments"].append(assignment)
    for key in ("declaredAssignments", "effectiveAssignments"):
        definitions["entityTypes"][0]["ancestry"][key].append(assignment["id"])
    inventory = bundle["inventory"]
    inventory["method"] = "proposed-declarative-source"
    inventory["sourceCounts"]["declaredPropertyAssignments"] += 1
    for key in ("propertyDefinitions", "propertyAssignments"):
        inventory["normalizedCounts"][key] += 1
    inventory["mappings"].append(
        {
            "source": source,
            "sourceKind": "property_assignment",
            "normalizedPointers": [
                "/definitions/propertyDefinitions/2",
                "/definitions/propertyAssignments/2",
            ],
        }
    )
    return bundle


def run(fixture, client):
    entries, releases = catalog(client, supplied_only=True)
    quality, bam = (
        releases["org.openmis.fixtures.quality"],
        releases["org.bamresearch.bam-masterdata"],
    )
    assert (
        bam["availability"] == "available"
        and sum(len(v) for v in bam["bundle"]["definitions"].values()) == 11_996
    )
    native_revision = client.get("/capabilities")["model_revision"]
    checks = source_checks(fixture)
    ready_page(client, "/entities/spaces?limit=1")
    body = process_draft(client, quality, bam)
    process = client.submit("POST", "/processes", body)
    path = "/processes/" + segment(process["id"])
    assert client.get(path) == process
    body["purpose"] = "Typed SDK process composition"
    process = client.submit("PATCH", path, body, process["revision"])
    process = client.submit(
        "POST",
        path + "/publish",
        {"expected_draft_revision": process["revision"]},
        process["revision"],
    )
    assert process["state"] == "published" and source_checks(fixture) == checks
    assert client.get("/capabilities")["model_revision"] == native_revision
    assert client.get(path + "/revisions/" + segment(process["revision"])) == process
    assert client.get("/processes?limit=2")["items"]
    code = (
        "SDK_NOTE_" + str(fixture.writer["epoch"]) + "_" + client.surface.upper().replace("-", "_")
    )
    proposal = client.proposal(quality, missing_field(quality, code))
    ppath = "/schema-proposals/" + segment(proposal["id"])
    assert client.get(ppath) == proposal and proposal["state"] == "draft"
    assert client.request("GET", "/property-definitions/" + segment(code))[0] == 404
    assert client.get("/schema-proposals?limit=2")["items"]
    package = client.get(ppath + "/review-package")
    assert package["contribution_artifact"] == proposal["candidate_bundle"]
    admin_status = blocked_preview(client, proposal)
    states = {}
    for decision in ("pending", "rejected", "changes_requested"):
        proposal = client.review(proposal, fixture.source(proposal, entries, decision=decision))
        assert proposal["state"] != "approved"
        states[decision] = blocked_preview(client, proposal)
    forged = {}
    for name, changes in (
        ("wrong_repository", {"repository": "https://unrelated.example.invalid/wrong/source"}),
        ("untrusted_reviewer", {"reviewer": "not-a-maintainer"}),
    ):
        proposal = client.review(proposal, fixture.source(proposal, entries, **changes))
        assert proposal["state"] != "approved"
        forged[name] = blocked_preview(client, proposal)
    approved, preview = approve(
        fixture, client, entries, quality, "Reviewed SDK score " + client.surface
    )
    assert preview["can_apply"], preview["blockers"]
    receipt, dispatched = apply(fixture, client, preview)
    assert receipt["state"] == "completed" and dispatched["dispatch_status"] == "completed"
    evidence = receipt["result"]["value"]["review_evidence"]
    assert evidence and all(
        value["candidate_digest"] == approved["candidate_digest"]
        and value["base_schema_release_ids"] == approved["base_schema_release_ids"]
        and value["verification_state"] == "verified"
        for value in evidence
    )
    fixture.source(approved, entries, available=False)
    outage_status = blocked_preview(client, approved)
    checks_before_submission = source_checks(fixture)
    binding = {
        "schema_release_id": quality["id"],
        "kind": "objects",
        "type_code": "QUALITY_SPECIMEN",
    }
    continued = mutation(
        fixture,
        client,
        "POST",
        "/entities/objects",
        {
            "code": "SDK_Q_"
            + str(fixture.writer["epoch"])
            + "_"
            + client.surface.upper().replace("-", "_"),
            "type_code": "QUALITY_SPECIMEN",
            "placement": {"kind": "space", "parent_id": process["workspace"]["id"]},
            "properties": {"QUALITY_SCORE": {"kind": "integer", "value": "17"}},
            "process_context": {
                "process_id": process["id"],
                "process_revision": process["revision"],
                "node_id": "measure",
                "binding_role": "output",
                "binding": binding,
            },
        },
    )
    assert source_checks(fixture) == checks_before_submission
    fixture.source(approved, entries)
    edits = revisions(fixture, client, entries, releases)
    ready_page(client, "/entities/spaces?limit=1")
    owners = authority(fixture, client, entries, releases)
    pending = deepcopy(body)
    pending["proposal_ids"] = [proposal["id"]]
    draft = client.submit("POST", "/processes", pending)
    status, problem = client.request(
        "POST",
        "/processes/" + segment(draft["id"]) + "/publish",
        {"expected_draft_revision": draft["revision"]},
        draft["revision"],
    )
    assert status == 422 and problem["code"]
    pending_count = fixture.reference.rows("openbis_prod", "SELECT count(*) AS n FROM samples_all")
    entry_status, entry = client.request(
        "POST",
        "/entities/objects",
        {
            "type_code": "QUALITY_SPECIMEN",
            "placement": {"kind": "space", "parent_id": draft["workspace"]["id"]},
            "properties": {"QUALITY_SCORE": {"kind": "integer", "value": "19"}},
            "process_context": {
                "process_id": draft["id"],
                "process_revision": draft["revision"],
                "node_id": "measure",
                "binding_role": "output",
                "binding": binding,
            },
        },
    )
    assert entry_status == 202 and entry["state"] == "queued"
    fixture.dispatch(entry["id"])
    denied_entry = client.get("/operations/" + segment(entry["id"]))
    assert denied_entry["state"] == "failed" and 400 <= denied_entry["error"]["status"] < 500
    assert (
        fixture.reference.rows("openbis_prod", "SELECT count(*) AS n FROM samples_all")
        == pending_count
    )
    _, blocked = approve(
        fixture,
        client,
        entries,
        quality,
        "Incompatible SDK datatype",
        lambda bundle: bundle["definitions"]["propertyDefinitions"][0].update(dataType="VARCHAR"),
    )
    assert not blocked["can_apply"] and blocked["blockers"]
    failed, _ = apply(fixture, client, blocked)
    assert failed["state"] == "failed"
    return {
        "G01": {"bam_available": True, "definition_count": 11_996},
        "G02": {
            "process": process,
            "source_review_requested": False,
            "native_model_revision_unchanged": native_revision,
        },
        "G03": {"proposal": proposal["id"], "new_property": code, "export_matches": True},
        "G04": {"administrator_activation_status": admin_status},
        "G05": states,
        "G06": {
            "proposal": approved["id"],
            "operation": receipt["id"],
            "state": receipt["state"],
            "review_evidence": evidence,
        },
        "G07": edits,
        "G08": forged,
        "G09": {
            "denials": owners["attempts"],
            "outage_status": outage_status,
            "continued_submission_operation": continued["id"],
            "continued_submission_state": continued["state"],
        },
        "G10": owners["cross_provider"],
        "G11": {"parent": owners["parent"], "renamed": owners["renamed"]},
        "G13": {
            "draft": draft["id"],
            "publication_status": status,
            "published_revision": draft["published_revision"],
            "data_entry_operation": denied_entry["id"],
            "data_entry_state": denied_entry["state"],
            "data_entry_error": denied_entry["error"]["code"],
        },
        "G14": {"blockers": blocked["blockers"], "operation_state": failed["state"]},
    }, quality


def catalog_update(fixture, clients, results, quality):
    first = next(iter(clients.values()))
    update_quality_catalog(fixture, first, quality)
    for surface, client in clients.items():
        client.rebind(fixture.ready)
        process = results[surface]["G02"]["process"]
        path = "/processes/" + segment(process["id"]) + "/revisions/" + segment(process["revision"])
        assert client.get(path) == process
        entries = client.get("/schema-catalog")["items"]
        assert any(
            e["package_id"] == quality["package_id"] and e["version"] == "1.0.1" for e in entries
        )
        results[surface]["G12"] = {
            "published_revision_retained": process["revision"],
            "new_catalog_version": "1.0.1",
        }
