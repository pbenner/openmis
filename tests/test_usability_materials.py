"""Rehearsal data cannot qualify as an observation of a person."""

import importlib
import json
from pathlib import Path

import pytest

ROOT = Path(__file__).parents[1]


@pytest.fixture
def kit(monkeypatch):
    monkeypatch.syspath_prepend(str(ROOT / "tools"))
    return importlib.import_module("usability_materials")


def test_lookup_requires_the_material_and_date_and_has_one_answer(kit):
    rows = kit.specimens()
    codes = [item["code"] for item in rows]
    assert len(set(codes)) == len(rows) >= 30
    assert sum("MAT-017" in code for code in codes) >= 2
    assert sum("2026-11-18" in code for code in codes) >= 2
    assert [code for code in codes if "MAT-017" in code and "2026-11-18" in code] == [
        "MAT-017-2026-11-18"
    ]
    assert all(row["properties"]["FORMS_SCORE"]["kind"] == "integer" for row in rows)
    assert all(row["properties"]["FORMS_STAGE"]["value"]["term_code"] == "RECEIVED" for row in rows)


def catalog():
    manifest = json.loads((ROOT / "dev/catalog/manifest.json").read_text())
    assignments = []
    properties = []
    for owner, code, label, kind in [
        ("EXPERIMENTAL_STEP.SEM", "SEM.IMAGESIZEX", "Image Size X", "VARCHAR"),
        (
            "EXPERIMENTAL_STEP.IMAGE_SERIES",
            "IMAGE_SERIES_COUNT",
            "Number of images recorded",
            "INTEGER",
        ),
    ]:
        properties.append({"ref": {"code": code}, "label": {"default": label}, "dataType": kind})
        assignments.append(
            {
                "ownerType": {"code": owner, "kind": "object"},
                "property": {"code": code},
                "visibleInEdit": True,
            }
        )
    return {
        **manifest["releases"][0],
        "id": "test-release",
        "bundle": {
            "definitions": {"propertyDefinitions": properties, "propertyAssignments": assignments}
        },
    }


def test_cards_are_separate_from_private_answers_and_steward_uses_pinned_bam(kit):
    release = catalog()
    kit.verify_catalog(release, ROOT)
    cards = kit.cards("MICROSCOPY", "Guided specimen workflow")
    assert set(cards) == {"create", "lookup", "steward", "proposal"}
    assert "MICROSCOPY" in cards["create"] and "Reference material 017" in cards["create"]
    assert "MAT-017" in cards["lookup"] and "18 November 2026" in cards["lookup"]
    assert "Microscopy results" in cards["lookup"] and "MAT-017-2026-11-18" not in cards["lookup"]
    assert "Number of images recorded" in cards["steward"]
    assert "MICROSCOPY_MOUNT_NOTE" not in cards["steward"]
    assert "MICROSCOPY_MOUNT_NOTE" in cards["proposal"]
    with pytest.raises(ValueError, match="differs from the seed"):
        kit.cards("WRONG SPACE", "Guided specimen workflow")


@pytest.mark.parametrize(
    "change", ["different_build", "wrong_type", "wrong_label", "hidden", "collision"]
)
def test_do_not_issue_steward_card_for_changed_or_missing_definitions(kit, change):
    release = catalog()
    definitions = release["bundle"]["definitions"]
    if change == "different_build":
        release["content_digest"] = "0" * 64
    elif change == "wrong_type":
        definitions["propertyDefinitions"][1]["dataType"] = "REAL"
    elif change == "wrong_label":
        definitions["propertyDefinitions"][0]["label"]["default"] = "Different field"
    elif change == "hidden":
        definitions["propertyAssignments"][0]["visibleInEdit"] = False
    else:
        definitions["propertyDefinitions"].append({"ref": {"code": "MICROSCOPY_MOUNT_NOTE"}})
    with pytest.raises(ValueError):
        kit.verify_catalog(release, ROOT)


