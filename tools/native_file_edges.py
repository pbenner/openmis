"""Synthetic native-only trash collisions, directory merges and hash invalidation."""

import hashlib
import re

from native_oracle import ensure


def run(oracle, owner, listing, write, read):
    def trash(path):
        oracle.afs("delete", {"owner": owner, "source": path, "trash": True})

    def snapshot(path):
        oracle.afs("snapshot", {"owner": owner, "source": path})

    def native_hash(path):
        _, body = oracle.afs("hash", {"owner": owner, "source": path})
        return body.decode()

    path = "/collision.bin"
    write(path, b"older")
    snapshot(path)
    trash(path)
    listing("collision_first")
    write(path, b"newer")
    snapshot(path)
    listing("collision_incoming")
    trash(path)
    listing("collision_second")
    # Equal basename nested in two directory generations; the old siblings and
    # both snapshot sets must survive native's merge into the existing trash tree.
    write("/merge/nested/same.bin", b"old-tree")
    write("/merge/only-old.bin", b"keep-old")
    snapshot("/merge/nested/same.bin")
    trash("/merge")
    listing("merge_first")
    write("/merge/nested/same.bin", b"new-tree")
    write("/merge/only-new.bin", b"keep-new")
    snapshot("/merge/nested/same.bin")
    listing("merge_incoming")
    trash("/merge")
    listing("merge_second")
    write("/hash.bin", b"cache-before")
    before = native_hash("/hash.bin")
    write("/hash.bin", b"cache-after!")
    after = native_hash("/hash.bin")
    ensure(read("/hash.bin", 12) == b"cache-after!", "Hash probe content differs")
    listing("hash_replaced")
    return {"hash_before": before, "hash_after": after}


def verify(report):
    def files(stage, prefix):
        return {
            row["path"]: row["sha256"]
            for row in report["stages"][stage]
            if not row["directory"] and row["path"].startswith(prefix)
        }

    def digest(data):
        return hashlib.sha256(data).hexdigest()

    def collision(stage, parent, basename, old, new):
        rows = files(stage, parent + "/")
        current = parent + "/" + basename
        ensure(rows[current] == digest(new), "Trash collision lost incoming bytes")
        old_names = [p for p in rows if p.startswith(current + "#")]
        ensure(len(old_names) == 1, "Trash collision lost or duplicated the earlier file")
        alternate = old_names[0]
        ensure(rows[alternate] == digest(old), "Trash collision overwrote earlier bytes")
        ensure(
            re.fullmatch(re.escape(current) + r"#\d{4}(?:_\d{2}){5}_\d{3}(?:_\d+)?", alternate),
            "Native collision suffix changed",
        )
        for path, content in ((current, new), (alternate, old)):
            prefix = parent + "/.afs.snapshots/" + path.rsplit("/", 1)[1] + "/"
            versions = files(stage, prefix)
            ensure(
                len(versions) == 1 and set(versions.values()) == {digest(content)},
                "Trash collision lost or mixed associated snapshot bytes",
            )

    collision("collision_second", "/.afs.trash", "collision.bin", b"older", b"newer")
    collision("merge_second", "/.afs.trash/merge/nested", "same.bin", b"old-tree", b"new-tree")
    merged = files("merge_second", "/.afs.trash/merge/")
    ensure(merged["/.afs.trash/merge/only-old.bin"] == digest(b"keep-old"), "Old sibling lost")
    ensure(merged["/.afs.trash/merge/only-new.bin"] == digest(b"keep-new"), "New sibling lost")
    ensure(not files("merge_second", "/merge/"), "Trash merge left active files")
    ensure(
        report["edges"]
        == {
            "hash_before": hashlib.md5(b"cache-before", usedforsecurity=False).hexdigest(),
            "hash_after": hashlib.md5(b"cache-after!", usedforsecurity=False).hexdigest(),
        },
        "Native replacement reused a stale hash cache",
    )


def kind_collisions(oracle, owner, listing, write):
    result = {}
    for label, older_directory in (("older_directory", True), ("older_file", False)):
        path = "/" + label
        write(path + ("/retained" if older_directory else ""), b"older")
        oracle.afs("delete", {"owner": owner, "source": path, "trash": True})
        write(path + ("" if older_directory else "/incoming"), b"newer")
        listing(label + "_before")
        status, response = oracle.afs(
            "delete",
            {"owner": owner, "source": path, "trash": True},
            expected_status=(200, 400, 500),
        )
        result[label] = {"status": status, "response": response.decode()}
        listing(label + "_after")
    return result


def verify_kind_collisions(report):
    for label, directory in (("older_directory", True), ("older_file", False)):
        ensure(report["kind_collisions"][label]["status"] == 200, "Native mixed-kind trash failed")
        rows = {r["path"]: r for r in report["stages"][label + "_after"]}
        current = "/.afs.trash/" + label
        ensure(rows[current]["directory"] is not directory, "Incoming trash kind changed")
        old = [
            path
            for path, row in rows.items()
            if path.startswith(current + "#") and "/" not in path[len(current) :]
        ]
        ensure(len(old) == 1 and rows[old[0]]["directory"] is directory, "Older trash entry lost")
        old_file = old[0] + ("/retained" if directory else "")
        new_file = current + ("" if directory else "/incoming")
        ensure(
            rows[old_file]["sha256"] == hashlib.sha256(b"older").hexdigest(),
            "Older trash bytes changed",
        )
        ensure(
            rows[new_file]["sha256"] == hashlib.sha256(b"newer").hexdigest(),
            "Incoming trash bytes changed",
        )
        ensure(
            not any(p == "/" + label or p.startswith("/" + label + "/") for p in rows),
            "Trashed entry remained active",
        )
