"""Rehearse the synthetic task cards on a fresh, disposable native fixture."""

import argparse
import fcntl
import sys
from pathlib import Path, PurePosixPath

import files_guided_readback
import forms_readback
import usability_materials as kit
import usability_steward
from acceptance_checks import require
from compatibility_reference import verify_installed_reference
from compatibility_scenarios import load
from files_crash import sha, stage
from files_data import prepare
from files_dataset_states import dataset_path
from files_fixture import FilesFixture
from files_guidance_setup import completed, registrations
from files_http import FileClient
from files_search_predicates import ready_search
from forms_browser import detail, guided, link, pending, settle, values
from forms_fixture import mutation
from governance_browser import browser
from governance_cases import catalog
from governance_http import segment
from load_configuration import read_json
from native_fixture import digest, write_json
from playwright.sync_api import expect

WORKSPACE = Path(__file__).resolve().parents[1]
RESEARCHER = "fixture_observer"


def validate(settings, root):
    require(sys.flags.optimize == 0, "Fixture assertions must be enabled")
    require(
        root.is_absolute() and not root.exists() and not root.is_symlink(),
        "Use a fresh absolute rehearsal root",
    )
    for flag in ("fixture_only", "record_operations", "access_administration"):
        require(settings.get(flag) is True, f"Rehearsal requires {flag}")
    evidence = Path(settings["evidence_root"])
    require(evidence.is_absolute() and not evidence.is_symlink(), "Invalid fixture evidence root")


def report_header():
    return {
        "format": "openmis.usability-rehearsal/1",
        "state": "running",
        "fixture_only": True,
        "human_evaluation_performed": False,
        "usability_acceptance": False,
        "compatibility_certified": False,
    }


def seed(fixture, admin, forms):
    space = forms["space"]["id"]
    observer = fixture.ready["sessions"][RESEARCHER + ":bearer"]["identity_id"]
    mutation(
        fixture,
        admin,
        "POST",
        "/grants",
        {
            "subject": {"kind": "identity", "id": observer},
            "role": "USER",
            "scope": {"kind": "space", "entity_id": space},
        },
    )
    records = {}
    reference = {"code": kit.REFERENCE_CODE, "properties": kit.properties(17, kit.REFERENCE_NAME)}
    for row in [reference, *kit.specimens()]:
        record = mutation(
            fixture,
            admin,
            "POST",
            "/entities/objects",
            {
                **row,
                "type_code": "FORMS_SPECIMEN",
                "placement": {"kind": "space", "parent_id": space},
                "process_context": forms["context"],
            },
        )["result"]["value"]
        require(
            record["code"] == row["code"] and record["properties"] == row["properties"],
            "Unexpected specimen values",
        )
        records[row["code"]] = record
    return records


def register(fixture, admin, target, owner):
    target = dict(target, owner={"kind": "objects", "id": owner["id"]})
    before = registrations(fixture)
    transfer, checksums = stage(admin, target, {kit.FILE_NAME: kit.FILE_BYTES})
    receipt = admin.finalize(fixture, transfer, checksums)
    return completed(fixture, receipt["id"], target["process_context"], before)["entity_id"]


def check_search(reader, owner, dataset):
    matches = ready_search(reader, {"kinds": ["objects"], "query": kit.LOOKUP_CODE})
    related = ready_search(
        reader,
        {
            "kinds": ["datasets"],
            "filter": {
                "kind": "predicate",
                "field": "location",
                "operator": "eq",
                "value": {"kind": "text", "value": owner["id"]},
            },
        },
    )
    path = dataset_path(dataset) + "/files"
    files = [f for f in reader.get(path)["items"] if not f["directory"]]
    require(
        len(files) == 1 and PurePosixPath(files[0]["logical_path"]).name == kit.FILE_NAME,
        "Unexpected dataset files",
    )
    status, _, payload = reader.raw("GET", path + "/" + segment(files[0]["id"]) + "/content")
    require(status == 200, "Researcher cannot read microscopy data")
    kit.verify_lookup(matches["items"], related["items"], owner["id"], dataset, payload)
    return related["items"][0], files[0]["logical_path"]


def open_specimen(b, query, record):
    b.goto("/records")
    page = b.page
    page.get_by_label("Identifier, code or name").fill(query)
    page.get_by_role("button", name="Search records", exact=True).click()
    page.get_by_role("link", name=record["code"], exact=True).click()
    expect(page.get_by_role("heading", name=record["code"], exact=True)).to_be_visible()
    expect(page.get_by_text(record["id"], exact=True)).to_be_visible()


def create_record(b, fixture, reader, forms, reference):
    open_specimen(b, kit.REFERENCE_CODE, reference)
    guided(b, forms)
    values(b, forms, kit.NEW_SCORE, kit.NEW_NOTES)
    created = settle(b, fixture, reader, pending(b, fixture, reader))
    record = created["result"]["value"]
    detail(b, record)
    linked = link(b, fixture, reader, reference, "semantic_reference")
    final = reader.get("/entities/objects/" + segment(record["id"]))
    require(
        final["properties"]
        == {
            **kit.properties(kit.NEW_SCORE, kit.NEW_NOTES),
            "FORMS_REFERENCE": {
                "kind": "object",
                "value": {"kind": "objects", "id": reference["id"]},
            },
        },
        "Saved reference or specimen values differ from the task card",
    )
    return final, [created["id"], linked["id"]]


