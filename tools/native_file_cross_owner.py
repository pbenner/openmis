"""Observe copy/move history across fresh native AFS object owners."""

import hashlib
import json

from native_file_catalog import verify as verify_catalog
from native_oracle import dto, ensure, type_id


def run(oracle, prefix, source, report, listing, write, catalog, owner_rows):
    target = oracle.create(
        "createSamples",
        [
            dto(
                "sample.create.SampleCreation",
                code="DESTINATION",
                typeId=type_id(prefix),
                spaceId=dto("space.id.SpacePermId", permId=prefix),
            )
        ],
    )[0]["permId"]
    report["target_owner"] = target
    report["target_catalog_before"] = catalog(oracle.fixture, target)
    report["target_owner_before"] = owner_rows(oracle.fixture, target)
    status, body = oracle.afs(
        "list", {"owner": target, "source": "/", "recursively": True}, expected_status=(200, 400)
    )
    report["target_listing_before"] = {"status": status, "response": json.loads(body)}

    def observe(stage):
        listing(stage + "_source", source)
        listing(stage + "_target", target)

    def transfer(method, path, destination):
        oracle.afs(
            method,
            {"sourceOwner": source, "source": path, "targetOwner": target, "target": destination},
        )

    write("/file.bin", b"older version")
    oracle.afs("snapshot", {"owner": source, "source": "/file.bin"})
    write("/file.bin", b"newer version")
    write("/tree/nested.bin", b"nested bytes")
    oracle.afs("snapshot", {"owner": source, "source": "/tree/nested.bin"})
    listing("initial_source", source)
    transfer("copy", "/file.bin", "/copied.bin")
    observe("file_copied")
    transfer("move", "/file.bin", "/moved.bin")
    observe("file_moved")
    transfer("copy", "/tree", "/copied-tree")
    observe("directory_copied")
    transfer("move", "/tree", "/moved-tree")
    observe("directory_moved")


def verify(report):
    for stage, rows in report["stages"].items():
        owner = report["owner"] if stage.endswith("_source") else report["target_owner"]
        ensure(
            all(r["owner"] == owner for r in rows), "Cross-owner listing attributed to wrong owner"
        )
        ensure(
            len({r["path"] for r in rows}) == len(rows), "Cross-owner listing has duplicate paths"
        )

    def files(stage):
        return {
            r["path"]: (r["size"], r["sha256"])
            for r in report["stages"][stage]
            if not r["directory"]
        }

    def content(data):
        return len(data), hashlib.sha256(data).hexdigest()

    initial = files("initial_source")
    history = {p: v for p, v in initial.items() if p.startswith("/.afs.snapshots/file.bin/")}
    nested = {p: v for p, v in initial.items() if p.startswith("/tree/")}
    ensure(
        initial.get("/file.bin") == content(b"newer version"), "Cross-owner initial file differs"
    )
    ensure(
        len(history) == 1 and set(history.values()) == {content(b"older version")},
        "Cross-owner initial history differs",
    )
    ensure(
        len(nested) == 2 and set(nested.values()) == {content(b"nested bytes")},
        "Cross-owner nested history differs",
    )
    ensure(
        len(initial) == 4 and not any(report["target_catalog_before"].values()),
        "Cross-owner fixture is not fresh",
    )
    missing = report["target_listing_before"]
    ensure(
        missing["status"] == 400
        and missing["response"]["error"][1]["exceptionCode"] == 30001
        and "NoSuchFileException" in missing["response"]["error"][1]["message"],
        "Native empty owner listing behavior differs",
    )
    copied = {"/copied.bin": content(b"newer version")}
    moved = {
        **copied,
        "/moved.bin": content(b"newer version"),
        **{p.replace("/file.bin/", "/moved.bin/", 1): v for p, v in history.items()},
    }
    copied_tree = {p.replace("/tree/", "/copied-tree/", 1): v for p, v in nested.items()}
    moved_tree = {p.replace("/tree/", "/moved-tree/", 1): v for p, v in nested.items()}
    for stage, source, target in [
        ("file_copied", initial, copied),
        ("file_moved", nested, moved),
        ("directory_copied", nested, {**moved, **copied_tree}),
        ("directory_moved", {}, {**moved, **copied_tree, **moved_tree}),
    ]:
        ensure(
            files(stage + "_source") == source, "Cross-owner source bytes/history differ: " + stage
        )
        ensure(
            files(stage + "_target") == target,
            "Cross-owner destination bytes/history differ: " + stage,
        )
    for suffix, owner, before, first in [
        ("source", report["owner"], report["catalog"]["before_files"], "initial_source"),
        ("target", report["target_owner"], report["target_catalog_before"], "file_copied_target"),
    ]:
        stages = {
            k: v
            for k, v in report["stages"].items()
            if k.endswith("_" + suffix) and not (suffix == "target" and k == "initial_target")
        }
        verify_catalog(
            {
                "owner": owner,
                "stages": stages,
                "catalog": {"before_files": before, **{k: report["catalog"][k] for k in stages}},
            },
            initial_stage=first,
        )
        registered = report["owner_rows"][first]
        ensure(
            all(report["owner_rows"][stage] == registered for stage in stages),
            "Cross-owner later file operation modified its owner",
        )
