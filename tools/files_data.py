"""Original supplied schemata and published process context for file acceptance."""

from copy import deepcopy

from forms_fixture import mutation
from forms_fixture import prepare as forms
from governance_cases import catalog, publish
from governance_native import apply


def specimen(data, space=None):
    """An additional native specimen using the already activated fixture schema."""
    return {
        "type_code": "FORMS_SPECIMEN",
        "placement": {"kind": "space", "parent_id": space or data["forms"]["space"]["id"]},
        "properties": deepcopy(data["owner"]["properties"]),
    }


def prepare(fixture, client, *, space_code=None):
    data = forms(fixture, client, space_code=space_code)
    owner = mutation(
        fixture,
        client,
        "POST",
        "/entities/objects",
        {
            "type_code": "FORMS_SPECIMEN",
            "placement": {"kind": "space", "parent_id": data["space"]["id"]},
            "properties": {
                "FORMS_SCORE": {"kind": "integer", "value": "9007199254740993"},
                "FORMS_STAGE": {
                    "kind": "vocabulary",
                    "value": {"vocabulary_code": "FORMS_STAGES", "term_code": "RECEIVED"},
                },
            },
            "process_context": data["context"],
        },
    )["result"]["value"]
    _, releases = catalog(client)
    release = releases["org.openmis.fixtures.files"]
    preview = client.preview(
        {"kind": "catalog_release", "schema_release_id": release["id"]},
        client.get("/capabilities")["model_revision"],
    )
    assert preview["can_apply"], preview["blockers"]
    receipt, dispatched = apply(fixture, client, preview)
    assert receipt["state"] == "completed" and dispatched["dispatch_status"] == "completed", receipt
    binding = {"schema_release_id": release["id"], "kind": "datasets", "type_code": "FILES_DATA"}
    process = publish(
        client,
        {
            "name": "Raw data registration",
            "purpose": "Original synthetic file acceptance",
            "workspace": {"kind": "spaces", "id": data["space"]["id"]},
            "schema_release_ids": [release["id"]],
            "proposal_ids": [],
            "steps": [
                {
                    "id": "register",
                    "title": "Register raw data",
                    "instructions": "Record score and stage",
                    "responsible_roles": ["researcher"],
                    "inputs": [],
                    "outputs": [binding],
                    "required_properties": [{"type": binding, "property_code": "FILES_STAGE"}],
                    "depends_on": [],
                }
            ],
        },
    )
    context = {
        "process_id": process["id"],
        "process_revision": process["revision"],
        "node_id": "register",
        "binding_role": "output",
        "binding": binding,
    }
    target = {
        "kind": "dataset_registration",
        "owner": {"kind": "objects", "id": owner["id"]},
        "type_code": "FILES_DATA",
        "properties": {
            "FILES_SCORE": {"kind": "integer", "value": "9007199254740993"},
            "FILES_STAGE": {
                "kind": "vocabulary",
                "value": {"vocabulary_code": "FILES_STAGES", "term_code": "RECEIVED"},
            },
        },
        "process_context": context,
    }
    return {"forms": data, "owner": owner, "release": release, "process": process, "target": target}