def find_dataset(b, owner, dataset, file_path):
    page = b.page
    open_specimen(b, "MAT-017", owner)
    b.goto("/records")
    page.get_by_label("Record kind", exact=True).select_option("datasets")
    page.get_by_label("Location", exact=True).fill(owner["id"])
    page.get_by_role("button", name="Search records", exact=True).click()
    page.get_by_role("link", name=dataset["code"], exact=True).click()
    panel = page.get_by_role("region", name="Dataset files", exact=True)
    expect(panel.get_by_text(file_path, exact=True)).to_be_visible()


def rehearse(fixture, report):
    admin = FileClient(fixture.ready)
    _, releases = catalog(admin)
    bam = releases[kit.BAM_PACKAGE]
    kit.verify_catalog(bam, WORKSPACE)
    data = prepare(fixture, admin, space_code="MICROSCOPY")
    forms = data["forms"]
    records = seed(fixture, admin, forms)
    owner, reference = records[kit.LOOKUP_CODE], records[kit.REFERENCE_CODE]
    dataset = register(fixture, admin, data["target"], owner)
    reader = FileClient(fixture.ready, RESEARCHER)
    row, file_path = check_search(reader, owner, dataset)
    cards = fixture.root / "cards"
    cards.mkdir()
    for name, card in kit.cards(forms["space"]["code"], forms["process"]["name"]).items():
        (cards / f"{name}.md").write_text(card)
    report.update(
        installation=fixture.reference.prefix,
        epoch=fixture.writer["epoch"],
        model_revision=admin.get("/capabilities")["model_revision"],
        bam={k: bam[k] for k in ("id", "package_id", "version", "content_digest")},
        bindings=kit.BINDINGS,
        card_sha256={p.name: digest(p) for p in sorted(cards.iterdir())},
        process_context=forms["context"],
        space_id=forms["space"]["id"],
        records={code: {k: v[k] for k in ("id", "revision")} for code, v in records.items()},
        lookup_id=owner["id"],
        dataset_id=dataset,
        dataset_revision=row["revision"],
        file_path=file_path,
        file_sha256=sha(kit.FILE_BYTES),
        reference_id=reference["id"],
        relationship="semantic_reference",
    )
    with browser(fixture) as b:
        b.session(RESEARCHER)
        created, receipts = create_record(b, fixture, reader, forms, reference)
        find_dataset(b, owner, row, file_path)
        report.update(
            browser_version=b.report()["version"],
            operation_ids=receipts,
            saved=created["properties"],
            created_id=created["id"],
        )
    report["steward_rehearsal"] = usability_steward.rehearse(
        fixture, admin, bam["id"], forms["space"]["id"]
    )
    return [*records.values(), created]


def exercise(settings, root):
    root.mkdir(mode=0o700)
    fixture = FilesFixture(settings, root)
    report = report_header()
    path = root / "seed-manifest.json"
    write_json(path, report)
    try:
        ui = Path(settings["ui"])
        report.update(
            worker_sha256=digest(settings["executable"]),
            ui_sha256={
                str(p.relative_to(ui)): digest(p) for p in sorted(ui.rglob("*")) if p.is_file()
            },
        )
        profile, patch = load(Path(settings["profile"])), load(Path(settings["patch_manifest"]))
        report["reference"] = verify_installed_reference(fixture.reference, profile, patch)
        try:
            fixture.enter()
            records = rehearse(fixture, report)
        finally:
            fixture.leave()
            report["writer_handback_completed"] = True
        verify_installed_reference(fixture.reference, profile, patch)
        observed = forms_readback.read(fixture.reference, [r["id"] for r in records])
        for record in records:
            expected = forms_readback.expected(record)
            require(
                {k: observed[record["id"]][k] for k in expected} == expected,
                "Java returned different record values",
            )
        readback = root / "java-readback.json"
        write_json(readback, observed)
        report.update(
            java_records=len(observed),
            java_readback_sha256=digest(readback),
            dataset_readback=files_guided_readback.native(
                fixture, {"microscopy": {"entity_id": report["dataset_id"]}}, kit.FILE_BYTES
            ),
            state="passed",
        )
    except BaseException:
        report["state"] = "failed"
        raise
    finally:
        write_json(path, report)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--settings", type=Path, required=True)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--fixture-only", action="store_true", required=True)
    args = parser.parse_args()
    settings = read_json(args.settings, private=True)
    validate(settings, args.root)
    evidence = Path(settings["evidence_root"])
    evidence.mkdir(mode=0o700, exist_ok=True)
    with (evidence / "scenario.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        exercise(settings, args.root)
    print("Synthetic rehearsal passed. Human evaluation remains unrun.")


if __name__ == "__main__":
    main()
