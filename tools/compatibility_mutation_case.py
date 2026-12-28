"""Durable Rust mutations, independently read back by the pinned Java services."""

import json
from collections import Counter
from pathlib import Path

from compatibility_cycles import Cycles
from compatibility_evidence import read_comparisons
from compatibility_generation import command, read_snapshot
from compatibility_history_comparison import adapter_interval
from compatibility_oracle import capture
from compatibility_roundtrip import create_records, mutate_records
from native_fixture import write_json


def encoded(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))


def interval_events(intervals):
    """Keep multiplicity and both interval boundaries; no invented audit actions."""
    events = Counter()
    for subject, entries in intervals.items():
        for entry in entries:
            value = {k: v for k, v in entry.items() if k not in ("from_ms", "until_ms")}
            for boundary in ("from_ms", "until_ms"):
                if entry[boundary] is not None:
                    events[
                        encoded(
                            dict(value, subject=subject, boundary=boundary, at_ms=entry[boundary])
                        )
                    ] += 1
    return events


def rust_events(snapshot, identities):
    return interval_events(
        {
            subject: [
                value
                for entry in entries
                if (value := adapter_interval(entry, identities)) is not None
            ]
            for subject, entries in snapshot["history"].items()
        }
    )


def mutation_evidence(created, mutations, baseline, creation, native, comparisons, reference):
    identities = {str(p["id"]): p["user_id"] for p in native["person_ids"]}
    actual_native = interval_events(comparisons["history"]["native"])
    actual_rust = interval_events(comparisons["history"]["openmis"])
    result = {"created": {}, "mutations": {}, "denied": {}}
    kinds = {
        "space": "spaces",
        "project": "projects",
        "collection": "collections",
        "object": "objects",
        "dataset": "datasets",
    }
    for label, kind in kinds.items():
        receipt = created[label]
        identity = receipt["result"]["value"]["id"]
        record = comparisons[kind]["native"].get(identity)
        if record is None or record["created"]["actor"] != "fixture_admin":
            raise ValueError(f"Native Java did not observe the attributed creation: {label}")
        result["created"][label] = {
            "native_id": record["id"],
            "openmis_id": identity,
            "native_occurrences": sum(
                v["id"] == identity for v in comparisons[kind]["native"].values()
            ),
            "native_actor": record["created"]["actor"],
            "requested_actor": "fixture_admin",
            "receipt": receipt,
        }
    operations = dict(mutations)
    operations["create"] = {"receipt": created["object"], "before": baseline, "after": creation}
    for label, operation in operations.items():
        before, after = [json.loads(Path(operation[k]).read_text()) for k in ("before", "after")]
        if operation["receipt"]["state"] != "completed":
            if before != after:
                raise ValueError(f"Denied mutation changed native state: {label}")
            result["denied"][label] = {
                "accepted": False,
                "before": before,
                "after": after,
                "successful_history_entries_added": 0,
                "receipt": operation["receipt"],
            }
            continue
        delta = rust_events(after, identities) - rust_events(before, identities)
        if not delta or delta - actual_native or delta - actual_rust:
            raise ValueError(
                f"Native Java history does not preserve the complete mutation: {label}"
            )
        native_delta = [
            json.loads(value)
            for value in sorted(delta)
            for _ in range(min(actual_native[value], delta[value]))
        ]
        rust_delta = [
            json.loads(value)
            for value in sorted(delta)
            for _ in range(min(actual_rust[value], delta[value]))
        ]
        result["mutations"][label] = {
            "receipt_state": operation["receipt"]["state"],
            "native_history_delta": native_delta,
            "openmis_history_delta": rust_delta,
            "native_result": {"persisted_interval_boundaries": native_delta},
            "openmis_result": {"persisted_interval_boundaries": rust_delta},
            "acknowledgement": operation["receipt"],
            "unresolved_participants": reference.rows(
                "postgres",
                "SELECT gid FROM pg_prepared_xacts WHERE database IN ('openbis_prod','messages_prod','pathinfo_prod')",
            ),
        }
    result["generated_identifiers"] = {
        "source": "native-allocation",
        "native_observations": {
            label: row["native_id"] for label, row in result["created"].items()
        },
        "allocation_receipts": {
            label: receipt["allocated_ids"] for label, receipt in created.items()
        },
    }
    return result


def run(reference, settings, executable, profile, observation, evidence, read):
    cycles = Cycles(reference, settings, executable, profile, observation, evidence)
    capture(reference, evidence / "native-before", client_directory="client")
    baseline = read(evidence, "rust-before")
    writer = cycles.enter_rust()
    epoch = writer["epoch"]
    space = command(
        reference,
        writer,
        {
            "actor": "fixture_admin",
            "idempotency_key": f"cycle-{epoch}-create-space-000001",
            "operation": "create_entity",
            "target": "records:spaces",
            "payload": {"code": f"OM_T054_{epoch}"},
            "if_match": None,
        },
        evidence / "space-created.json",
    )
    if space["state"] != "completed":
        raise ValueError("The durable space creation did not complete")
    created = create_records(
        reference, writer, baseline, evidence / "created", space=space, cycle=epoch
    )
    read_snapshot(reference, writer, evidence / "rust-created.json")
    mutations = mutate_records(reference, writer, created, evidence / "mutations", cycle=epoch)
    cycles.enter_legacy(writer)
    # Native file downloads update DSS access timestamps. Measure preservation
    # before those oracle reads, then compare their actual returned file bytes.
    before_download = read(evidence, "rust-before-native-download")
    capture(reference, evidence / "native-after", client_directory="client")
    after = read(evidence, "rust-after")
    native = json.loads((evidence / "native-after/observation.json").read_text())
    comparisons = read_comparisons(native, after)
    write_json(evidence / "comparisons.json", comparisons)
    result = mutation_evidence(
        created,
        mutations,
        evidence / "rust-before.json",
        evidence / "rust-created.json",
        native,
        comparisons,
        reference,
    )
    untouched = {kind: {v["id"]: v for v in values} for kind, values in baseline["records"].items()}
    observed_untouched = {
        kind: {v["id"]: v for v in values if v["id"] in untouched[kind]}
        for kind, values in before_download["records"].items()
    }
    if untouched != observed_untouched:
        raise ValueError("A native mutation changed an unrelated original record")
    result.update(
        adapter_revision=after["adapter_revision"],
        comparisons=comparisons,
        before_untouched=untouched,
        after_untouched=observed_untouched,
        generations=cycles.transitions,
        controller_activation=False,
        scope="Durable record mutations after physical retirement; separate control databases use explicit fixture ownership setup.",
    )
    return result
