"""Bounded preparation and independent native readback for full local profiles."""

import hashlib
import json
import time
from collections import Counter

from forms_readback import read
from load_intents import Journal
from load_output import Lines, document
from native_assessment_profile import fingerprint, read_database
from native_fixture import digest, write_json


def schema_snapshot(reference, queries):
    # Full content preservation has separate row/byte bounds. A million-record
    # load must compare bounded schema catalogs without scanning every native row.
    result = {}
    for database in ("openbis_prod", "messages_prod", "pathinfo_prod"):
        catalog = read_database(
            reference,
            database,
            queries,
            role="fixture_reader",
            socket=reference.mount + "/socket",
        )["catalog"]
        schema = {key: fingerprint(key, rows) for key, rows in catalog.items()}
        result[database] = hashlib.sha256(
            json.dumps(schema, sort_keys=True, separators=(",", ":")).encode()
        ).hexdigest()
    return result


def wait_for_search(client, *, timeout_seconds=1800):
    if type(timeout_seconds) is not int or not 1 <= timeout_seconds <= 3600:
        raise ValueError("An explicit bounded search preparation deadline is required")
    started = time.monotonic()
    states, generation = Counter(), None
    while True:
        value = client.get("/capabilities")
        current = (value.get("installation_id"), value.get("epoch"))
        if (
            value.get("active_family") != "openmis"
            or value.get("write_mode") != "enabled"
            or not all(current)
            or generation is not None
            and current != generation
        ):
            raise ValueError("Search preparation lost its enabled generation")
        generation = current
        state = value.get("search_index_state")
        if state not in {"ready", "rebuilding", "unavailable"}:
            raise ValueError("Invalid search readiness state")
        states[str(state)] += 1
        if state == "ready":
            return {
                "seconds": time.monotonic() - started,
                "observations": sum(states.values()),
                "states": dict(states),
                "generation": generation,
            }
        if time.monotonic() - started >= timeout_seconds:
            raise ValueError("Search index did not become ready before measurement")
        time.sleep(1)


def verify_java(reference, journal_path, property_code, output):
    count = 0
    with Journal(journal_path, reopen=True) as journal, Lines(output) as evidence:
        cursor = journal.db.execute(
            "SELECT target,body FROM intent WHERE state='completed' AND rowid IN (SELECT max(rowid) FROM intent WHERE state='completed' GROUP BY target) ORDER BY target"
        )
        while rows := cursor.fetchmany(128):
            expected = {
                r["target"]: json.loads(r["body"])["properties"][property_code]["value"]
                for r in rows
            }
            observed = read(reference, list(expected))
            if set(observed) != set(expected) or any(
                observed[key]["properties"].get(property_code) != value
                for key, value in expected.items()
            ):
                raise ValueError("Java readback differs from completed load mutations")
            for value in observed.values():
                evidence.write(value)
                count += 1
    if not count:
        raise ValueError("No completed mutations for independent native readback")
    return {
        "state": "passed",
        "records_verified": count,
        "batch_limit": 128,
        "evidence": str(output),
        "sha256": digest(output),
    }


def finish_report(root, report):
    write_json(root / "progress.json", {"state": report["state"], "phase": "finished"})
    report["evidence"] = {
        str(path.relative_to(root)): digest(path)
        for path in root.rglob("*")
        if path.is_file() and path.suffix in {".json", ".jsonl", ".sqlite"}
    }
    document(root / "run.json", report)
