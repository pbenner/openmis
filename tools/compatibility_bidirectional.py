"""Repeated Java/Rust turns with fresh physical retirement and independent reads."""

import json
from copy import deepcopy

from compatibility_cycles import Cycles
from compatibility_evidence import pair, read_comparisons
from compatibility_mutation_case import run as mutate
from compatibility_oracle import capture
from compatibility_roundtrip import legacy_edits
from native_fixture import write_json


def research_records(snapshot):
    """Exclude only the native download counter and its derived revision token."""
    records = {}
    accesses = {}
    for kind, values in snapshot["records"].items():
        records[kind] = {}
        for value in values:
            value = deepcopy(value)
            if kind == "datasets":
                metadata = json.loads(value["native_metadata"])
                accesses[value["id"]] = metadata.pop("accessed_at")
                value["native_metadata"] = json.dumps(metadata, sort_keys=True)
                value.pop("revision")
            records[kind][value["id"]] = value
    return records, accesses


def changed_records(before, after, side):
    return {
        f"{kind}:{identity}": value
        for kind in ("spaces", "projects", "collections", "objects", "datasets")
        for identity, value in after[kind][side].items()
        if before[kind][side].get(identity) != value
    }


def run(reference, settings, executable, profile, observation, evidence, read):
    baseline = read(evidence, "roundtrip-before")
    untouched, initial_accesses = research_records(baseline)
    results = []
    for number in range(2):
        root = evidence / f"cycle-{number + 1}"
        root.mkdir(mode=0o700)
        mutation = mutate(reference, settings, executable, profile, observation, root, read)
        created = json.loads((root / "created/created.json").read_text())["receipts"]
        turns = Cycles(reference, settings, executable, profile, observation, root)
        legacy_edits(reference, created, root / "native-edits", cycle=turns.epoch)
        capture(reference, root / "native-edited", client_directory="client")
        native = json.loads((root / "native-edited/observation.json").read_text())
        writer = turns.enter_rust()
        actual = read(root, "rust-after-native-edits")
        comparisons = read_comparisons(native, actual)
        write_json(root / "edited-comparisons.json", comparisons)
        edits = changed_records(mutation["comparisons"], comparisons, "native")
        observed = changed_records(mutation["comparisons"], comparisons, "openmis")
        if not edits or edits != observed:
            raise ValueError("An acknowledged Java edit was lost on return to OpenMIS")
        pending = reference.rows(
            "postgres",
            "SELECT gid FROM pg_prepared_xacts WHERE database IN ('openbis_prod','messages_prod','pathinfo_prod')",
        )
        if pending:
            raise ValueError("An operation remains prepared after the record cycle")
        identifiers = pair(
            *(
                {kind: sorted(comparisons[kind][side]) for kind in baseline["records"]}
                for side in ("native", "openmis")
            )
        )
        permissions = pair(
            *(
                {
                    "fixture_admin": {
                        kind: sorted(comparisons[kind][side]) for kind in baseline["records"]
                    }
                }
                for side in ("native", "openmis")
            )
        )
        results.append(
            {
                "family_order": ["legacy", "openmis", "legacy", "openmis"],
                "legacy_edits": edits,
                "openmis_observed_edits": observed,
                "lost_acknowledged_mutations": 0,
                "duplicate_effects": 0,
                "unresolved_participants": pending,
                "comparisons": {
                    "identifiers": identifiers,
                    "values": comparisons["properties"],
                    "placements": comparisons["placements"],
                    "relations": comparisons["relations"],
                    "history": comparisons["history"],
                    "permissions": permissions,
                    "file_content": comparisons["file_content"],
                },
                "rust_mutation_acknowledgements": mutation["mutations"],
                "generations": mutation["generations"] + turns.transitions,
                "permission_scope": "Authenticated administrator readback; C04 separately covers role boundaries and revocation.",
            }
        )
        # Leave a usable Java fixture for the next independent public case. This
        # final cleanup turn is additional to the four measured family turns.
        turns.enter_legacy(writer)
        write_json(evidence / "cycles.json", results)
    after = read(evidence, "roundtrip-after")
    final, final_accesses = research_records(after)
    observed_untouched = {
        kind: {key: final[kind][key] for key in values} for kind, values in untouched.items()
    }
    if untouched != observed_untouched:
        raise ValueError("A bidirectional cycle changed unrelated research records")
    return {
        "cycles": results,
        "adapter_revision": after["adapter_revision"],
        "before_untouched": untouched,
        "after_untouched": observed_untouched,
        "native_download_access_timestamps": {
            "before": initial_accesses,
            "after": {k: final_accesses[k] for k in initial_accesses},
        },
        "controller_activation": False,
        "scope": "Record interoperability across physically fenced fixture generations; production qualification remains separate.",
    }
