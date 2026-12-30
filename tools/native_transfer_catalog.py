"""Read the native effects of one private uploaded dataset; never mutate SQL."""

import hashlib
import re

from native_file_catalog import observe


def catalog(reference, code):
    result = observe(reference, code)
    result["pathinfo_files"] = reference.rows(
        "pathinfo_prod",
        "SELECT * FROM data_set_files WHERE dase_id IN "
        f"(SELECT id FROM data_sets WHERE code='{code}') ORDER BY id",
    )
    result["physical_codes"] = reference.rows(
        "openbis_prod",
        "SELECT l.code AS locator,v.code AS format,s.code AS store,s.uuid "
        "FROM external_data e JOIN data_all d ON d.id=e.id "
        "JOIN locator_types l ON l.id=e.loty_id "
        "JOIN controlled_vocabulary_terms v ON v.id=e.cvte_id_stor_fmt "
        "JOIN data_stores s ON s.id=d.dast_id "
        f"WHERE d.code='{code}'",
    )
    return result


def owner_rows(reference, owner):
    result = {}
    for kind, table in (("object", "samples_all"), ("collection", "experiments_all")):
        identity = owner.get(kind)
        if identity:
            if not re.fullmatch(r"[0-9]+-[0-9]+", identity["permId"]):
                raise ValueError("Expected the synthetic owner identity")
            result[kind] = reference.rows(
                "openbis_prod", f"SELECT * FROM {table} WHERE perm_id='{identity['permId']}'"
            )
    return result


def filesystem(reference, physical):
    share, location = physical["share_id"], physical["location"]
    if not re.fullmatch(r"[a-zA-Z0-9_-]+", share) or not re.fullmatch(
        r"[a-zA-Z0-9_-]+(?:/[a-zA-Z0-9_-]+)+", location
    ):
        raise ValueError("Unexpected native physical placement")
    root = reference.root / "content/store" / share / location
    entries = []
    for path in [root, *sorted(root.rglob("*"))]:
        if path.is_symlink() or not (path.is_dir() or path.is_file()):
            raise ValueError("The uploaded native tree contains an unsupported file")
        stat = path.stat()
        entries.append(
            {
                "path": path.relative_to(root).as_posix() if path != root else "",
                "directory": path.is_dir(),
                "size_bytes": stat.st_size if path.is_file() else None,
                "modified_epoch_ms": stat.st_mtime_ns // 1_000_000,
                "sha256": hashlib.sha256(path.read_bytes()).hexdigest() if path.is_file() else None,
            }
        )
    return entries
