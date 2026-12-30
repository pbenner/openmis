"""Observe AFS lifecycle through the sole active native writer, in a fresh owner.

This establishes version-specific facts, not OpenMIS compatibility. Inputs and
outputs are explicit; the unchanged installer binaries remain the reference.
"""

import argparse
import hashlib
import json
import uuid
from pathlib import Path

from compatibility_fixture import CycleFixture
from compatibility_reference import verify_installed_reference
from native_file_access import attribution as observe_attribution
from native_file_access import run as observe_access
from native_file_access import verify as verify_access
from native_file_access import verify_attribution
from native_file_catalog import observe as observe_catalog
from native_file_catalog import observe_owner
from native_file_catalog import verify as verify_catalog
from native_file_cross_owner import run as observe_cross_owner
from native_file_cross_owner import verify as verify_cross_owner
from native_file_edges import kind_collisions, verify_kind_collisions
from native_file_edges import run as observe_edges
from native_file_edges import verify as verify_edges
from native_file_placements import run as observe_placements
from native_file_placements import verify as verify_placements
from native_fixture import digest, load_config, write_json
from native_oracle import NativeOracle, decode_chunk, dto, encode_chunk, ensure, type_id

AFS_FILESYSTEM_SHA256 = "abed033b97b0c9610e25adee0c90bbcfb230e57c67897c9d9b7b1b3fdb17fcf4"


def parse_listing(body):
    """The bundled AFS client uses six tab-separated fields, not JSON."""
    result = []
    for line in body.decode("utf-8").splitlines():
        parts = line.split("\t")
        if len(parts) != 6 or parts[3] not in {"true", "false"}:
            raise ValueError("Unrecognized native AFS listing row")
        owner, path, name, directory, size, modified = parts
        if not owner or not path.startswith("/") or not name:
            raise ValueError("Incomplete native AFS listing identity")
        result.append(
            {
                "owner": owner,
                "path": path,
                "name": name,
                "directory": directory == "true",
                "size": int(size) if size else None,
                "modified_epoch_ms": int(modified),
            }
        )
    return result


def verify_observations(report):
    """Independent expected bytes and lifecycle relationships for this fixture."""
    stages = report["stages"]

    def files(stage):
        return {
            row["path"]: (row["size"], row["sha256"])
            for row in stages[stage]
            if not row["directory"]
        }

    original = b"initial\x00\xff bytes"
    before = (len(original), hashlib.sha256(original).hexdigest())
    after = (3, hashlib.sha256(b"new").hexdigest())
    source = "/folder ü/value.bin"
    ensure(files("created") == {source: before}, "Unexpected initial AFS content")
    once = files("snapshot_once")
    twice = files("snapshot_twice")
    ensure(len(once) == 2 and len(twice) == 3, "Snapshots must append independent copies")
    names = {path.rsplit("/", 1)[1] for path in twice if path != source}
    ensure(len(names) == 2, "Snapshot names were reused")
    for stage, location, current in [
        ("snapshot_twice", source, before),
        ("replaced", source, after),
        ("moved", "/moved.bin", after),
        ("trashed", "/.afs.trash/moved.bin", after),
        ("restored", "/restored.bin", after),
    ]:
        rows = files(stage)
        ensure(rows[location] == current, "Current file bytes differ")
        parent, name = location.rsplit("/", 1)
        snapshots = {f"{parent}/.afs.snapshots/{name}/{version}": before for version in names}
        ensure(
            all(rows.get(path) == content for path, content in snapshots.items()),
            "Snapshot bytes or identities changed",
        )
        ensure(
            len(rows) == 3 + int(stage in {"moved", "trashed", "restored"}),
            "Unexpected history entries",
        )
    ensure(
        bytes.fromhex(report["short_write_bytes_hex"]) == b"new" + original[3:],
        "Native short write semantics differ",
    )
    ensure(
        files("copied") == {**files("replaced"), "/copy.bin": after},
        "File copy unexpectedly copied history",
    )
    ensure(files("purged") == {"/copy.bin": after}, "Purge retained source snapshots")
    tree = {
        path: value
        for path, value in files("directory_created").items()
        if path.startswith("/tree/")
    }
    ensure(len(tree) == 2 and set(tree.values()) == {before}, "Missing nested content or snapshot")
    copied = {path.replace("/tree/", "/tree-copy/", 1): value for path, value in tree.items()}
    for stage, prefix in [
        ("directory_moved", "/tree-moved/"),
        ("directory_copied", "/tree-moved/"),
        ("directory_trashed", "/.afs.trash/tree-moved/"),
        ("directory_restored", "/restored-tree/"),
    ]:
        expected = {
            "/copy.bin": after,
            **{path.replace("/tree/", prefix, 1): value for path, value in tree.items()},
        }
        if stage != "directory_moved":
            expected.update(copied)
        ensure(files(stage) == expected, "Directory operation changed its nested snapshots")
    ensure(
        files("directory_purged") == {"/copy.bin": after, **copied},
        "Directory purge changed the independent copy",
    )
    rejection = report["directory_snapshot_rejection"]
    ensure(
        rejection["status"] == 400
        and json.loads(rejection["body"])["error"][1]["exceptionCode"] == 10014,
        "Directory snapshots must fail as non-regular files",
    )


