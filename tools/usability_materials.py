"""Synthetic T144 task inputs. This module never produces participant observations."""

import json
from datetime import date
from pathlib import Path

from acceptance_checks import require

LOOKUP_CODE = "MAT-017-2026-11-18"
REFERENCE_CODE = "REFERENCE_MATERIAL_017"
REFERENCE_NAME = "Reference material 017"
NEW_SCORE = "42"
NEW_NOTES = "MAT-024, optical survey"
FILE_NAME = "Microscopy results.csv"
FILE_BYTES = b"field,features\nA,12\nB,18\nC,15\n"
BAM_PACKAGE = "org.bamresearch.bam-masterdata"
NEW_PROPERTY = "MICROSCOPY_MOUNT_NOTE"
BINDINGS = (
    ("EXPERIMENTAL_STEP.SEM", "SEM.IMAGESIZEX", "Image Size X", "VARCHAR"),
    (
        "EXPERIMENTAL_STEP.IMAGE_SERIES",
        "IMAGE_SERIES_COUNT",
        "Number of images recorded",
        "INTEGER",
    ),
)


def properties(score, notes):
    return {
        "FORMS_SCORE": {"kind": "integer", "value": str(score)},
        "FORMS_STAGE": {
            "kind": "vocabulary",
            "value": {"vocabulary_code": "FORMS_STAGES", "term_code": "RECEIVED"},
        },
        "FORMS_NOTES": {"kind": "multiline_text", "value": notes},
    }


def specimens():
    # The date and material are both part of the public record code. Neither
    # value alone identifies the target. There are no synthetic native dates.
    return [
        {
            "code": f"MAT-{material:03}-{date(2026, 11, day).isoformat()}",
            "properties": properties(material + day, f"Optical survey, field {material}"),
        }
        for material in range(10, 22)
        for day in (17, 18, 19)
    ]


def verify_catalog(release, workspace):
    manifest = json.loads((workspace / "dev/catalog/manifest.json").read_text())
    pinned = next(r for r in manifest["releases"] if r["package_id"] == BAM_PACKAGE)
    require(
        all(release.get(k) == pinned[k] for k in ("package_id", "version", "content_digest")),
        "The supplied BAM release differs from the task card",
    )
    definitions = release["bundle"]["definitions"]
    fields = {p["ref"]["code"]: p for p in definitions["propertyDefinitions"]}
    require(NEW_PROPERTY not in fields, "The proposed property already exists")
    for owner, code, label, datatype in BINDINGS:
        field = fields.get(code, {})
        require(
            field.get("label", {}).get("default") == label
            and field.get("dataType") == datatype
            and any(
                a["ownerType"]["kind"] == "object"
                and a["ownerType"]["code"] == owner
                and a["property"]["code"] == code
                and a["visibleInEdit"] is True
                for a in definitions["propertyAssignments"]
            ),
            f"Missing or changed BAM task binding for {owner} and {code}",
        )


def verify_lookup(matches, datasets, record_id, dataset_id, payload):
    require(
        len(matches) == 1 and matches[0]["id"] == record_id and matches[0]["code"] == LOOKUP_CODE,
        "Expected a unique match for the task specimen",
    )
    require(
        len(datasets) == 1
        and datasets[0]["id"] == dataset_id
        and datasets[0]["kind"] == "datasets"
        and datasets[0]["placement"] == {"kind": "object", "parent_id": record_id},
        "The task dataset is missing, ambiguous or belongs to a different record",
    )
    require(payload == FILE_BYTES, "The microscopy file differs from the prepared data")


def cards(space, process):
    directory = Path(__file__).resolve().parents[1] / "docs/usability/cards"
    cards = {
        name: (directory / f"{name}.md").read_text()
        for name in ("create", "lookup", "steward", "proposal")
    }
    for name, labels in {
        "create": (space, process, NEW_SCORE, NEW_NOTES, REFERENCE_NAME, REFERENCE_CODE),
        "lookup": ("MAT-017", "18 November 2026", FILE_NAME),
        "steward": (space, *(label for row in BINDINGS for label in (row[0], row[2]))),
        "proposal": (NEW_PROPERTY, BINDINGS[0][0]),
    }.items():
        require(
            all(label and label in cards[name] for label in labels),
            f"Task card {name} differs from the seed",
        )
    return cards


def verify_process(process, space, release):
    steps = process["steps"]
    require(
        process["state"] == "published"
        and process["published_revision"] == process["revision"]
        and process["workspace"] == {"kind": "spaces", "id": space}
        and process["schema_release_ids"] == [release]
        and len(steps) == len(BINDINGS),
        "The published workflow has the wrong revision, workspace or metadata model",
    )
    for index, (owner, field, _, _) in enumerate(BINDINGS):
        output = {"schema_release_id": release, "kind": "objects", "type_code": owner}
        node = steps[index]
        require(
            node["depends_on"] == ([steps[0]["id"]] if index else [])
            and node["responsible_roles"] == ["researcher"]
            and node["inputs"] == (steps[0]["outputs"] if index else [])
            and node["outputs"] == [output]
            and node["required_properties"] == [{"type": output, "property_code": field}],
            f"Incorrect workflow or metadata binding for {owner}",
        )


def verify_package(proposal, package, release):
    bundle = proposal["candidate_bundle"]
    require(
        proposal["state"] == "draft"
        and proposal["base_schema_release_ids"] == [release]
        and package["contribution_artifact"] == bundle
        and package["proposal"]["candidate_digest"] == proposal["candidate_digest"],
        "The review package must match the inactive proposal",
    )
    fields = [
        p for p in bundle["definitions"]["propertyDefinitions"] if p["ref"]["code"] == NEW_PROPERTY
    ]
    require(
        len(fields) == 1
        and fields[0]["dataType"] == "VARCHAR"
        and fields[0]["label"]["default"] == "Specimen mount note"
        and any(
            row["property"] == fields[0]["ref"]
            and row["ownerType"]["kind"] == "object"
            and row["ownerType"]["code"] == BINDINGS[0][0]
            and row["required"] is False
            for row in bundle["definitions"]["propertyAssignments"]
        ),
        "The proposal does not add the requested optional text field",
    )
