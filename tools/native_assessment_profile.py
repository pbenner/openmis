"""Freeze a candidate assessment profile from the explicit private native fixture."""

import argparse
import hashlib
import json
import re
import stat
from pathlib import Path

from native_fixture import Fixture, digest, load_config, safe_relative, write_json
from native_validation_api import absolute


def canonical(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))


def fingerprint(category, rows):
    normalized = []
    for source in rows:
        row = dict(source)
        if category == "sequences":
            row.pop("last_value", None)
            row.pop("sequenceowner", None)
        if category == "columns":
            row = {k: v for k, v in row.items() if not k.endswith("_catalog")}
        if category == "triggers" and row.get("internal") is True:
            matched = re.fullmatch(r"RI_ConstraintTrigger_([ac])_[0-9]+", row["name"])
            if matched:
                generated = f"RI_ConstraintTrigger_{matched[1]}_<generated>"
                prefix = f'CREATE CONSTRAINT TRIGGER "{row["name"]}" '
                if not row["definition"].startswith(prefix):
                    raise ValueError("Unexpected internal trigger definition")
                row["definition"] = (
                    f'CREATE CONSTRAINT TRIGGER "{generated}" ' + row["definition"][len(prefix) :]
                )
                row["name"] = generated
        if category == "version_records" and "module_code" in row:
            row = {
                "db_version": row["db_version"],
                "module_name": row["module_name"],
                "run_status": row["run_status"],
                "module_sha256": hashlib.sha256(bytes.fromhex(row["module_code"][2:])).hexdigest(),
                "exception": row["run_exception"] is not None,
            }
        normalized.append(canonical(row))
    data = "[" + ",".join(sorted(normalized)) + "]"
    return {"rows": len(rows), "sha256": hashlib.sha256(data.encode()).hexdigest()}


def read_database(reference, database, queries, *, role="fixture_owner", socket="/tmp"):
    pieces = []
    for key, query in queries.items():
        if not key.replace("_", "").isalnum():
            raise ValueError("Invalid catalog category")
        pieces.append(
            f"'{key}',(SELECT coalesce(jsonb_agg(to_jsonb(c)),'[]') FROM ({query} LIMIT 4097) c)"
        )
    # PostgreSQL limits each function call to 100 arguments (50 key/value pairs).
    # Keep one repeatable-read statement even when preservation inventories cover
    # more tables than the smaller schema-category collector.
    payload = (
        " || ".join(
            "jsonb_build_object(" + ",".join(pieces[start : start + 50]) + ")"
            for start in range(0, len(pieces), 50)
        )
        or "'{}'::jsonb"
    )
    sql = (
        "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY; "
        "SET LOCAL search_path TO pg_catalog,public; SET LOCAL statement_timeout='30s'; "
        "SELECT jsonb_build_object('database',current_database(),"
        "'cluster',(SELECT system_identifier::text FROM pg_control_system()),"
        "'version',current_setting('server_version'),'catalog'," + payload + "); COMMIT;"
    )
    result = reference.execute(
        "db",
        [
            "psql",
            "-X",
            "-At",
            "-v",
            "ON_ERROR_STOP=1",
            "-h",
            socket,
            "-U",
            role,
            "-d",
            database,
            "-c",
            sql,
        ],
    )
    if len(result.stdout.encode()) > 67_108_864:
        raise ValueError("Catalog byte budget exceeded")
    rows = [json.loads(line) for line in result.stdout.splitlines() if line.startswith("{")]
    if len(rows) != 1 or any(len(v) > 4096 for v in rows[0]["catalog"].values()):
        raise ValueError("Catalog row budget exceeded")
    return rows[0]


def service(reference, inventory, relative, configuration, pack_relative=None):
    path = reference.root / "installed" / relative
    found = [e for e in inventory if e["target"] == "$INSTALL_PATH/" + (pack_relative or relative)]
    actual = digest(path)
    if not found or any(e["sha256"] != actual for e in found):
        raise ValueError("Installed service differs from the verified release pack")
    return {
        "artifact_sha256": actual,
        "configuration_sha256": digest(reference.root / "installed" / configuration),
    }


