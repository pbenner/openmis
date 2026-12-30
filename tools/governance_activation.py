"""Native metadata activation, real conflict gates, publication and crash recovery."""

from copy import deepcopy

from compatibility_comparison import Graph
from compatibility_definition_comparison import definitions
from governance_cases import catalog, draft, preservation, process_draft, publish, selector
from governance_fixture import GovernanceFixture
from governance_http import Client, segment
from governance_native import apply, read_native, read_openmis
from native_fixture import write_json


def approve(fixture, client, entries, quality, label, change=None):
    bundle = deepcopy(quality["bundle"])
    bundle["definitions"]["propertyDefinitions"][0]["label"]["default"] = label
    if change:
        change(bundle)
    proposal = client.proposal(quality, bundle)
    proposal = client.review(proposal, fixture.source(proposal, entries))
    assert proposal["state"] == "approved"
    preview = client.preview(selector(proposal), client.get("/capabilities")["model_revision"])
    return proposal, preview


def queue(client, preview, *, stale=False):
    status, receipt = client.request(
        "POST",
        "/model-previews/" + segment(preview["id"]) + "/apply",
        {
            "expected_model_revision": "stale-native-revision"
            if stale
            else preview["current_model_revision"],
            "bundle_revision": preview["bundle_revision"],
        },
        preview["revision"],
    )
    assert status == 202 and receipt["state"] == "queued"
    return receipt


def snapshot(fixture, client):
    return {
        "definitions": preservation(fixture)["native_definitions"],
        "catalog": client.get("/schema-catalog"),
        "applications": client.get("/model-applications"),
    }


def no_partial_visibility(client):
    statuses = {}
    for path in ("/schema-catalog", "/types/objects/QUALITY_SPECIMEN"):
        status, _ = client.request("GET", path)
        assert status in (409, 503), (path, status)
        statuses[path] = status
    return statuses


def settled(fixture, operation_id, *, committed):
    assert fixture.reference.rows("postgres", "SELECT gid FROM pg_prepared_xacts") == []
    operation = fixture.rows(
        "SELECT id,state,decision FROM openmis_control.operation WHERE id='" + operation_id + "'"
    )
    assert len(operation) == 1 and operation[0]["state"] == (
        "completed" if committed else "failed"
    ), operation
    participants = fixture.rows(
        "SELECT resource,state FROM openmis_control.participant WHERE operation_id='"
        + operation_id
        + "'"
    )
    assert participants and all(p["state"] in ("committed", "aborted") for p in participants), (
        participants
    )
    publications = fixture.rows(
        "SELECT count(*) AS count FROM openmis_control.model_application WHERE operation_id='"
        + operation_id
        + "'"
    )[0]["count"]
    assert publications == int(committed)
    return {
        "unresolved_participants": 0,
        "duplicate_publications": 0,
        "participants": participants,
        "application_count": publications,
        "receipt": operation[0],
    }


def recovery_case(fixture, client, entries, quality, fault):
    p, preview = approve(
        fixture, client, entries, quality, f"Recovered {fault} generation {fixture.cycles.epoch}"
    )
    assert preview["can_apply"], preview["blockers"]
    before = snapshot(fixture, client)
    receipt, dispatched = apply(fixture, client, preview, fault=fault)
    assert dispatched["dispatch_status"] == "recovering" and dispatched["interruptions"], dispatched
    assert receipt["state"] == "recovering", receipt
    visibility = no_partial_visibility(client)
    if fault in ("before_commit_decision", "participant_prepare_failure"):
        result = fixture.recover_fenced(receipt["id"])
        assert result["receipt_state"] == "failed", result
        assert preservation(fixture)["native_definitions"] == before["definitions"]
        committed = False
    else:
        # A durable commit is resumed by the still-authorized same generation.
        # Source unavailability cannot reverse the already durable decision.
        fixture.source(p, entries, available=False)
        result = fixture.dispatch(receipt["id"], resume_decided=True)
        assert result["receipt_state"] == "completed", result
        committed = True
    evidence = settled(fixture, receipt["id"], committed=committed)
    evidence.update(
        partial_catalog_visible=False,
        partial_native_model_visible=False,
        visibility_statuses=visibility,
        interruption=dispatched,
        recovery=result,
    )
    return evidence, before


