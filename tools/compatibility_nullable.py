"""Measure all nullable native array kinds before and after a Java update."""

import json

from compatibility_evidence import read_comparisons
from compatibility_oracle import capture
from native_fixture import digest, write_json
from native_null_history_probe import run as native_probe


def run(reference, placement, output, read):
    if not isinstance(placement, dict) or set(placement) != {"space", "project", "collection"}:
        raise ValueError("Nullable array probes require an explicit disposable placement")
    if any(not isinstance(value, str) or not value for value in placement.values()):
        raise ValueError("Invalid nullable array probe placement")
    if reference.rows(
        "postgres",
        "SELECT rolname FROM pg_roles WHERE rolcanlogin AND rolname ~ '^fixture_openmis_[0-9]+$'",
    ):
        raise ValueError("OpenMIS writer credentials must be fenced before native array probes")
    results = {}
    for datatype in ("ARRAY_STRING", "ARRAY_INTEGER", "ARRAY_REAL", "ARRAY_TIMESTAMP"):
        root = output / datatype.lower()
        root.mkdir(mode=0o700)

        def observe(identity, phase, root=root, datatype=datatype):
            observed = root / phase
            observed.mkdir(mode=0o700)
            capture(reference, observed / "native", client_directory="client")
            adapter = read(observed, "rust")
            native = json.loads((observed / "native/observation.json").read_text())
            comparisons = read_comparisons(native, adapter)
            write_json(observed / "comparisons.json", comparisons)
            history = comparisons["history"]
            record = comparisons["objects"]
            return {
                "record_id": identity,
                "datatype": datatype,
                "adapter_revision": adapter["adapter_revision"],
                "native": {
                    "record": record["native"][identity],
                    "history": history["native"]["objects:" + identity],
                },
                "openmis": {
                    "record": record["openmis"][identity],
                    "history": history["openmis"]["objects:" + identity],
                },
                "native_sha256": digest(observed / "native/observation.json"),
                "openmis_sha256": digest(observed / "rust.json"),
            }

        results[datatype] = native_probe(
            reference,
            root / "probe",
            **placement,
            datatype=datatype,
            expect_failure=False,
            observe=observe,
        )
        write_json(output / "nullable-arrays.json", results)
        if not results[datatype]["probe_record_removed"]:
            raise ValueError("Native array probe cleanup was not confirmed")
    return results
