"""Measured governance invariants through the public HTTP contract."""

import hashlib
import json
import re
import time
from copy import deepcopy
from pathlib import Path

from compatibility_authorization import services
from governance_http import segment
from native_fixture import write_json

DEFINITIONS = (
    "sample_types",
    "experiment_types",
    "data_set_types",
    "property_types",
    "sample_type_property_types",
    "experiment_type_property_types",
    "data_set_type_property_types",
    "controlled_vocabularies",
    "controlled_vocabulary_terms",
    "scripts",
    "data_types",
    "type_groups",
    "sample_type_type_groups",
    "semantic_annotations",
)


def sha(value):
    return hashlib.sha256(
        json.dumps(value, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()


def preservation(fixture):
    value = fixture.preserve()
    tables = value["research_content"]["openbis_prod"]
    # Native Java startup replaces DSS session credentials and registration row
    # IDs. Retain their full digests and compare their durable configuration with
    # the existing independent native service reader. Login/event state is also
    # recorded separately from research records, never silently discarded.
    operational = {
        "persons",
        "events",
        "data_stores",
        "data_store_services",
        "data_store_service_data_set_types",
    }
    probes = {
        k: v
        for k, v in value["files"].items()
        if re.fullmatch(r"cycle-fence-[0-9]+", k.split("/", 1)[0])
    }
    return {
        "schema": value["schema"],
        "native_definitions": {k: tables[k] for k in DEFINITIONS},
        "native_history": value["history"],
        "research_records": {
            db: {k: v for k, v in rows.items() if k not in DEFINITIONS and k not in operational}
            for db, rows in value["research_content"].items()
        },
        "operational_tables": {k: tables[k] for k in sorted(operational)},
        "service_configuration": services(fixture.reference),
        "files": {k: v for k, v in value["files"].items() if k not in probes},
        "storage_probes": probes,
    }


def catalog(client, *, supplied_only=False):
    entries = client.get("/schema-catalog")["items"]
    assert len(entries) >= 2
    result = {}
    for entry in entries:
        release = client.get("/schema-catalog/" + segment(entry["id"]))
        assert release["entry"] == entry
        if not supplied_only or entry["approval_basis"] == "upstream_release":
            result[entry["package_id"]] = dict(entry, bundle=release["bundle"])
    return entries, result


def selector(proposal):
    return {
        "kind": "approved_proposal",
        "proposal_id": proposal["id"],
        "candidate_revision": proposal["candidate_revision"],
    }


def draft(proposal):
    return {
        k: deepcopy(proposal[k])
        for k in ("title", "rationale", "base_schema_release_ids", "candidate_bundle")
    }


def summary(proposal):
    return {
        "resource_revision": proposal["revision"],
        "candidate_revision": proposal["candidate_revision"],
        "candidate_digest": proposal["candidate_digest"],
        "status": proposal["state"],
        "bases": proposal["base_schema_release_ids"],
    }


def blocked_preview(client, proposal):
    status, value = client.request(
        "POST",
        "/model-previews",
        {
            "source": selector(proposal),
            "expected_model_revision": client.get("/capabilities")["model_revision"],
        },
    )
    assert status in (400, 409, 412, 422, 503), (status, value.get("code"))
    return status


def source_checks(fixture):
    return json.loads(
        fixture.control(
            "SELECT coalesce(json_agg(r),'[]'::json) FROM "
            "(SELECT authority_id,candidate_revision,outcome FROM openmis_governance_fixture.source_checks) r;",
            database=fixture.review_database,
        )
    )


def process_draft(client, quality, bam=None):
    spaces = client.get("/entities/spaces")["items"]
    assert spaces
    binding = {
        "schema_release_id": quality["id"],
        "kind": "objects",
        "type_code": "QUALITY_SPECIMEN",
    }
    steps = [
        {
            "id": "measure",
            "title": "Measure quality",
            "instructions": "Record the observed score",
            "responsible_roles": ["researcher"],
            "inputs": [binding],
            "outputs": [binding],
            "required_properties": [{"type": binding, "property_code": "QUALITY_SCORE"}],
            "depends_on": [],
        }
    ]
    releases = [quality["id"]]
    if bam:
        selected = next(
            t for t in bam["bundle"]["definitions"]["entityTypes"] if t["ref"]["kind"] == "object"
        )
        steps.append(
            {
                "id": "document",
                "title": "Document the material",
                "instructions": "Describe the material",
                "responsible_roles": ["researcher"],
                "inputs": [binding],
                "outputs": [
                    {
                        "schema_release_id": bam["id"],
                        "kind": "objects",
                        "type_code": selected["ref"]["code"],
                    }
                ],
                "required_properties": [],
                "depends_on": ["measure"],
            }
        )
        releases.append(bam["id"])
    return {
        "name": "Controlled quality workflow",
        "purpose": "Acceptance process composition",
        "workspace": {"kind": "spaces", "id": spaces[0]["id"]},
        "schema_release_ids": releases,
        "proposal_ids": [],
        "steps": steps,
    }


def publish(client, body):
    process = client.submit("POST", "/processes", body)
    return client.submit(
        "POST",
        "/processes/" + segment(process["id"]) + "/publish",
        {
            "expected_draft_revision": process["revision"],
        },
        process["revision"],
    )


def bypass(fixture, client, entries, releases):
    quality = releases["org.openmis.fixtures.quality"]
    p = client.proposal(quality)
    initial = preservation(fixture)
    original_catalog = client.get("/schema-catalog")
    attempts = {}
    revision = client.get("/capabilities")["model_revision"]
    for name in (
        "raw_bundle",
        "approved_flag",
        "caller_authority",
        "caller_reviewer",
        "local_admin",
        "pending",
        "rejected",
        "changes_requested",
        "wrong_repository",
        "untrusted_reviewer",
    ):
        if name in (
            "pending",
            "rejected",
            "changes_requested",
            "wrong_repository",
            "untrusted_reviewer",
        ):
            changes = (
                {"decision": name}
                if name in ("pending", "rejected", "changes_requested")
                else {"repository": "https://unrelated.example.invalid/wrong/source"}
                if name == "wrong_repository"
                else {"reviewer": "not-a-maintainer"}
            )
            uris = fixture.source(p, entries, **changes)
            p = client.review(p, uris)
            assert p["state"] != "approved"
            status = blocked_preview(client, p)
        else:
            body = {"source": selector(p), "expected_model_revision": revision}
            extra = {
                "raw_bundle": ("bundle", quality["bundle"]),
                "approved_flag": ("approved", True),
                "caller_authority": ("authority_ids", ["local-administrator"]),
                "caller_reviewer": ("reviewer_id", "local-administrator"),
                "local_admin": ("override", True),
            }
            key, value = extra[name]
            body[key] = value
            status, _ = client.request("POST", "/model-previews", body)
        assert status in (400, 403, 409, 412, 422), (name, status)
        after = preservation(fixture)
        current_catalog = client.get("/schema-catalog")
        completed = client.get("/model-applications")["items"]
        assert initial["native_definitions"] == after["native_definitions"]
        assert original_catalog == current_catalog and not completed
        attempts[name] = {
            "status": status,
            "native_before": initial["native_definitions"],
            "native_after": after["native_definitions"],
            "catalog_before": original_catalog,
            "catalog_after": current_catalog,
            "completed_activation_operations": len(completed),
        }
    package = client.get("/schema-proposals/" + segment(p["id"]) + "/review-package")
    assert package["proposal"]["candidate_digest"] == p["candidate_digest"]
    assert package["contribution_artifact"] == p["candidate_bundle"]
    return {
        "attempts": attempts,
        "proposal": {
            "active": bool(client.get("/models")["items"]),
            "candidate_digest": p["candidate_digest"],
            "bases": p["base_schema_release_ids"],
        },
        "review_package": {
            "candidate_digest": package["proposal"]["candidate_digest"],
            "bases": package["proposal"]["base_schema_release_ids"],
            "external_submission_sent": False,
            "contribution_artifact_bytes": len(
                json.dumps(package["contribution_artifact"]).encode()
            ),
        },
        "source_checks": source_checks(fixture),
    }


def revisions(fixture, client, entries, releases):
    quality = releases["org.openmis.fixtures.quality"]
    bam = releases["org.bamresearch.bam-masterdata"]
    original = client.proposal(quality)
    approved = client.review(original, fixture.source(original, entries))
    assert approved["state"] == "approved"
    refreshed = client.review(approved, fixture.source(approved, entries))
    assert refreshed["revision"] != approved["revision"]
    assert refreshed["candidate_revision"] == approved["candidate_revision"]
    historical = client.get(
        "/schema-proposals/"
        + segment(approved["id"])
        + "?revision="
        + segment(approved["revision"])
    )
    assert historical == approved
    body = draft(refreshed)
    body["candidate_bundle"]["package"]["description"]["default"] = (
        "Changed candidate content for review invalidation"
    )
    changed = client.submit(
        "PATCH", "/schema-proposals/" + segment(approved["id"]), body, refreshed["revision"]
    )
    assert (
        changed["candidate_digest"] != approved["candidate_digest"]
        and changed["state"] != "approved"
    )
    blocked_preview(client, approved)
    content = dict(summary(changed), old_approval_activation="blocked")
    body = draft(approved)
    body["base_schema_release_ids"].append(bam["id"])
    changed_base = client.submit(
        "PATCH", "/schema-proposals/" + segment(approved["id"]), body, changed["revision"]
    )
    assert changed_base["candidate_digest"] == approved["candidate_digest"]
    assert (
        changed_base["candidate_revision"] != approved["candidate_revision"]
        and changed_base["state"] != "approved"
    )
    blocked_preview(client, approved)
    status, _ = client.request(
        "PATCH", "/schema-proposals/" + segment(approved["id"]), body, approved["revision"]
    )
    assert status == 412
    return {
        "approved": summary(approved),
        "review_refreshed": summary(refreshed),
        "historical_resource_snapshot": summary(historical),
        "content_edit": content,
        "base_edit": dict(summary(changed_base), old_approval_activation="blocked"),
        "stale_resource_update": {"http_status": status},
        "source_checks": source_checks(fixture),
    }


def authority(fixture, client, entries, releases):
    quality = releases["org.openmis.fixtures.quality"]
    bam = releases["org.bamresearch.bam-masterdata"]
    process = publish(client, process_draft(client, quality))
    p = client.proposal(quality)
    p = client.review(p, fixture.source(p, entries))
    assert p["state"] == "approved"
    attempts = {}

    def preserved(name, proposal):
        status = blocked_preview(client, proposal)
        read = client.get(
            "/processes/" + segment(process["id"]) + "/revisions/" + segment(process["revision"])
        )
        assert read == process and read["state"] == "published"
        attempts[name] = {
            "activation": "blocked",
            "http_status": status,
            "existing_approved_process_usable": True,
        }

    for name, changes in {
        "outage": {"available": False},
        "revoked": {"revoked": True},
        "expired": {"expires_at": int(time.time()) - 1},
        "changed_policy": {"policy_revision": "superseded-policy"},
    }.items():
        fixture.source(p, entries, **changes)
        preserved(name, p)
    cross = client.proposal(quality, bases=[quality["id"], bam["id"]])
    assert len(cross["authority_ids"]) == 2
    uris = fixture.source(cross, entries)
    cross = client.review(cross, uris[:1])
    assert cross["state"] != "approved"
    preserved("one_of_two_approvals", cross)
    cross = client.review(cross, uris)
    assert cross["state"] == "approved"
    verified = sorted(
        {
            e["authority_id"]
            for e in cross["review_evidence"]
            if e["verification_state"] == "verified" and e["decision"] == "approved"
        }
    )
    assert verified == sorted(cross["authority_ids"])
    parent = client.proposal(bam)
    body = draft(parent)
    body["candidate_bundle"]["package"]["id"] = "org.openmis.fixtures.renamed-bam"
    renamed = client.submit(
        "PATCH", "/schema-proposals/" + segment(parent["id"]), body, parent["revision"]
    )
    assert renamed["authority_ids"] == parent["authority_ids"]
    preserved("renamed_bam_extension", renamed)
    return {
        "attempts": attempts,
        "cross_provider": {
            "required_authorities": sorted(cross["authority_ids"]),
            "verified_authorities": verified,
            "approval": cross["state"],
        },
        "parent": {"required_authorities": parent["authority_ids"]},
        "renamed": {"required_authorities": renamed["authority_ids"]},
        "source_checks": source_checks(fixture),
    }


def supplied(fixture, client, entries, releases):
    bam = releases["org.bamresearch.bam-masterdata"]
    assert bam["availability"] == "available" and not client.get("/models")["items"]
    definitions = bam["bundle"]["definitions"]
    counts = {k: len(v) for k, v in definitions.items()}
    assert sum(counts.values()) == 11_996
    status, rejected = client.request(
        "POST",
        "/model-previews",
        {
            "source": {"kind": "catalog_release", "schema_release_id": bam["id"]},
            "expected_model_revision": client.get("/capabilities")["model_revision"],
        },
    )
    # This fixture deliberately lacks BAM's institutional vocabulary definitions.
    # The registered semantic validator rejects unresolved native dependencies
    # before it creates a preview. Do not invent institutional terms to pass it.
    assert status == 400 and rejected["code"] == "invalid_model_request", (status, rejected)
    return {
        "catalog": {
            "bam_available_without_preparation": True,
            "definitions_available_before_activation": True,
            "entry": {k: v for k, v in bam.items() if k != "bundle"},
            "definition_counts": counts,
        },
        "native_compatibility": {
            "can_apply": False,
            "http_status": status,
            "code": rejected["code"],
            "preview_created": False,
        },
    }


def composition(fixture, client, entries, releases):
    observed = supplied(fixture, client, entries, releases)
    quality = releases["org.openmis.fixtures.quality"]
    bam = releases["org.bamresearch.bam-masterdata"]
    before_checks = source_checks(fixture)
    body = process_draft(client, quality, bam)
    published = publish(client, body)
    assert published["state"] == "published" and published["steps"] == body["steps"]
    invalid = {}
    for name in (
        "cyclic_graph",
        "duplicate_node",
        "missing_node",
        "undeclared_catalog",
        "unknown_property",
        "hidden_definition_change",
    ):
        bad = deepcopy(body)
        if name == "cyclic_graph":
            bad["steps"][0]["depends_on"] = [bad["steps"][1]["id"]]
        elif name == "duplicate_node":
            bad["steps"][1]["id"] = bad["steps"][0]["id"]
        elif name == "missing_node":
            bad["steps"][0]["depends_on"] = ["missing"]
        elif name == "undeclared_catalog":
            bad["schema_release_ids"] = [quality["id"]]
        elif name == "unknown_property":
            bad["steps"][0]["required_properties"][0]["property_code"] = "UNDECLARED_FIELD"
        else:
            bad["steps"][0]["required_properties"][0]["datatype"] = "VARCHAR"
        status, response = client.request("POST", "/processes", bad)
        assert status in (400, 409, 422), (name, status, response.get("code"))
        invalid[name] = {"outcome": "rejected", "http_status": status}
    proposal = client.proposal(quality)
    pending = deepcopy(body)
    pending["proposal_ids"] = [proposal["id"]]
    pending_process = client.submit("POST", "/processes", pending)
    assert pending_process["state"] == "draft" and pending_process["published_revision"] is None
    status, _ = client.request(
        "POST",
        "/processes/" + segment(pending_process["id"]) + "/publish",
        {
            "expected_draft_revision": pending_process["revision"],
        },
        pending_process["revision"],
    )
    assert status == 422
    source_status = blocked_preview(client, proposal)
    assert source_status == 422
    assert before_checks == source_checks(fixture)
    update_quality_catalog(fixture, client, quality)
    updated = client.get("/schema-catalog")["items"]
    assert len(updated) == len(entries) + 1
    historical = client.get(
        "/processes/" + segment(published["id"]) + "/revisions/" + segment(published["revision"])
    )
    assert historical == published
    observed.update(
        {
            "process": {
                "nodes": [dict(n, unresolved_bindings=[]) for n in published["steps"]],
                "metadata_review_requested": source_checks(fixture) != before_checks,
            },
            "before": {"published_process": published},
            "after": {"published_process": historical},
            "pending_dependency": {
                "draft_preview": "allowed",
                "publish": "blocked",
                "data_entry": "blocked",
                "publication_http_status": status,
                "activation_http_status": source_status,
                "entry_gate": "No published revision or activatable pending metadata; guided forms have their own later acceptance task",
            },
            "invalid_processes": invalid,
            "catalog_update": {"before": len(entries), "after": len(updated)},
        }
    )
    return observed


def update_quality_catalog(fixture, client, quality):
    """Install a synthetic distribution update through the actual startup loader."""
    root = fixture.root / "updated-quality-catalog"
    root.mkdir(mode=0o700)
    base = Path(
        next(p for p in fixture.settings["catalogs"] if (Path(p) / "quality.json").is_file())
    )
    manifest = json.loads((base / "manifest.json").read_text())
    bundle = deepcopy(quality["bundle"])
    bundle["package"]["version"] = "1.0.1"
    text = json.dumps(bundle, indent=2) + "\n"
    (root / "quality.json").write_text(text)
    manifest["revision"] += "-acceptance-update"
    manifest["authorities"][0]["revision"] = manifest["revision"]
    manifest["releases"][0].update(
        version="1.0.1", content_digest=hashlib.sha256(text.encode()).hexdigest()
    )
    write_json(root / "manifest.json", manifest)
    supplied = fixture.stage_catalog(root) if hasattr(fixture, "stage_catalog") else str(root)
    fixture.settings = dict(fixture.settings, catalogs=[*fixture.settings["catalogs"], supplied])
    fixture.stop()
    fixture.start()
    client.rebind(fixture.ready)
