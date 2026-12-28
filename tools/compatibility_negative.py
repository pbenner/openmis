"""Measured assessment rejection cases, separate from positive qualification.

Faults in operator inputs are identified as such. Catalog faults are installed in
new disposable databases by the fixture operator, before the read-only window.
The original native databases and their running Java services are never changed.
"""

import hashlib
import uuid
from copy import deepcopy
from pathlib import Path
from urllib.parse import urlsplit, urlunsplit

from compatibility_fixture import private
from compatibility_preservation import database_snapshot
from native_assessment_profile import fingerprint, read_database
from native_fixture import digest, write_json

CASES = {
    "release-artifact",
    "runtime",
    "schema-version",
    "extra-native-object",
    "storage-identity",
    "known-source-contradiction",
    "unimplemented-behavior",
    "residual-materials",
}


def different_digest(value):
    return ("1" if value[0] == "0" else "0") + value[1:]


def clone_main(reference, bindings, root, fault):
    """Retain an independently inspectable SQL fixture; never qualify a dump/reload."""
    database = "negative_" + uuid.uuid4().hex
    original = bindings["main"]["connection"]
    dump = reference.execute(
        "db",
        [
            "pg_dump",
            "--no-owner",
            "--no-privileges",
            "-h",
            reference.mount + "/socket",
            "-U",
            "fixture_operator",
            "-d",
            original["database"],
        ],
    ).stdout
    if len(dump.encode()) > 67_108_864:
        raise ValueError("Negative catalog fixture exceeds its preparation budget")
    reference.operator("postgres", f"CREATE DATABASE {database} OWNER fixture_owner")
    reference.operator(database, "SET ROLE fixture_owner;\n" + dump)
    changes = {
        "schema-version": "UPDATE database_version_logs SET db_version='999' WHERE db_version='213'",
        "extra-native-object": "CREATE TABLE openmis_negative_probe (value text)",
        "residual-materials": "CREATE TABLE materials (id bigint PRIMARY KEY); INSERT INTO materials VALUES (1)",
    }
    reference.operator(database, "SET ROLE fixture_owner; " + changes[fault])
    # Keep the same limited reader used for the real installation. It has no
    # native DML or DDL rights; all test preparation precedes the measured window.
    role = original["role"]
    if role != "fixture_reader":
        raise ValueError("Negative catalog fixtures require the limited fixture reader")
    reference.operator(
        database,
        f"REVOKE CONNECT ON DATABASE {database} FROM PUBLIC; "
        f"GRANT CONNECT ON DATABASE {database} TO {role}; "
        f"GRANT USAGE ON SCHEMA public TO {role}; "
        f"GRANT SELECT ON ALL TABLES IN SCHEMA public TO {role}; "
        f"GRANT SELECT ON ALL SEQUENCES IN SCHEMA public TO {role}; "
        f"GRANT EXECUTE ON FUNCTION pg_control_system() TO {role}",
    )
    url = urlsplit(Path(original["url_file"]).read_text().strip())
    endpoint = root / "negative-reader.url"
    private(endpoint, urlunsplit(url._replace(path="/" + database)) + "\n")
    copied = deepcopy(bindings)
    copied["main"]["connection"].update(url_file=str(endpoint), database=database)
    receipt = {
        "kind": "operator-prepared-negative-database",
        "source_database": original["database"],
        "database": database,
        "dump_sha256": hashlib.sha256(dump.encode()).hexdigest(),
        "fault_sql": changes[fault],
        "positive_qualification": False,
    }
    write_json(root / "preparation.json", receipt)
    return copied, receipt


def inputs(case, selected, observed):
    """Inject only explicit operator-input faults, retaining the actual observation."""
    profile, observation = deepcopy(selected), deepcopy(observed)
    fault = {"kind": "operator-input-fault", "category": case}
    if case == "release-artifact":
        profile["artifacts"]["server_sha256"] = different_digest(
            profile["artifacts"]["server_sha256"]
        )
        fault["field"] = "profile.artifacts.server_sha256"
    elif case == "runtime":
        profile["runtime"]["java_version"] += "-unqualified"
        fault["field"] = "profile.runtime.java_version"
    elif case == "storage-identity":
        observation["stores"][0]["configured_uuid"] += "-wrong-binding"
        fault["field"] = "observation.stores[0].configured_uuid"
    elif case == "known-source-contradiction":
        # Deliberately contradictory input tests the provenance gate. This is
        # never presented as a discovered source association for the real tarball.
        observation["source"] = {
            "commit": "0" * 40,
            "bundle_sha256": different_digest(observation["artifacts"]["bundle_sha256"]),
            "evidence_sha256": hashlib.sha256(b"explicit negative provenance input").hexdigest(),
        }
        fault["field"] = "observation.source"
    elif case == "unimplemented-behavior":
        # Every native data_types row is discovered by the production collector.
        # Remove one verified behavior from this test's selected profile only.
        behavior = "datatype:VARCHAR"
        if behavior not in profile["supported_behaviors"]:
            raise ValueError("Expected native datatype coverage is absent")
        profile["supported_behaviors"].remove(behavior)
        fault.update(field="profile.supported_behaviors", omitted_behavior=behavior)
    elif case in ("schema-version", "extra-native-object", "residual-materials"):
        fault = {"kind": "operator-prepared-negative-database", "category": case}
    else:
        raise ValueError("Unknown negative assessment case")
    return profile, observation, fault


def run(case, reference, selected, observed, bindings, read_settings, queries, evidence, execute):
    if case not in CASES:
        raise ValueError("Unknown negative assessment case")
    binding, preparation = bindings, None
    if case in ("schema-version", "extra-native-object", "residual-materials"):
        binding, preparation = clone_main(reference, bindings, evidence, case)
    profile, observation, fault = inputs(case, selected, observed)
    write_json(evidence / "negative-profile.json", profile)
    write_json(evidence / "negative-input.json", observation)
    write_json(evidence / "fault.json", fault)

    def native_state():
        value = database_snapshot(
            reference,
            binding["main"]["connection"]["database"],
            role=binding["main"]["connection"]["role"],
            socket=reference.mount + "/socket",
        )
        catalog = read_database(
            reference,
            binding["main"]["connection"]["database"],
            queries,
            role=binding["main"]["connection"]["role"],
            socket=reference.mount + "/socket",
        )["catalog"]
        value["schema"] = {key: fingerprint(key, rows) for key, rows in catalog.items()}
        return value

    before = native_state()
    settings = dict(
        read_settings,
        assessment={
            "profile": str(evidence / "negative-profile.json"),
            "observation": str(evidence / "negative-input.json"),
            "databases": binding,
        },
    )
    measured = execute(settings, evidence, "negative-assessment", "assess")
    after = native_state()
    write_json(evidence / "negative-preservation.json", {"before": before, "after": after})
    assessment = measured["assessment"]
    blockers = [v for v in assessment["issues"] if v["kind"] == "mismatch"]
    if (
        before != after
        or assessment["state"] != "incompatible"
        or assessment["certified_capabilities"]
        or not any(v["category"] == case and v["remediation"] for v in blockers)
    ):
        raise ValueError("The negative assessment did not reject and preserve its input")
    return {
        "assessment": dict(assessment, status="unsupported", blockers=blockers),
        "adapter_revision": measured["observation"]["adapter_revision"],
        "admission": "blocked",
        "native_write_attempts": 0,
        "execution": "production read-only CatalogReader and Assessment::evaluate",
        "fault_injection": fault,
        "preparation": preparation,
        "negative_database_preserved": True,
        "measured_assessment_sha256": digest(evidence / "negative-assessment.json"),
    }
