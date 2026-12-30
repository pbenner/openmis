"""Bounded, independent native SQL/filesystem snapshots for preservation checks.

Every SQL statement runs in a read-only repeatable-read transaction. Table digests
include complete native rows, including timestamp precision and unexposed fields.
Sequence state is inventoried separately from schema shape. No native object is added.
"""

import hashlib
import json
import re

from native_assessment_profile import fingerprint, read_database
from native_fixture import digest


def identifier(value):
    if not re.fullmatch(r"[a-z_][a-z0-9_]{0,62}", value):
        raise ValueError("Unsupported native SQL identifier")
    return '"' + value + '"'


def database_snapshot(reference, database, *, role, socket):
    inventory = read_database(
        reference,
        database,
        {
            "tables": "SELECT relname AS name FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='public' AND c.relkind IN ('r','p') ORDER BY relname",
            "sequences": "SELECT sequencename AS name FROM pg_sequences WHERE schemaname='public' ORDER BY sequencename",
        },
        role=role,
        socket=socket,
    )["catalog"]
    queries = {}
    for row in inventory["tables"]:
        name = identifier(row["name"])
        # A length prefix prevents concatenation ambiguity; text ordering preserves
        # duplicates. PostgreSQL's native JSON encoder retains microseconds/numbers.
        queries["table_" + row["name"]] = (
            "SELECT count(*) AS rows,coalesce(sum(octet_length(value)),0) AS bytes,"
            "encode(sha256(convert_to(coalesce(string_agg(octet_length(value)::text||':'||value,'' ORDER BY value),''),'UTF8')),'hex') AS sha256 "
            f"FROM (SELECT row_to_json(t)::text AS value FROM public.{name} t LIMIT 100001) bounded"
        )
    for row in inventory["sequences"]:
        queries["sequence_" + row["name"]] = (
            f"SELECT last_value::text,is_called FROM public.{identifier(row['name'])}"
        )
    data = read_database(reference, database, queries, role=role, socket=socket)["catalog"]
    tables, sequences = {}, {}
    for key, rows in data.items():
        if len(rows) != 1:
            raise ValueError("Native preservation query returned an invalid shape")
        if key.startswith("table_"):
            if rows[0]["rows"] > 100000 or rows[0]["bytes"] > 67_108_864:
                raise ValueError("Native table preservation budget exceeded")
            tables[key.removeprefix("table_")] = rows[0]
        else:
            sequences[key.removeprefix("sequence_")] = rows[0]
    return {
        "tables": tables,
        "sequences": sequences,
        "history": {k: v for k, v in tables.items() if k.endswith("_history")},
    }


def file_snapshot(root, *, max_total_bytes=67_108_864):
    if not root.is_absolute() or not root.is_dir():
        raise ValueError("An explicit committed root is required")
    if not isinstance(max_total_bytes, int) or not 1 <= max_total_bytes <= 1 << 40:
        raise ValueError("An explicit bounded preservation byte budget is required")
    files = {}
    total = 0
    for path in sorted(root.rglob("*")):
        if path.is_symlink():
            raise ValueError("Unexpected link in the native committed inventory")
        if not path.is_file():
            continue
        total += path.stat().st_size
        if total > max_total_bytes or len(files) >= 65536:
            raise ValueError("Native file preservation budget exceeded")
        files[path.relative_to(root).as_posix()] = {
            "size": path.stat().st_size,
            "sha256": digest(path),
        }
    return files


def snapshot(reference, queries, *, role, socket, root, max_total_file_bytes=67_108_864):
    output = {
        "schema": {},
        "research_content": {},
        "sequences": {},
        "history": {},
        "files": file_snapshot(root, max_total_bytes=max_total_file_bytes),
    }
    for database in ("openbis_prod", "messages_prod", "pathinfo_prod"):
        catalog = read_database(reference, database, queries, role=role, socket=socket)["catalog"]
        schema = {key: fingerprint(key, rows) for key, rows in catalog.items()}
        output["schema"][database] = hashlib.sha256(
            json.dumps(schema, sort_keys=True, separators=(",", ":")).encode()
        ).hexdigest()
        data = database_snapshot(reference, database, role=role, socket=socket)
        output["research_content"][database] = data["tables"]
        output["sequences"][database] = data["sequences"]
        output["history"][database] = data["history"]
    return output