def run(fixture, client, entries, releases):
    quality = releases["org.openmis.fixtures.quality"]
    process = publish(client, process_draft(client, quality))
    history_path = (
        "/processes/" + segment(process["id"]) + "/revisions/" + segment(process["revision"])
    )
    p, preview = approve(
        fixture,
        client,
        entries,
        quality,
        f"Approved native quality generation {fixture.cycles.epoch}",
    )
    assert preview["can_apply"], preview["blockers"]
    receipt, dispatch = apply(fixture, client, preview)
    assert receipt["state"] == "completed" and dispatch["dispatch_status"] == "completed", receipt
    application = receipt["result"]["value"]
    facts = application["review_evidence"]
    assert facts and all(
        f["candidate_digest"] == p["candidate_digest"]
        and f["base_schema_release_ids"] == p["base_schema_release_ids"]
        and f["verification_state"] == "verified"
        for f in facts
    ), application
    current = preservation(fixture)["native_definitions"]
    repeated = client.preview(selector(p), client.get("/capabilities")["model_revision"])
    again, _ = apply(fixture, client, repeated)
    assert again["state"] == "completed"
    assert preservation(fixture)["native_definitions"] == current
    rejected = {}
    for fault in ("stale_preview", "permission_revoked", "approval_revoked", "candidate_changed"):
        candidate, checked = approve(fixture, client, entries, quality, "Rejected fault " + fault)
        assert checked["can_apply"]
        before = snapshot(fixture, client)
        queued = queue(client, checked, stale=fault == "stale_preview")
        if fault == "approval_revoked":
            fixture.source(candidate, entries, revoked=True)
        elif fault == "candidate_changed":
            changed = draft(candidate)
            changed["candidate_bundle"]["package"]["description"]["default"] = (
                "Changed after preview"
            )
            client.submit(
                "PATCH",
                "/schema-proposals/" + segment(candidate["id"]),
                changed,
                candidate["revision"],
            )
        if fault == "permission_revoked":
            fixture.permission_fault()
        try:
            result = fixture.dispatch(queued["id"])
        finally:
            if fault == "permission_revoked":
                fixture.permission_fault(restore=True)
        failed = client.get("/operations/" + segment(queued["id"]))
        assert failed["state"] == "failed", (fault, result, failed)
        after = snapshot(fixture, client)
        assert before == after, fault
        rejected[fault] = {
            "outcome": "blocked",
            "before": before,
            "after": after,
            "receipt": failed,
        }

    def remove_term(bundle):
        bundle["definitions"]["vocabularyTerms"] = [
            t for t in bundle["definitions"]["vocabularyTerms"] if t["code"] != "RECEIVED"
        ]
        inventory = bundle["inventory"]
        inventory["method"] = "proposed-declarative-source"
        inventory["sourceCounts"]["vocabularyTerms"] = 1
        inventory["normalizedCounts"]["vocabularyTerms"] = 1
        inventory["mappings"] = [
            m for m in inventory["mappings"] if m["source"]["symbol"] != "/vocabularies/0/terms/0"
        ]
        for mapping in inventory["mappings"]:
            mapping["normalizedPointers"] = [
                p.replace("/vocabularyTerms/1", "/vocabularyTerms/0")
                for p in mapping["normalizedPointers"]
            ]

    def datatype(bundle):
        bundle["definitions"]["propertyDefinitions"][0]["dataType"] = "VARCHAR"

    def required(bundle):
        bundle["definitions"]["propertyAssignments"][1]["required"] = True

    for fault, change in (
        ("in_use_term_removal", remove_term),
        ("incompatible_datatype", datatype),
        ("required_value_missing", required),
    ):
        before = snapshot(fixture, client)
        _, blocked = approve(fixture, client, entries, quality, "Native impact " + fault, change)
        assert not blocked["can_apply"] and blocked["blockers"], (fault, blocked)
        failed, _ = apply(fixture, client, blocked)
        assert failed["state"] == "failed", (fault, failed)
        after = snapshot(fixture, client)
        assert before == after
        rejected[fault] = {
            "outcome": "blocked",
            "before": before,
            "after": after,
            "blockers": blocked["blockers"],
        }
    recovery = {}
    for fault in ("after_commit_decision", "after_native_commit"):
        recovery[fault], _ = recovery_case(fixture, client, entries, quality, fault)
    after_process = client.get(history_path)
    assert after_process == process
    adapter = read_openmis(client)
    write_json(fixture.root / "activation-openmis-definitions.json", adapter)
    recovery["before_commit_decision"], _ = recovery_case(
        fixture, client, entries, quality, "before_commit_decision"
    )
    native = read_native(fixture.reference)
    write_json(fixture.root / "activation-native-definitions.json", native)
    comparison = definitions(native, adapter)
    assert comparison["native"] == comparison["openmis"]
    pairs = {}
    for category in ("types", "properties", "assignments", "vocabularies", "terms", "behaviors"):
        pair = {}
        for side in ("native", "openmis"):
            view = comparison[side]
            if category == "types":
                value = {k: view[k] for k in ("objects", "collections", "datasets")}
            elif category == "assignments":
                value = {
                    k + ":" + code: t["assignments"]
                    for k in ("objects", "collections", "datasets")
                    for code, t in view[k].items()
                }
            elif category == "terms":
                value = {k: v["terms"] for k, v in view["vocabularies"].items()}
            elif category == "behaviors":
                # This independent fixture declares no source behavior. Check the
                # corresponding native type has none rather than inventing one.
                if side == "native":
                    graph = Graph(native["definitions"]["objects"])
                    selected = [
                        graph.object(v)
                        for v in native["definitions"]["objects"].values()
                        if graph.object(v)["code"] == "QUALITY_SPECIMEN"
                    ]
                    assert len(selected) == 1 and selected[0]["validationPlugin"] is None
                else:
                    assert not quality["bundle"]["definitions"]["behaviorReferences"]
                value = []
            else:
                value = view[category]
            pair[side] = value
        assert pair["native"] == pair["openmis"]
        pairs[category] = pair
    # Independently interrupt participant preparation in a fresh physical
    # generation; the previous operation history remains immutable in its store.
    root = fixture.root / "prepare-interruption"
    root.mkdir(mode=0o700)
    nested = GovernanceFixture(fixture.settings, root)
    try:
        nested.enter()
        child = Client(nested.ready)
        child_entries, child_releases = catalog(child)
        preparation, before = recovery_case(
            nested,
            child,
            child_entries,
            child_releases["org.openmis.fixtures.quality"],
            "participant_prepare_failure",
        )
        after = preservation(nested)["native_definitions"]
        assert before["definitions"] == after
        rejected["participant_prepare_failure"] = {
            "outcome": "blocked",
            "before": before["definitions"],
            "after": after,
            "injection": "Coordinator interruption immediately before participant prepare",
            "recovery": preparation,
        }
    finally:
        nested.leave()
    fixture.cycles.transitions.extend(nested.cycles.transitions)
    return {
        "approved": {
            "operation_state": receipt["state"],
            "candidate_digest": p["candidate_digest"],
            "bases": p["base_schema_release_ids"],
        },
        "applied": {
            "candidate_digest": facts[0]["candidate_digest"],
            "bases": facts[0]["base_schema_release_ids"],
            "verified_review_evidence": facts,
        },
        "comparisons": pairs,
        "rejected": rejected,
        "recovery": recovery,
        "reapply": {"outcome": "no_change"},
        "before": {"published_processes": [process]},
        "after": {"published_processes": [after_process]},
        "native_behavior_scope": "Independent source fixture with no behaviors; BAM executable rule equivalence is separately evidenced by T060",
    }
