"""Approved synthetic source setup and real native record operations for US3."""

from governance_cases import catalog, publish
from governance_http import segment
from governance_native import apply


def mutation(fixture, client, method, path, body, revision=None):
    status, receipt = client.request(method, path, body, revision)
    assert status == 202 and receipt["state"] == "queued", (status, receipt)
    dispatched = fixture.dispatch(receipt["id"])
    assert dispatched["dispatch_status"] == "completed", dispatched
    settled = client.get("/operations/" + segment(receipt["id"]))
    assert settled["state"] == "completed", settled
    return settled


def prepare(fixture, client, *, space_code=None):
    _, releases = catalog(client)
    release = releases["org.openmis.fixtures.forms"]
    preview = client.preview(
        {"kind": "catalog_release", "schema_release_id": release["id"]},
        client.get("/capabilities")["model_revision"],
    )
    assert preview["can_apply"], preview["blockers"]
    receipt, dispatched = apply(fixture, client, preview)
    assert receipt["state"] == "completed" and dispatched["dispatch_status"] == "completed", receipt
    space = mutation(
        fixture,
        client,
        "POST",
        "/entities/spaces",
        {
            "code": space_code or "FORMS_" + str(fixture.cycles.epoch),
            "description": "Guided form acceptance workspace",
        },
    )["result"]["value"]
    binding = {"schema_release_id": release["id"], "kind": "objects", "type_code": "FORMS_SPECIMEN"}
    process = publish(
        client,
        {
            "name": "Guided specimen workflow",
            "purpose": "Acceptance with original synthetic metadata",
            "workspace": {"kind": "spaces", "id": space["id"]},
            "schema_release_ids": [release["id"]],
            "proposal_ids": [],
            "steps": [
                {
                    "id": "measure",
                    "title": "Measure specimen",
                    "instructions": "Record score and stage",
                    "responsible_roles": ["researcher"],
                    "inputs": [],
                    "outputs": [binding],
                    "required_properties": [{"type": binding, "property_code": "FORMS_STAGE"}],
                    "depends_on": [],
                }
            ],
        },
    )
    context = {
        "process_id": process["id"],
        "process_revision": process["revision"],
        "node_id": "measure",
        "binding_role": "output",
        "binding": binding,
    }
    before = fixture.reference.rows("openbis_prod", "SELECT count(*) AS n FROM samples_all")
    status, invalid = client.request(
        "POST",
        "/entities/objects",
        {
            "type_code": "FORMS_SPECIMEN",
            "placement": {"kind": "space", "parent_id": space["id"]},
            "properties": {"FORMS_SCORE": {"kind": "integer", "value": "1"}},
            "process_context": context,
        },
    )
    assert status == 202
    fixture.dispatch(invalid["id"])
    invalid = client.get("/operations/" + segment(invalid["id"]))
    assert invalid["state"] == "failed" and invalid["error"]["code"] == "validation_failed", invalid
    assert [f["path"] for f in invalid["error"]["field_errors"]] == ["/properties/FORMS_STAGE"]
    assert fixture.reference.rows("openbis_prod", "SELECT count(*) AS n FROM samples_all") == before
    assert not fixture.rows(
        "SELECT operation_id FROM openmis_control.process_submission WHERE operation_id='"
        + invalid["id"]
        + "'"
    )
    return {
        "process": process,
        "release": release,
        "space": space,
        "context": context,
        "server_validation": {
            "operation_id": invalid["id"],
            "state": invalid["state"],
            "field_errors": invalid["error"]["field_errors"],
            "native_insert_rolled_back": True,
            "provenance_published": False,
        },
    }