def run(args):
    reference = Fixture(load_config(absolute(args.reference_config)))
    output = absolute(args.output)
    inputs = {
        k: absolute(getattr(args, k))
        for k in (
            "schema",
            "storage",
            "storage_observations",
            "queries",
            "adapter_root",
            "workspace_manifest",
            "dependency_lock",
        )
    }
    if (
        output.exists()
        or output.is_relative_to(reference.root)
        or reference.root.is_relative_to(output)
        or any(output.is_relative_to(p) or p.is_relative_to(output) for p in inputs.values())
    ):
        raise ValueError("A fresh nonoverlapping output root is required")
    output.mkdir(mode=0o700)
    source = Path(__file__)
    (output / source.name).write_bytes(source.read_bytes())
    (output / "catalog_queries.json").write_bytes(inputs["queries"].read_bytes())
    manifest = {
        "format": "openmis.assessment-fixture/1",
        "complete": False,
        "compatibility_certified": False,
        "source_sha256": digest(source),
        "inputs": {
            k: {"path": str(p), "sha256": digest(p)} for k, p in inputs.items() if p.is_file()
        },
    }
    write_json(output / "manifest.json", manifest)
    reference.verify_inputs()
    queries = json.loads(inputs["queries"].read_text())
    frozen = json.loads(inputs["schema"].read_text())["databases"]
    observed = {}
    raw = {}
    databases = {}
    for label, database in (
        ("main", "openbis_prod"),
        ("messages", "messages_prod"),
        ("pathinfo", "pathinfo_prod"),
    ):
        actual = read_database(reference, database, queries)
        fingerprints = {key: fingerprint(key, rows) for key, rows in actual["catalog"].items()}
        for key, rows in frozen[database].items():
            current = actual["catalog"][key]
            if key == "triggers":
                current = [
                    {k: v for k, v in row.items() if k not in ("internal", "constraint_name")}
                    for row in current
                ]
            if fingerprint(key, rows) != fingerprint(key, current):
                raise ValueError(f"Native frozen schema changed: {label}/{key}")
        versions = actual["catalog"]["version_records"]
        if not versions or any(r["run_status"] != "SUCCESS" or r["exception"] for r in versions):
            raise ValueError("Native migration evidence is incomplete")
        revision = max(r["db_version"] for r in versions)
        if any("material" in r["name"] for r in actual["catalog"]["relations"]):
            raise ValueError("Unexpected material state in the reference fixture")
        observed[label] = {
            "configured_database": database,
            "observed_database": actual["database"],
            "configured_cluster": actual["cluster"],
            "observed_cluster": actual["cluster"],
            "postgresql_version": actual["version"],
            "revision": revision,
            "catalog": fingerprints,
            "residual_materials": [],
        }
        databases[label] = {"revision": revision, "catalog": fingerprints}
        raw[label] = actual
    inventory = json.loads(reference.config["pack_inventory"].read_text())
    services = {
        "as": service(
            reference,
            inventory,
            "servers/openBIS-server/jetty/webapps/openbis/WEB-INF/lib/server-application-server-7.0.0+1782999440.jar",
            "servers/openBIS-server/jetty/etc/service.properties",
            "servers/datastore_server/lib/server-application-server-7.0.0+1782999440.jar",
        ),
        "dss": service(
            reference,
            inventory,
            "servers/datastore_server/lib/server-original-data-store-7.0.0+1782999440.jar",
            "servers/datastore_server/etc/service.properties",
        ),
        "afs": service(
            reference,
            inventory,
            "servers/afs-server/lib/server-data-store.jar",
            "servers/afs-server/etc/afs_server.conf",
        ),
    }
    java = reference.execute("as", ["java", "-version"])
    java_text = java.stdout + java.stderr
    expected_java = reference.runtime["java"]["tested_version"].removeprefix("Temurin ")
    if f"(build {expected_java})" not in java_text or "Temurin" not in java_text:
        raise ValueError("Native Java runtime differs from the pinned probe")
    (output / "java-version.txt").write_text(java_text)
    for family in ("db", "as", "dss", "afs"):
        actual = json.loads(
            reference.engine(
                ["inspect", "--format", "{{json .Image}}", f"{reference.prefix}-{family}"]
            ).stdout
        )
        expected = reference.runtime["postgresql" if family == "db" else "java"]["image_id"]
        if actual.removeprefix("sha256:") != expected:
            raise ValueError("Native container image differs from the pinned runtime")
    build = (
        (
            reference.root
            / "installed/servers/openBIS-server/jetty/webapps/openbis/WEB-INF/classes/BUILD-openbis.INFO"
        )
        .read_text()
        .strip()
    )
    if build != reference.runtime["observed_build"]:
        raise ValueError("Native build identity differs")
    runtime = {
        "build": build,
        "java_version": reference.runtime["java"]["tested_version"],
        "postgresql_version": observed["main"]["postgresql_version"],
        "images": {
            k: reference.runtime[k]["image"].split("@sha256:", 1)[1] for k in ("java", "postgresql")
        },
    }
    artifacts = {
        "bundle_sha256": reference.runtime["release_bundle_sha256"],
        "installer_sha256": reference.runtime["installer_jar"]["sha256"],
        "server_sha256": reference.runtime["server_jar"]["sha256"],
        "source_inventory_sha256": digest(reference.config["source_manifest"]),
    }
    expected_storage = json.loads(inputs["storage_observations"].read_text())
    stores = reference.rows("openbis_prod", "SELECT code,uuid FROM data_stores ORDER BY code")
    for label, database in observed.items():
        database["registered_stores"] = (
            {s["code"]: s["uuid"] for s in stores} if label == "main" else {}
        )
    expected_stores = {s["code"]: s["uuid"] for s in expected_storage["stores"]}
    root = reference.root / "content/store"
    before = root.stat()
    if root.is_symlink() or not stat.S_ISDIR(before.st_mode):
        raise ValueError("Committed root is not the configured directory")
    for item in json.loads(inputs["storage"].read_text())["entries"]:
        if item["kind"] == "file" and item["path"].startswith("content/store/"):
            path = reference.root / safe_relative(item["path"])
            if path.is_symlink() or path.stat().st_nlink != 1 or digest(path) != item["sha256"]:
                raise ValueError("Committed bytes differ from the frozen native oracle")
    after = root.stat()
    if (before.st_dev, before.st_ino) != (after.st_dev, after.st_ino):
        raise ValueError("Committed root identity changed during inspection")
    store_evidence = []
    for s in stores:
        shares = reference.rows(
            "openbis_prod",
            "SELECT DISTINCT e.share_id FROM external_data e JOIN data_all d ON d.id=e.id JOIN data_stores s ON s.id=d.dast_id WHERE s.code='"
            + s["code"].replace("'", "''")
            + "' ORDER BY e.share_id",
        )
        configured = sorted(
            {p["share_id"] for p in expected_storage["physical"] if p["store"] == s["code"]}
        )
        if s["code"] not in expected_stores or any(
            not (root / safe_relative(v)).is_dir() for v in configured
        ):
            raise ValueError("Unverified datastore/share binding")
        store_evidence.append(
            {
                "code": s["code"],
                "configured_uuid": expected_stores[s["code"]],
                "observed_uuid": s["uuid"],
                "configured_shares": configured,
                "observed_shares": [r["share_id"] for r in shares],
                "root_identity_verified": True,
                "layout_verified": True,
            }
        )
    behavior = [
        "native.authorization.v213",
        "native.history.rules53",
        "native.codegen.continuous-prefix",
        "native.storage.dss-afs",
        "native.values.16",
    ]
    scripts = reference.rows("openbis_prod", "SELECT id FROM scripts LIMIT 1")
    if scripts:
        raise ValueError("Reference fixture has unqualified script behavior")
    datatypes = reference.rows("openbis_prod", "SELECT code FROM data_types ORDER BY code")
    expected_types = {
        "VARCHAR",
        "MULTILINE_VARCHAR",
        "INTEGER",
        "REAL",
        "BOOLEAN",
        "TIMESTAMP",
        "CONTROLLEDVOCABULARY",
        "HYPERLINK",
        "XML",
        "SAMPLE",
        "DATE",
        "JSON",
        "ARRAY_INTEGER",
        "ARRAY_REAL",
        "ARRAY_STRING",
        "ARRAY_TIMESTAMP",
    }
    if {r["code"] for r in datatypes} != expected_types:
        raise ValueError("Reference has an unqualified datatype")
    unsupported = reference.rows(
        "openbis_prod",
        "SELECT EXISTS(SELECT 1 FROM property_types WHERE schema IS NOT NULL OR transformation IS NOT NULL OR (is_multi_value AND daty_id NOT IN (SELECT id FROM data_types WHERE code IN ('SAMPLE','CONTROLLEDVOCABULARY')))) OR EXISTS(SELECT 1 FROM sample_types WHERE inherit_properties OR (is_auto_generated_code AND generated_code_prefix !~ '^[A-Z0-9]{1,80}$')) AS present",
    )
    if unsupported != [{"present": False}]:
        raise ValueError("Reference has unqualified property or generation behavior")
    for table in (
        "sample_type_property_types",
        "experiment_type_property_types",
        "data_set_type_property_types",
    ):
        if reference.rows(
            "openbis_prod",
            f"SELECT EXISTS(SELECT 1 FROM {table} WHERE pattern IS NOT NULL OR pattern_type IS NOT NULL OR pattern_regex IS NOT NULL) AS present",
        ) != [{"present": False}]:
            raise ValueError("Reference has an unqualified assignment pattern")
    properties = reference.root / "installed/servers/openBIS-server/jetty/etc/service.properties"
    settings = dict(
        line.split("=", 1)
        for line in properties.read_text().splitlines()
        if "=" in line and not line.lstrip().startswith("#")
    )
    settings = {k.strip(): v.strip() for k, v in settings.items()}
    if (
        settings.get("create-continuous-sample-codes") != "true"
        or settings.get("authorization-component-factory") != "active-authorization"
    ):
        raise ValueError("Reference has unqualified generation or authorization configuration")
    native_behaviors = sorted(
        {"datatype:" + r["code"] for r in datatypes} | {"native.codegen.continuous-prefix"}
    )
    for label, database in observed.items():
        database["required_behaviors"] = native_behaviors if label == "main" else []
    behavior = sorted(set(behavior) | set(native_behaviors))
    adapter_files = {
        str(p.relative_to(inputs["adapter_root"])): digest(p)
        for p in sorted(inputs["adapter_root"].rglob("*"))
        if p.is_file()
    }
    adapter_files["workspace-manifest"] = digest(inputs["workspace_manifest"])
    adapter_files["dependency-lock"] = digest(inputs["dependency_lock"])
    adapter_revision = hashlib.sha256(canonical(adapter_files).encode()).hexdigest()
    schema_revision = hashlib.sha256(canonical(databases).encode()).hexdigest()
    profile = {
        "format": "openmis.compatibility-profile/1",
        "id": "openbis-7.0.0-pg18.7-candidate",
        "release": "7.0.0",
        "adapter_revision": adapter_revision,
        "schema_revision": schema_revision,
        "artifacts": artifacts,
        "runtime": runtime,
        "source": None,
        "databases": databases,
        "required_services": {k: v["artifact_sha256"] for k, v in services.items()},
        "supported_behaviors": behavior,
        "required_acceptance": [f"C{i:02}" for i in range(1, 17)],
        "acceptance": {},
        "certified_capabilities": ["native.core"],
    }
    observation = {
        "adapter_revision": adapter_revision,
        "artifacts": artifacts,
        "runtime": runtime,
        "source": None,
        "databases": observed,
        "stores": store_evidence,
        "services": services,
        "required_behaviors": behavior,
    }
    for name, value in (
        ("compatibility-profile.json", profile),
        ("assessment-observation.json", observation),
        ("catalog.json", raw),
        ("adapter-files.json", adapter_files),
    ):
        write_json(output / name, value)
    manifest.update(
        complete=True,
        artifacts={
            name: digest(output / name)
            for name in (
                "compatibility-profile.json",
                "assessment-observation.json",
                "catalog.json",
                "adapter-files.json",
                "java-version.txt",
            )
        },
    )
    write_json(output / "manifest.json", manifest)
    print(f"Candidate assessment evidence saved: {output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in (
        "reference-config",
        "schema",
        "storage",
        "storage-observations",
        "queries",
        "adapter-root",
        "workspace-manifest",
        "dependency-lock",
        "output",
    ):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--fixture-only", action="store_true", required=True)
    run(parser.parse_args())


if __name__ == "__main__":
    main()
