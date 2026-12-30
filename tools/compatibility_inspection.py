"""Collect native fixture identity independently before the Rust assessment."""

import json
from pathlib import Path

from native_assessment_profile import fingerprint, read_database
from native_fixture import digest


def inspect(
    reference,
    selected,
    bindings,
    read_settings,
    queries,
    libraries,
    *,
    java_runner=None,
    runtime_workers=None,
):
    databases = {}
    for label, binding in bindings.items():
        connection = binding["connection"]
        observed = read_database(
            reference,
            connection["database"],
            queries,
            role=connection["role"],
            socket=reference.mount + "/socket",
        )
        versions = observed["catalog"]["version_records"]
        revision = (
            max(v["db_version"] for v in versions)
            if versions
            and all(v["run_status"] == "SUCCESS" and not v["exception"] for v in versions)
            else "unverified"
        )
        databases[label] = {
            "configured_database": connection["database"],
            "observed_database": observed["database"],
            "configured_cluster": binding["system_identifier"],
            "observed_cluster": observed["cluster"],
            "postgresql_version": observed["version"],
            "revision": revision,
            "catalog": {key: fingerprint(key, rows) for key, rows in observed["catalog"].items()},
            "residual_materials": [],
            "required_behaviors": [],
            "registered_stores": {},
        }
    registered = reference.rows("openbis_prod", "SELECT code,uuid FROM data_stores ORDER BY code")
    databases["main"]["registered_stores"] = {s["code"]: s["uuid"] for s in registered}
    root = Path(read_settings["storage"]["committed_root"])
    identity = root.stat()
    if not root.is_absolute() or root.resolve() != root or not root.is_dir():
        raise ValueError("Committed root is missing or redirected")
    stores = []
    for record in registered:
        code = record["code"]
        configured = [v for v in read_settings["storage"]["stores"] if v["code"] == code]
        if not configured or len({v["uuid"] for v in configured}) != 1:
            raise ValueError("Datastore has no unambiguous explicit binding")
        shares = reference.rows(
            "openbis_prod",
            "SELECT DISTINCT e.share_id FROM external_data e JOIN data_all d ON d.id=e.id "
            "JOIN data_stores s ON s.id=d.dast_id WHERE s.code='" + code.replace("'", "''") + "'",
        )
        for binding in configured:
            path = root / binding["relative_prefix"]
            if (
                not path.resolve().is_relative_to(root)
                or path.resolve() != path
                or not path.is_dir()
            ):
                raise ValueError("Share root is missing or redirected")
        stores.append(
            {
                "code": code,
                "configured_uuid": configured[0]["uuid"],
                "observed_uuid": record["uuid"],
                "configured_shares": sorted(v["share"] for v in configured),
                "observed_shares": sorted(v["share_id"] for v in shares),
                "root_identity_verified": True,
                "layout_verified": True,
            }
        )
    after = root.stat()
    if (identity.st_dev, identity.st_ino) != (after.st_dev, after.st_ino):
        raise ValueError("Committed root changed during inspection")
    services = {}
    for family, config in {
        "as": "openBIS-server/jetty/etc/service.properties",
        "dss": "datastore_server/etc/service.properties",
        "afs": "afs-server/etc/afs_server.conf",
    }.items():
        services[family] = {
            "artifact_sha256": libraries["libraries"][family]["sha256"],
            "configuration_sha256": digest(reference.root / "installed/servers" / config),
        }
    java = reference.execute("as", ["java", "-version"]) if java_runner is None else java_runner()
    if (
        f"(build {reference.runtime['java']['tested_version'].removeprefix('Temurin ')})"
        not in java.stdout + java.stderr
    ):
        raise ValueError("Java runtime differs from its pinned identity")
    workers = runtime_workers or {
        family: f"{reference.prefix}-{family}" for family in ("db", "as", "dss", "afs")
    }
    for family, worker in workers.items():
        image = json.loads(
            reference.engine(["inspect", "--format", "{{json .Image}}", worker]).stdout
        )
        if (
            image.removeprefix("sha256:")
            != reference.runtime["postgresql" if family == "db" else "java"]["image_id"]
        ):
            raise ValueError("Runtime container differs from the pinned image")
    build = (
        (
            reference.root
            / "installed/servers/openBIS-server/jetty/webapps/openbis/WEB-INF/classes/BUILD-openbis.INFO"
        )
        .read_text()
        .strip()
    )
    return {
        # Replaced by the compiled revision in the Rust collector, never used to certify it.
        "adapter_revision": selected["adapter_revision"],
        "source": None,
        "artifacts": {
            "bundle_sha256": digest(reference.config["release_archive"]),
            "installer_sha256": reference.runtime["installer_jar"]["sha256"],
            "server_sha256": libraries["server_sha256"],
            "source_inventory_sha256": digest(reference.config["source_manifest"]),
        },
        "runtime": {
            "build": build,
            "java_version": reference.runtime["java"]["tested_version"],
            "postgresql_version": databases["main"]["postgresql_version"],
            "images": {
                k: reference.runtime[k]["image"].split("@sha256:", 1)[1]
                for k in ("java", "postgresql")
            },
        },
        "databases": databases,
        "stores": stores,
        "services": services,
        "required_behaviors": [],
    }
