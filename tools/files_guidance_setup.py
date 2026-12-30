"""Reviewed fixture release, reversible native drift and guided registration evidence."""

import json
from copy import deepcopy
from pathlib import Path

from compatibility_fixture import private
from compatibility_scenarios import connections
from files_data import prepare
from governance_cases import publish, selector
from governance_http import segment
from governance_native import apply
from native_fixture import write_json

DRAFT_FIELDS = ("name", "purpose", "workspace", "schema_release_ids", "proposal_ids", "steps")


def reviewed(fixture, client):
    data = prepare(fixture, client)
    release = data["release"]
    bundle = deepcopy(release["bundle"])
    score = next(
        p for p in bundle["definitions"]["propertyDefinitions"] if p["ref"]["code"] == "FILES_SCORE"
    )
    score["label"]["default"] = f"Reviewed score for generation {fixture.writer['epoch']}"
    proposal = client.proposal(release, bundle)
    uris = fixture.source(proposal, [release])
    proposal = client.review(proposal, uris)
    assert proposal["state"] == "approved"
    preview = client.preview(selector(proposal), client.get("/capabilities")["model_revision"])
    assert preview["can_apply"], preview["blockers"]
    receipt, dispatched = apply(fixture, client, preview)
    assert receipt["state"] == "completed" and dispatched["dispatch_status"] == "completed"
    selected = [
        r for r in client.get("/schema-catalog")["items"] if r["proposal_id"] == proposal["id"]
    ]
    assert len(selected) == 1 and selected[0]["approval_basis"] == "verified_maintainer_review"
    binding = {
        "schema_release_id": selected[0]["id"],
        "kind": "datasets",
        "type_code": "FILES_DATA",
    }
    draft = {k: deepcopy(data["process"][k]) for k in DRAFT_FIELDS}
    draft["schema_release_ids"] = [selected[0]["id"]]
    draft["steps"][0]["outputs"] = [binding]
    draft["steps"][0]["required_properties"][0]["type"] = binding
    process = publish(client, draft)
    data["target"]["process_context"].update(
        process_id=process["id"], process_revision=process["revision"], binding=binding
    )
    data.update(process=process, proposal=proposal, review_uris=uris, reviewed_release=selected[0])
    return data


def fault(fixture, kind, *, restore=False):
    original = connections(fixture.worker_settings, Path(fixture.writer["settings"]).parent)
    number = len(list(fixture.ipc.glob("guidance-fault-*.json")))
    config = fixture.ipc / f"guidance-fault-{number}.json"
    private(
        config,
        json.dumps(
            {
                "format": "openmis.governance-worker/1",
                "fixture_only": True,
                "core": fixture.broker_core,
                "action": {
                    "kind": "guidance_fault",
                    "connection": original["mutation"]["participants"][0]["connection"],
                    "fault": kind,
                    "restore": restore,
                    "backup": "/ipc/guidance-restoration.json",
                },
            }
        )
        + "\n",
    )
    result = fixture.reference.engine(
        [
            "exec",
            fixture.broker,
            fixture.writer["worker"],
            "governance-worker",
            "--settings",
            "/ipc/" + config.name,
        ],
        check=False,
        timeout=120,
    )
    if result.returncode:
        (fixture.root / f"guidance-fault-{number}.stderr.log").write_text(result.stderr)
        raise ValueError("Guidance fixture fault failed; retained private evidence is available")
    observed = json.loads(result.stdout)
    assert observed["restored"] == restore and observed["guidance_fault"] == kind
    write_json(fixture.root / f"guidance-fault-{number}.json", observed)
    return observed


def registrations(fixture):
    return fixture.reference.rows(
        "openbis_prod",
        "SELECT d.code FROM data_all d JOIN data_set_types t ON t.id=d.dsty_id "
        "WHERE t.code='FILES_DATA' ORDER BY d.code",
    )


def submissions(fixture, operation):
    return fixture.rows(
        "SELECT s.*,o.state AS operation_state FROM openmis_control.process_submission s "
        "JOIN openmis_control.operation o ON o.id=s.operation_id WHERE s.operation_id='"
        + operation.replace("'", "''")
        + "'"
    )


def process_count(fixture, context):
    return fixture.rows(
        "SELECT count(*) AS n FROM openmis_control.process_submission WHERE process_id='"
        + context["process_id"].replace("'", "''")
        + "'"
    )[0]["n"]


def completed(fixture, operation, context, before):
    rows = submissions(fixture, operation)
    assert len(rows) == 1 and rows[0]["operation_state"] == "completed", rows
    row = rows[0]
    observed_context = {k: row[k] for k in context}
    assert observed_context == context and row["entity_kind"] == "datasets"
    code = row["entity_id"]
    previous = {r["code"] for r in before}
    current = {r["code"] for r in registrations(fixture)}
    assert previous <= current and current - previous == {code}
    native = fixture.reference.rows(
        "openbis_prod",
        "SELECT to_jsonb(d) AS observation FROM data_all d WHERE code='"
        + code.replace("'", "''")
        + "'",
    )
    assert len(native) == 1 and not any(k.startswith("process_") for k in native[0]["observation"])
    return {
        "operation_id": operation,
        "operation_state": row["operation_state"],
        "process_context": observed_context,
        "submission_count": len(rows),
        "native_registrations": len(current - previous),
        "provenance_control_only": True,
        "provenance_published_with_receipt": True,
        "entity_id": code,
        "submission": row,
    }


def update_workspace(client, process, workspace):
    path = "/processes/" + segment(process["id"])
    current = client.get(path)
    draft = {k: deepcopy(current[k]) for k in DRAFT_FIELDS}
    draft["workspace"] = workspace
    return client.submit("PATCH", path, draft, current["revision"])
