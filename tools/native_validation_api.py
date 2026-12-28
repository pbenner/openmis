"""Measure value acceptance through the pinned AS and its real database constraints.

Only newly created probe records are removed, through native deletion/confirmation.
All identifiers and intermediate states are retained if cleanup cannot finish.
"""

import argparse
import json
import secrets
from pathlib import Path

from native_fixture import Fixture, load_config, write_json
from native_oracle import NativeOracle, dto, type_id


def absolute(path):
    if not path.is_absolute():
        raise ValueError("Explicit absolute fixture inputs and evidence output required")
    return path.resolve()


def run(args):
    reference = Fixture(load_config(absolute(args.reference_config)))
    output = absolute(args.output)
    seed = json.loads(absolute(args.seed_profile).read_text())
    cases = json.loads(absolute(args.cases).read_text())
    if (
        not args.fixture_only
        or seed.get("release") != "7.0.0"
        or seed.get("profile") != "acceptance"
    ):
        raise ValueError("Only the isolated pinned acceptance fixture may be probed")
    if (
        output.exists()
        or output.is_relative_to(reference.root)
        or reference.root.is_relative_to(output)
    ):
        raise ValueError("Use a fresh nonoverlapping evidence root")
    if not isinstance(cases, list) or not 1 <= len(cases) <= 1024:
        raise ValueError("Invalid native validation cases")
    namespace = seed["namespace"]
    if any(case["datatype"] not in seed["values"] for case in cases):
        raise ValueError("Probe references a datatype outside the native seed")
    output.mkdir(mode=0o700)
    oracle = NativeOracle(reference, seed)
    oracle.token = reference.login()
    prefix = "OM_VALIDATION_" + secrets.token_hex(8).upper() + "_"
    observations = []
    before = reference.rows(
        "openbis_prod", "SELECT id,perm_id,code,modification_timestamp FROM samples_all ORDER BY id"
    )
    write_json(output / "before.json", before)
    try:
        for index, case in enumerate(cases):
            property_code = namespace + "_" + case["datatype"]
            value = (
                json.loads(case["value"])
                if case["datatype"].startswith("ARRAY_")
                else case["value"]
            )
            response = oracle.request(
                "createSamples",
                [
                    oracle.token,
                    [
                        dto(
                            "sample.create.SampleCreation",
                            code=prefix + str(index),
                            typeId=type_id(namespace + "_RECORD"),
                            spaceId=dto("space.id.SpacePermId", permId=namespace),
                            properties={property_code: value},
                        )
                    ],
                ],
                observe=True,
            )
            observed = {
                "id": case["id"],
                "datatype": case["datatype"],
                "input": case["value"],
                **response,
            }
            progress = output / f"case-{index:04d}.json"
            write_json(progress, reference.sanitize(observed))
            if response["accepted"]:
                identifiers = response["result"]
                if not isinstance(identifiers, list) or len(identifiers) != 1:
                    raise RuntimeError(
                        "Native creation returned an unexpected identifier inventory"
                    )
                identifier = identifiers[0]
                # Save the created identity before reads or cleanup. On failure it
                # remains reviewable, and a later run never guesses what to remove.
                record = oracle.fetch_samples(identifiers)[identifier["permId"]]
                observed["property_present"] = property_code in record["properties"]
                observed["normalized"] = record["properties"].get(property_code)
                observed["history"] = record.get("history")
                write_json(progress, reference.sanitize(observed))
                deletion = oracle.request(
                    "deleteSamples",
                    [
                        oracle.token,
                        identifiers,
                        dto(
                            "sample.delete.SampleDeletionOptions",
                            reason="OpenMIS isolated native validation probe",
                        ),
                    ],
                )
                observed["deletion"] = deletion
                write_json(progress, reference.sanitize(observed))
                oracle.request("confirmDeletions", [oracle.token, [deletion]])
                remaining = reference.rows(
                    "openbis_prod",
                    "SELECT count(*) AS n FROM samples_all WHERE perm_id="
                    + "'"
                    + identifier["permId"].replace("'", "''")
                    + "'",
                )
                if remaining != [{"n": 0}]:
                    raise RuntimeError("Native probe record cleanup did not finish")
                observed["probe_record_removed"] = True
                write_json(progress, reference.sanitize(observed))
            observations.append(observed)
            print(f"Measured native API case {case['id']}", flush=True)
        after = reference.rows(
            "openbis_prod",
            "SELECT id,perm_id,code,modification_timestamp FROM samples_all ORDER BY id",
        )
        write_json(output / "after.json", after)
        if before != after:
            raise RuntimeError("Existing native object inventory changed during probes")
        write_json(output / "observations.json", reference.sanitize(observations))
        write_json(
            output / "manifest.json",
            {
                "format": "openmis.native-api-validation/1",
                "cases": len(observations),
                "native_rejections": sum(row["accepted"] is False for row in observations),
                "existing_object_inventory_unchanged": True,
                "probe_records_removed": all(
                    not row["accepted"] or row["probe_record_removed"] for row in observations
                ),
                "native_audit_and_allocation_state_advanced": True,
                "compatibility_certified": False,
            },
        )
    finally:
        oracle.request("logout", [oracle.token])
    print(f"Native API validation evidence: {output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["reference-config", "seed-profile", "cases", "output"]:
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--fixture-only", action="store_true", required=True)
    args = parser.parse_args()
    try:
        run(args)
    except (OSError, ValueError, RuntimeError) as error:
        parser.exit(1, f"Native API validation failed: {error}\n")


if __name__ == "__main__":
    main()