def test_lookup_checks_association_and_actual_bytes(kit):
    owner = {"id": "specimen", "code": "MAT-017-2026-11-18"}
    dataset = {
        "id": "ds",
        "kind": "datasets",
        "placement": {"kind": "object", "parent_id": "specimen"},
    }
    kit.verify_lookup([owner], [dataset], "specimen", "ds", kit.FILE_BYTES)
    for found, related, payload in [
        ([], [dataset], kit.FILE_BYTES),
        ([owner, owner], [dataset], kit.FILE_BYTES),
        (
            [owner],
            [{**dataset, "placement": {"kind": "object", "parent_id": "different"}}],
            kit.FILE_BYTES,
        ),
        ([owner], [{**dataset, "id": "another"}], kit.FILE_BYTES),
        ([owner], [dataset], b"wrong bytes"),
    ]:
        with pytest.raises(ValueError):
            kit.verify_lookup(found, related, "specimen", "ds", payload)


def test_rehearsal_requires_an_owned_fresh_fixture_and_never_qualifies(kit, tmp_path):
    runner = importlib.import_module("usability_rehearsal")
    root = tmp_path / "new"
    settings = {
        "fixture_only": True,
        "record_operations": True,
        "access_administration": True,
        "evidence_root": str(tmp_path / "evidence"),
    }
    for key in ["fixture_only", "record_operations", "access_administration"]:
        with pytest.raises(ValueError):
            runner.validate({**settings, key: False}, root)
    for invalid in [tmp_path, Path("relative")]:
        with pytest.raises(ValueError):
            runner.validate(settings, invalid)
    with pytest.raises(ValueError):
        runner.validate({**settings, "evidence_root": "relative"}, root)
    runner.validate(settings, root)
    assert not root.exists()
    report = runner.report_header()
    assert report["human_evaluation_performed"] is report["usability_acceptance"] is False
    assert report["fixture_only"] is True
    assert report["compatibility_certified"] is False
    assert report["format"] == "openmis.usability-rehearsal/1"


def test_steward_requires_published_revision_dependency_and_correct_metadata(kit):
    from copy import deepcopy

    process = {
        "state": "published",
        "workspace": {"kind": "spaces", "id": "space"},
        "revision": "v1",
        "published_revision": "v1",
        "schema_release_ids": ["bam"],
        "steps": [],
    }
    for i, (owner, code, _, _) in enumerate(kit.BINDINGS):
        binding = {"schema_release_id": "bam", "kind": "objects", "type_code": owner}
        process["steps"].append(
            {
                "id": str(i),
                "depends_on": ["0"] if i else [],
                "responsible_roles": ["researcher"],
                "inputs": process["steps"][0]["outputs"] if i else [],
                "outputs": [binding],
                "required_properties": [{"type": binding, "property_code": code}],
            }
        )
    kit.verify_process(process, "space", "bam")
    for field in ("depends_on", "inputs", "required_properties", "responsible_roles"):
        changed = deepcopy(process)
        changed["steps"][1][field] = []
        with pytest.raises(ValueError):
            kit.verify_process(changed, "space", "bam")
    for field in ("state", "published_revision", "schema_release_ids"):
        with pytest.raises(ValueError):
            kit.verify_process({**process, field: "another"}, "space", "bam")


def test_review_package_has_only_an_inactive_matching_candidate_and_new_field(kit):
    field = {
        "ref": {"code": kit.NEW_PROPERTY},
        "label": {"default": "Specimen mount note"},
        "dataType": "VARCHAR",
    }
    assignment = {
        "ownerType": {"kind": "object", "code": kit.BINDINGS[0][0]},
        "property": field["ref"],
        "required": False,
    }
    bundle = {"definitions": {"propertyDefinitions": [field], "propertyAssignments": [assignment]}}
    proposal = {
        "state": "draft",
        "base_schema_release_ids": ["bam"],
        "candidate_bundle": bundle,
        "candidate_digest": "1" * 64,
    }
    package = {"proposal": {"candidate_digest": "1" * 64}, "contribution_artifact": bundle}
    kit.verify_package(proposal, package, "bam")
    for change in (
        {"state": "approved"},
        {"base_schema_release_ids": ["other"]},
        {"candidate_digest": "0" * 64},
    ):
        with pytest.raises(ValueError):
            kit.verify_package({**proposal, **change}, package, "bam")
    with pytest.raises(ValueError):
        kit.verify_package(proposal, {**package, "contribution_artifact": {}}, "bam")
    assignment["required"] = True
    with pytest.raises(ValueError):
        kit.verify_package(proposal, package, "bam")