def run(args):
    if any(
        not getattr(args, name).is_absolute()
        for name in ("reference_config", "profile", "patch_manifest", "output")
    ):
        raise ValueError("Every input and output path must be absolute")
    if args.output.exists():
        raise ValueError("Select a fresh output directory to preserve previous observations")
    reference = CycleFixture(load_config(args.reference_config))
    profile = json.loads(args.profile.read_text())
    patch = json.loads(args.patch_manifest.read_text())
    before = verify_installed_reference(reference, profile, patch)
    library = reference.root / "installed/servers/afs-server/lib/lib-transactional-file-system.jar"
    ensure(digest(library) == AFS_FILESYSTEM_SHA256, "Unverified native AFS filesystem library")
    labels = json.loads(
        reference.engine(
            ["inspect", "--format", "{{json .Config.Labels}}", reference.prefix + "-as"]
        ).stdout
    )
    epoch = int(labels["openmis.epoch"])
    roles = reference.rows(
        "postgres",
        "SELECT rolname FROM pg_roles WHERE rolcanlogin AND (rolname='fixture_owner' "
        "OR rolname ~ '^fixture_(legacy|openmis)_[0-9]+$')",
    )
    if labels["openmis.installation"] != reference.prefix or roles != [
        {"rolname": f"fixture_legacy_{epoch}"}
    ]:
        raise ValueError("The selected fixture must have only its active native writer")
    prefix = "OM_FILES_" + uuid.uuid4().hex[:12].upper()
    oracle = NativeOracle(reference, {"namespace": prefix}, client_directory="client")
    args.output.mkdir(mode=0o700, parents=True)
    report = {
        "format": "openmis.native-file-lifecycle/1",
        "state": "running",
        "fixture_only": True,
        "namespace": prefix,
        "observer_sha256": digest(Path(__file__)),
        "native_before": before,
        "filesystem_library_sha256": digest(library),
        "compatibility_certified": False,
        "stages": {},
    }
    (args.output / Path(__file__).name).write_bytes(Path(__file__).read_bytes())
    report["observer_helpers"] = {}
    for name in (
        "native_file_catalog.py",
        "native_file_edges.py",
        "native_file_access.py",
        "native_file_placements.py",
        "native_file_cross_owner.py",
    ):
        helper = Path(__file__).with_name(name)
        (args.output / name).write_bytes(helper.read_bytes())
        report["observer_helpers"][name] = digest(helper)

    def save():
        write_json(args.output / "observations.json", reference.sanitize(report))

    oracle.token = reference.login()
    try:
        oracle.create("createSpaces", [dto("space.create.SpaceCreation", code=prefix)])
        oracle.create(
            "createSampleTypes",
            [dto("sample.create.SampleTypeCreation", code=prefix, listable=True)],
        )
        if args.suite == "placements":
            report["format"] = "openmis.native-file-placements/1"
            report["owner_placements"] = observe_placements(oracle, prefix)
            verify_placements(report)
            ensure(
                digest(library) == AFS_FILESYSTEM_SHA256,
                "Native AFS library changed during observation",
            )
            report["native_after"] = verify_installed_reference(reference, profile, patch)
            report["state"] = "complete"
            save()
            print("Native owner placements observed; OpenMIS compatibility remains uncertified")
            return
        owner = oracle.create(
            "createSamples",
            [
                dto(
                    "sample.create.SampleCreation",
                    code="FILES",
                    typeId=type_id(prefix),
                    spaceId=dto("space.id.SpacePermId", permId=prefix),
                )
            ],
        )[0]["permId"]
        report["owner"] = owner
        report["catalog"] = {"before_files": observe_catalog(reference, owner)}
        report["owner_rows"] = {"before_files": observe_owner(reference, owner)}
        save()

        def listing(stage, selected_owner=owner):
            _, body = oracle.afs(
                "list", {"owner": selected_owner, "source": "/", "recursively": True}
            )
            entries = parse_listing(body)
            for entry in entries:
                if not entry["directory"]:
                    ensure(0 <= entry["size"] <= 256, "Unexpected fixture file size")
                    data = read(entry["path"], entry["size"], selected_owner)
                    ensure(len(data) == entry["size"], "Native read length differs from listing")
                    entry["sha256"] = hashlib.sha256(data).hexdigest()
            report["stages"][stage] = entries
            report["catalog"][stage] = observe_catalog(reference, selected_owner)
            report["owner_rows"][stage] = observe_owner(reference, selected_owner)
            save()
            return entries

        def write(path, data):
            oracle.afs("write", {}, encode_chunk(owner, path, 0, len(data), data))

        def read(path, size, selected_owner=owner):
            _, body = oracle.afs("read", {}, encode_chunk(selected_owner, path, 0, size, b""))
            return decode_chunk(body)["data"]

        def move(source, target, method="move"):
            oracle.afs(
                method,
                {"sourceOwner": owner, "source": source, "targetOwner": owner, "target": target},
            )

        if args.suite == "cross-owner":
            report["format"] = "openmis.native-file-cross-owner/1"
            observe_cross_owner(
                oracle, prefix, owner, report, listing, write, observe_catalog, observe_owner
            )
            verify_cross_owner(report)
            ensure(
                digest(library) == AFS_FILESYSTEM_SHA256,
                "Native AFS library changed during observation",
            )
            report["native_after"] = verify_installed_reference(reference, profile, patch)
            report["state"] = "complete"
            save()
            print("Native cross-owner history observed; OpenMIS compatibility remains uncertified")
            return
        if args.suite == "collisions":
            report["format"] = "openmis.native-file-kind-collisions/1"
            report["kind_collisions"] = kind_collisions(oracle, owner, listing, write)
            verify_kind_collisions(report)
            verify_catalog(report, initial_stage="older_directory_before")
            ensure(
                digest(library) == AFS_FILESYSTEM_SHA256,
                "Native AFS library changed during observation",
            )
            report["native_after"] = verify_installed_reference(reference, profile, patch)
            report["state"] = "complete"
            save()
            print("Native kind collisions observed; OpenMIS compatibility remains uncertified")
            return
        oracle.afs("create", {"owner": owner, "source": "/folder ü", "directory": True})
        source = "/folder ü/value.bin"
        original = b"initial\x00\xff bytes"
        replacement = b"new"
        write(source, original)
        listing("created")
        oracle.afs("snapshot", {"owner": owner, "source": source})
        listing("snapshot_once")
        oracle.afs("snapshot", {"owner": owner, "source": source})
        listing("snapshot_twice")
        # AFS writes are offset writes: replacing with shorter data must explicitly truncate.
        write(source, replacement)
        report["short_write_bytes_hex"] = read(source, len(original)).hex()
        listing("short_write")
        oracle.afs("truncate", {"owner": owner, "source": source, "size": len(replacement)})
        ensure(
            read(source, len(replacement)) == replacement,
            "Truncation did not retain the requested bytes",
        )
        listing("replaced")
        move(source, "/copy.bin", "copy")
        listing("copied")
        move(source, "/moved.bin")
        listing("moved")
        oracle.afs("delete", {"owner": owner, "source": "/moved.bin", "trash": True})
        entries = listing("trashed")
        # Native listing keys are retained in the report; use the verified public path field.
        paths = [entry["path"] for entry in entries if not entry["directory"]]
        trash = [path for path in paths if path.endswith("/moved.bin") and ".afs.trash/" in path]
        ensure(len(trash) == 1, "Expected one native trash entry")
        move(trash[0], "/restored.bin")
        ensure(read("/restored.bin", len(replacement)) == replacement, "Restored bytes differ")
        listing("restored")
        oracle.afs("delete", {"owner": owner, "source": "/restored.bin", "trash": False})
        listing("purged")
        status, body = oracle.afs(
            "snapshot", {"owner": owner, "source": "/folder ü"}, expected_status=(400, 404, 500)
        )
        report["directory_snapshot_rejection"] = {"status": status, "body": body.decode()}
        nested = "/tree/nested/value.bin"
        write(nested, original)
        oracle.afs("snapshot", {"owner": owner, "source": nested})
        listing("directory_created")
        move("/tree", "/tree-moved")
        listing("directory_moved")
        move("/tree-moved", "/tree-copy", "copy")
        listing("directory_copied")
        oracle.afs("delete", {"owner": owner, "source": "/tree-moved", "trash": True})
        listing("directory_trashed")
        move("/.afs.trash/tree-moved", "/restored-tree")
        listing("directory_restored")
        oracle.afs("delete", {"owner": owner, "source": "/restored-tree", "trash": False})
        listing("directory_purged")
        report["edges"] = observe_edges(oracle, owner, listing, write, read)
        verify_observations(report)
        verify_edges(report)
        verify_catalog(report)
        report["owner_access"] = observe_access(oracle, prefix)
        verify_access(report)
        report["initial_attribution"] = observe_attribution(oracle, prefix)
        verify_attribution(report)
        report["owner_placements"] = observe_placements(oracle, prefix)
        verify_placements(report)
        ensure(
            digest(library) == AFS_FILESYSTEM_SHA256,
            "Native AFS library changed during observation",
        )
        report["native_after"] = verify_installed_reference(reference, profile, patch)
        report["state"] = "complete"
        save()
    except Exception as error:
        report["state"] = "failed"
        report["error"] = str(error)
        save()
        raise
    finally:
        oracle.request("logout", [oracle.token])
    print("Native file observations completed; OpenMIS compatibility remains uncertified")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference-config", "profile", "patch-manifest", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument(
        "--suite",
        choices=("lifecycle", "placements", "collisions", "cross-owner"),
        default="lifecycle",
    )
    run(parser.parse_args())


if __name__ == "__main__":
    main()
