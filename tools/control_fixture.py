"""Prepare/test a separate control PostgreSQL container beside the native fixture.

All persistent roots are explicit. This fixture uses the reference runner's private
network and namespace mode; it is not production ownership/fencing acceptance.
"""

import argparse
import json
import re
import secrets
import shlex
import subprocess
import time
from pathlib import Path

from native_fixture import Fixture, create_output, load_config, write_json

SCHEMA_QUERY = "SELECT n.nspname AS schema,c.relname AS name,c.relkind::text AS kind FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='public' ORDER BY c.relname"

# Package, target, evidence filename, status key, log key. Keep suite registration
# in one place so a new adapter test cannot pass and then lose its evidence.
SUITES = {
    "access-mutations": (
        "openmis-coordination",
        "native_access",
        "native-access-mutations-test-output.log",
        "native_access_mutation_tests",
        "native_access_mutation_test_log",
    ),
    "search-projection": (
        "openmis-coordination",
        "search_projection",
        "search-projection-test-output.log",
        "search_projection_tests",
        "search_projection_test_log",
    ),
    "process-submissions": (
        "openmis-server",
        "process_submissions",
        "process-submissions-test-output.log",
        "process_submission_tests",
        "process_submission_test_log",
    ),
    "model-previews": (
        "openmis-server",
        "model_previews",
        "model-previews-test-output.log",
        "model_preview_tests",
        "model_preview_test_log",
    ),
    "proposals": (
        "openmis-server",
        "proposals",
        "proposals-test-output.log",
        "proposal_tests",
        "proposal_test_log",
    ),
    "processes": (
        "openmis-server",
        "processes",
        "processes-test-output.log",
        "process_tests",
        "process_test_log",
    ),
    "catalog": (
        "openmis-coordination",
        "catalog",
        "catalog-test-output.log",
        "catalog_tests",
        "catalog_test_log",
    ),
    "native-dispatch": (
        "openmis-server",
        "native-dispatch",
        "native-dispatch-test-output.log",
        "native_dispatch_tests",
        "native_dispatch_test_log",
    ),
    "jobs": (
        "openmis-coordination",
        "jobs",
        "jobs-test-output.log",
        "jobs_tests",
        "jobs_test_log",
    ),
    "cursors": (
        "openmis-coordination",
        "cursors",
        "cursors-test-output.log",
        "cursors_tests",
        "cursors_test_log",
    ),
    "handover": (
        "openmis-coordination",
        "handover",
        "handover-test-output.log",
        "handover_tests",
        "handover_test_log",
    ),
    "assessment-catalog": (
        "openmis-compatibility",
        "assessment-catalog",
        "assessment-catalog-test-output.log",
        "assessment_catalog_tests",
        "assessment_catalog_test_log",
    ),
    "control": ("openmis-coordination", "control", "test-output.log", "control_tests", "test_log"),
    "native-access": (
        "openmis-compatibility",
        "access",
        "access-test-output.log",
        "native_access_tests",
        "native_access_test_log",
    ),
    "organization": (
        "openmis-compatibility",
        "organization",
        "organization-test-output.log",
        "organization_tests",
        "organization_test_log",
    ),
    "research": (
        "openmis-compatibility",
        "research",
        "research-test-output.log",
        "research_tests",
        "research_test_log",
    ),
    "datasets": (
        "openmis-compatibility",
        "datasets",
        "datasets-test-output.log",
        "datasets_tests",
        "datasets_test_log",
    ),
    "definitions": (
        "openmis-compatibility",
        "definitions",
        "definitions-test-output.log",
        "definitions_tests",
        "definitions_test_log",
    ),
    "behaviors": (
        "openmis-compatibility",
        "behaviors",
        "behaviors-test-output.log",
        "behaviors_tests",
        "behaviors_test_log",
    ),
    "records": (
        "openmis-compatibility",
        "records",
        "records-test-output.log",
        "records_tests",
        "records_test_log",
    ),
    "native-files": (
        "openmis-coordination",
        "native_files",
        "native-files-test-output.log",
        "native_file_tests",
        "native_file_test_log",
    ),
    "storage-catalog": (
        "openmis-compatibility",
        "storage-catalog",
        "storage-catalog-test-output.log",
        "storage_catalog_tests",
        "storage_catalog_test_log",
    ),
    "history": (
        "openmis-compatibility",
        "history",
        "history-test-output.log",
        "history_tests",
        "history_test_log",
    ),
    "relations": (
        "openmis-compatibility",
        "relations",
        "relations-test-output.log",
        "relations_tests",
        "relations_test_log",
    ),
    "canonical-reads": (
        "openmis-coordination",
        "canonical_reads",
        "canonical-reads-test-output.log",
        "canonical_read_tests",
        "canonical_read_test_log",
    ),
    "identifiers": (
        "openmis-compatibility",
        "identifiers",
        "identifiers-test-output.log",
        "identifier_tests",
        "identifier_test_log",
    ),
    "native-organization": (
        "openmis-coordination",
        "native_organization",
        "native-organization-test-output.log",
        "native_organization_tests",
        "native_organization_test_log",
    ),
    "property-storage": (
        "openmis-compatibility",
        "property-storage",
        "property-storage-test-output.log",
        "property_storage_tests",
        "property_storage_test_log",
    ),
    "lifecycle-values": (
        "openmis-compatibility",
        "lifecycle-values",
        "lifecycle-values-test-output.log",
        "lifecycle_values_tests",
        "lifecycle_values_test_log",
    ),
    "lifecycle-storage": (
        "openmis-compatibility",
        "lifecycle-storage",
        "lifecycle-storage-test-output.log",
        "lifecycle_storage_tests",
        "lifecycle_storage_test_log",
    ),
    "fixture-abort": (
        "openmis-coordination",
        "fixture_abort",
        "fixture-abort-test-output.log",
        "fixture_abort_tests",
        "fixture_abort_test_log",
    ),
    "coordinator": (
        "openmis-coordination",
        "coordinator",
        "coordinator-test-output.log",
        "coordinator_tests",
        "coordinator_test_log",
    ),
    "sessions": (
        "openmis-coordination",
        "sessions",
        "session-test-output.log",
        "session_tests",
        "session_test_log",
    ),
    "operations": (
        "openmis-coordination",
        "operations",
        "operation-test-output.log",
        "operation_tests",
        "operation_test_log",
    ),
    "participants": (
        "openmis-coordination",
        "participants",
        "participant-test-output.log",
        "participant_tests",
        "participant_test_log",
    ),
    "fencing": (
        "openmis-coordination",
        "fencing",
        "fencing-test-output.log",
        "fencing_tests",
        "fencing_test_log",
    ),
    "auth-http": (
        "openmis-server",
        "auth-http",
        "auth-http-test-output.log",
        "auth_http_tests",
        "auth_http_test_log",
    ),
    "providers": (
        "openmis-server",
        "providers",
        "provider-test-output.log",
        "provider_tests",
        "provider_test_log",
    ),
}


def absolute(path):
    if not path.is_absolute():
        raise ValueError("Fixture paths must be absolute")
    return path.resolve()


def control_fixture(reference, root, name, mount):
    if not re.fullmatch(r"[a-z][a-z0-9-]{0,40}", name):
        raise ValueError("Invalid control container prefix")
    if not re.fullmatch(r"/[a-zA-Z0-9_/-]+", mount) or ".." in mount.split("/") or mount == "/":
        raise ValueError("Invalid private native mount")
    config = dict(reference.config)
    config.update(output_root=root, container_name=name, native_mount=mount)
    return Fixture(config)


def database_command(mount, port, host_socket):
    data = shlex.quote(mount + "/data")
    password = shlex.quote(mount + "/private/admin-password")
    log = shlex.quote(mount + "/initdb.log")
    version = shlex.quote(mount + "/data/PG_VERSION")
    # Retained per-test databases outgrow small container /dev/shm mounts. This
    # fixture-only setting and restart guard never apply to the Java reference.
    command = (
        f"set -eu\nif [ ! -f {version} ]; then\n"
        f"initdb -D {data} --username=control_admin --pwfile={password} "
        f"--auth-local=trust --auth-host=scram-sha-256 >{log}\nfi\n"
        f"exec postgres -D {data} -p {port} -h 127.0.0.1 "
        "-c max_prepared_transactions=64 -c dynamic_shared_memory_type=mmap"
    )
    if host_socket:
        command += " -c " + shlex.quote("unix_socket_directories=" + mount + "/socket")
    return command


def prepare(reference, args, *, legacy_binding=None):
    root = absolute(args.output)
    report = absolute(args.manifest)
    for key in (
        "output_root",
        "pack_root",
        "release_archive",
        "source_manifest",
        "runtime_manifest",
        "pack_inventory",
    ):
        path = reference.config[key]
        if root.is_relative_to(path) or path.is_relative_to(root):
            raise ValueError(f"Control output overlaps reference {key}")
        if report.is_relative_to(path) or path.is_relative_to(report):
            raise ValueError("Control report would overwrite a reference input")
    if report.is_relative_to(root / "private") or report.is_relative_to(root / "data"):
        raise ValueError("Control report overlaps private credentials or PostgreSQL data")
    if report.exists():
        raise ValueError("Control manifest exists; preserve the previous fixture")
    if not 1024 <= args.port <= 65535 or args.port == 5432:
        raise ValueError("Select a distinct unprivileged PostgreSQL port in the private namespace")
    control = control_fixture(reference, root, args.name, args.mount)
    create_output(root)
    (root / "private").mkdir(mode=0o700)
    if args.host_socket:
        (root / "socket").mkdir(mode=0o700)
    passwords = {name: secrets.token_urlsafe(32) for name in ("admin", "migration", "runtime")}
    for name, value in passwords.items():
        control.write_private(name + "-password", value)
    control.secret_values.extend(passwords.values())
    mount = control.mount
    command = database_command(mount, args.port, args.host_socket)
    network = "container:" + reference.prefix + "-db"
    control.run_container("db", ["/bin/sh", "-c", command], network=network)
    for _ in range(60):
        ready = control.execute(
            "db",
            ["pg_isready", "-h", "127.0.0.1", "-p", str(args.port), "-U", "control_admin"],
            check=False,
        )
        if ready.returncode == 0:
            break
        time.sleep(0.5)
    else:
        raise RuntimeError("Control PostgreSQL did not become ready")
    sql = (
        f"CREATE ROLE fixture_migrator LOGIN PASSWORD '{passwords['migration']}';\n"
        f"CREATE ROLE fixture_runtime LOGIN PASSWORD '{passwords['runtime']}';\n"
        "CREATE DATABASE openmis_control OWNER fixture_migrator;\n"
        "CREATE DATABASE nonempty_rejection OWNER fixture_migrator;\n"
    )
    control.engine(
        [
            "exec",
            "--interactive",
            "--user",
            "999:999",
            control.prefix + "-db",
            "psql",
            "-X",
            *(["-h", f"{mount}/socket"] if args.host_socket else []),
            "-v",
            "ON_ERROR_STOP=1",
            "-p",
            str(args.port),
            "-U",
            "control_admin",
            "-d",
            "postgres",
        ],
        input_text=sql,
    )
    control.execute(
        "db",
        [
            "psql",
            "-X",
            *(["-h", f"{mount}/socket"] if args.host_socket else []),
            "-v",
            "ON_ERROR_STOP=1",
            "-p",
            str(args.port),
            "-U",
            "fixture_migrator",
            "-d",
            "nonempty_rejection",
            "-c",
            "CREATE TABLE public.dbversion (db_version text); INSERT INTO public.dbversion VALUES ('native-sentinel');",
        ],
    )
    write_configuration(reference, args, control, passwords, legacy_binding=legacy_binding)


def write_configuration(reference, args, control, passwords, *, legacy_binding=None):
    """Record explicit bindings after control PostgreSQL is initialized.

    Physical-cycle callers supply a restricted native role instead of assuming
    the original reference owner's credential exists in the copied fixture.
    """
    root = control.root
    report = absolute(args.manifest)
    mount = control.mount
    network = "container:" + reference.prefix + "-db"
    if report.exists():
        raise ValueError("Control manifest exists; preserve the previous fixture")
    if legacy_binding is None:
        legacy_binding = (
            "fixture_owner",
            (reference.root / "private/db-password").read_text().strip(),
        )
    legacy_role, legacy_password = legacy_binding
    if not re.fullmatch(r"[a-z_][a-z0-9_]{0,62}", legacy_role) or not re.fullmatch(
        r"[a-zA-Z0-9_-]+", legacy_password
    ):
        raise ValueError("Invalid fixture credential binding")
    control.secret_values.append(legacy_password)
    settings = {}
    from urllib.parse import urlencode

    for prefix, port, db, role, password in [
        (
            "CONTROL_MIGRATION_TEST",
            args.port,
            "openmis_control",
            "fixture_migrator",
            passwords["migration"],
        ),
        (
            "CONTROL_RUNTIME_TEST",
            args.port,
            "openmis_control",
            "fixture_runtime",
            passwords["runtime"],
        ),
        (
            "NONEMPTY_REJECTION_TEST",
            args.port,
            "nonempty_rejection",
            "fixture_migrator",
            passwords["migration"],
        ),
        (
            "LEGACY_REJECTION_TEST",
            5432,
            "openbis_prod",
            legacy_role,
            legacy_password,
        ),
    ]:
        query = {"sslmode": "disable"}
        if args.host_socket and prefix != "LEGACY_REJECTION_TEST":
            query.update(host=str(root / "socket"), port=str(port))
        settings["OPENMIS_" + prefix + "_URL"] = (
            f"postgresql://{role}:{password}@127.0.0.1:{port}/{db}?{urlencode(query)}"
        )
        settings["OPENMIS_" + prefix + "_DATABASE"] = db
        settings["OPENMIS_" + prefix + "_ROLE"] = role
    control.write_private(
        "test.env", "\n".join(f"{key}={value}" for key, value in settings.items()) + "\n"
    )
    report.parent.mkdir(parents=True, exist_ok=True)
    write_json(
        report,
        {
            "root": str(root),
            "container_name": control.prefix + "-db",
            "native_mount": mount,
            "network": network,
            "image": control.runtime["postgresql"]["image"],
            "port": args.port,
            "host_socket": str(root / "socket") if args.host_socket else None,
            "control_database": "openmis_control",
            "migration_role": "fixture_migrator",
            "runtime_role": "fixture_runtime",
            "legacy_schema_before": reference.rows("openbis_prod", SCHEMA_QUERY),
            "control_test_configuration": str(root / "private/test.env"),
            "compatibility_certified": False,
        },
    )
    print("Separate control fixture prepared; no host ports published.")


def test(reference, args):
    path = absolute(args.manifest)
    metadata = json.loads(path.read_text())
    control = control_fixture(
        reference,
        Path(metadata["root"]),
        metadata["container_name"].removesuffix("-db"),
        metadata["native_mount"],
    )
    if (
        metadata["network"] != "container:" + reference.prefix + "-db"
        or metadata["image"] != control.runtime["postgresql"]["image"]
    ):
        raise ValueError("Control fixture does not match the selected reference")
    root = absolute(args.workspace)
    package, target, evidence_name, status_key, log_key = SUITES[args.suite]
    if args.suite == "coordinator" and not args.storage_test_root:
        raise ValueError("Coordinator tests require an explicit fresh --storage-test-root")
    # Never leave an earlier passing status pointing at a newly failed log.
    metadata[status_key] = "running"
    metadata[log_key] = str(control.root / evidence_name)
    write_json(path, metadata)
    build = subprocess.run(
        [
            args.cargo,
            "test",
            "--locked",
            "-p",
            package,
            "--test",
            target,
            "--no-run",
            "--message-format=json",
        ],
        cwd=root,
        capture_output=True,
        text=True,
        check=False,
    )
    build_log = control.root / (args.suite + "-build.log")
    diagnostics = []
    for line in build.stdout.splitlines():
        item = json.loads(line)
        if item.get("reason") == "compiler-message":
            diagnostics.append(item.get("message", {}).get("rendered") or "")
    build_log.write_text(build.stderr + "\n" + "\n".join(diagnostics))
    if build.returncode:
        metadata[status_key] = "build_failed"
        write_json(path, metadata)
        raise RuntimeError(f"Test build failed; inspect {build_log}")
    binaries = []
    for line in build.stdout.splitlines():
        item = json.loads(line)
        if (
            item.get("reason") == "compiler-artifact"
            and item.get("target", {}).get("name") == target
            and item.get("executable")
        ):
            binaries.append(item["executable"])
    if len(binaries) != 1:
        raise RuntimeError("Control test executable was not uniquely identified")
    # The reference's Java image supplies the verified glibc runtime for the Rust binary.
    command = [
        "run",
        "--rm",
        "--cgroups",
        "disabled",
        "--network",
        metadata["network"],
        "--volume",
        binaries[0] + ":/control-test:ro",
        "--env-file",
        metadata["control_test_configuration"],
    ]
    if metadata.get("host_socket"):
        socket = absolute(Path(metadata["host_socket"]))
        command += ["--volume", f"{socket}:{socket}:ro"]
    if args.storage_test_root:
        storage_root = absolute(args.storage_test_root)
        for existing in (control.root, reference.root):
            if storage_root.is_relative_to(existing) or existing.is_relative_to(storage_root):
                raise ValueError("Storage test output must not overlap database fixture roots")
        create_output(storage_root)
        command += [
            "--volume",
            f"{storage_root}:{storage_root}:rw",
            "--env",
            f"OPENMIS_STORAGE_TEST_ROOT={storage_root}",
        ]
    for argument, variable in [
        ("oracle_evidence", "OPENMIS_NATIVE_OBSERVATIONS"),
        ("catalog_evidence", "OPENMIS_NATIVE_CATALOG"),
        ("validation_evidence", "OPENMIS_NATIVE_VALIDATION_OBSERVATIONS"),
    ]:
        supplied = getattr(args, argument, None)
        if supplied:
            evidence_input = absolute(supplied)
            if not evidence_input.is_file() or evidence_input.stat().st_size > 16_777_216:
                raise ValueError("Native evidence must be a bounded existing file")
            target = f"/native-{argument}.json"
            command += [
                "--volume",
                f"{evidence_input}:{target}:ro",
                "--env",
                f"{variable}={target}",
            ]
    if args.auth_env_file:
        auth_env = absolute(args.auth_env_file)
        if auth_env.stat().st_mode & 0o077:
            raise ValueError("Authentication fixture environment must be private")
        entries = dict(line.split("=", 1) for line in auth_env.read_text().splitlines())
        if set(entries) != {
            "OPENMIS_LDAP_TEST_URL",
            "OPENMIS_LDAP_TEST_DN",
            "OPENMIS_LDAP_TEST_PASSWORD",
        }:
            raise ValueError("Authentication fixture environment has unexpected keys")
        control.secret_values.append(entries["OPENMIS_LDAP_TEST_PASSWORD"])
        command += ["--env-file", str(auth_env)]
    if args.participant_env_file:
        participant_env = absolute(args.participant_env_file)
        if participant_env.stat().st_mode & 0o077:
            raise ValueError("Participant fixture credentials must be private")
        entries = dict(line.split("=", 1) for line in participant_env.read_text().splitlines())
        if not entries or any(not key.startswith("OPENMIS_PARTICIPANT_") for key in entries):
            raise ValueError("Participant fixture environment has unexpected keys")
        from urllib.parse import urlsplit

        for key, value in entries.items():
            if key.endswith("_PASSWORD"):
                control.secret_values.append(value)
            elif key.endswith("_URL"):
                password = urlsplit(value).password
                if password:
                    control.secret_values.append(password)
        command += ["--env-file", str(participant_env)]
    if args.native_env_file:
        native_env = absolute(args.native_env_file)
        if native_env.stat().st_mode & 0o077:
            raise ValueError("Native fixture credentials must be private")
        entries = dict(line.split("=", 1) for line in native_env.read_text().splitlines())
        expected = {
            f"OPENMIS_NATIVE_{database}_{key}"
            for database in ("MAIN", "MESSAGES", "PATHINFO")
            for key in ("URL", "DATABASE", "ROLE", "SYSTEM_IDENTIFIER")
        }
        if set(entries) != expected:
            raise ValueError("Native mutation environment has unexpected keys")
        from urllib.parse import urlsplit

        for key, value in entries.items():
            if key.endswith("_URL"):
                password = urlsplit(value).password
                if password:
                    control.secret_values.append(password)
        command += ["--env-file", str(native_env)]
    if args.suite == "process-submissions":
        from process_submission_fixture import prepare as prepare_submission_participant

        command += ["--env-file", str(prepare_submission_participant(control, metadata))]
    if control.config["namespace_mode"] == "single-id-namespace":
        command += [
            "--entrypoint",
            "/usr/bin/unshare",
            control.runtime["java"]["image"],
            "--user",
            "--map-user=65534",
            "--map-group=65534",
            "/control-test",
            "--nocapture",
        ]
    else:
        command += [
            "--userns",
            "keep-id:uid=65534,gid=65534",
            "--user",
            "65534:65534",
            "--entrypoint",
            "/control-test",
            control.runtime["java"]["image"],
            "--nocapture",
        ]
    if args.suite == "operations":
        command += ["--test-threads=1"]
    result = control.engine(
        command,
        check=False,
        timeout=90,
    )
    text = control.sanitize(result.stdout + "\n" + result.stderr)
    evidence = control.root / evidence_name
    evidence.write_text(text)
    print(text)
    if result.returncode:
        metadata[status_key] = "failed"
        write_json(path, metadata)
        raise RuntimeError("Control integration tests failed")
    after = reference.rows("openbis_prod", SCHEMA_QUERY)
    if after != metadata["legacy_schema_before"]:
        raise RuntimeError("Native schema changed during control-store tests")
    absent = reference.rows(
        "openbis_prod", "SELECT count(*) AS count FROM pg_namespace WHERE nspname='openmis_control'"
    )
    if absent != [{"count": 0}]:
        raise RuntimeError("Control objects appeared in the native database")
    check = control.execute(
        "db",
        [
            "psql",
            "-X",
            "-At",
            *(["-h", f"{control.mount}/socket"] if metadata.get("host_socket") else []),
            "-p",
            str(metadata["port"]),
            "-U",
            "fixture_migrator",
            "-d",
            "nonempty_rejection",
            "-c",
            "SELECT count(*) FROM pg_namespace WHERE nspname='openmis_control'",
        ],
    )
    if check.stdout.strip() != "0":
        raise RuntimeError("Control objects appeared in the sentinel database")
    metadata.update(
        legacy_schema_unchanged=True,
        rejected_databases_without_control_objects=True,
    )
    metadata[status_key] = "passed"
    metadata[log_key] = str(evidence)
    write_json(path, metadata)
    print("Native schema preserved; rejected databases contain no control objects.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference-config", required=True, type=Path)
    sub = parser.add_subparsers(dest="action", required=True)
    prep = sub.add_parser("prepare")
    prep.add_argument("--output", type=Path, required=True)
    prep.add_argument("--manifest", type=Path, required=True)
    prep.add_argument("--name", required=True)
    prep.add_argument("--mount", required=True)
    prep.add_argument("--port", type=int, required=True)
    prep.add_argument("--legacy-role", help="Explicit native role for a physical-copy fixture")
    prep.add_argument(
        "--legacy-password-file", type=Path, help="Private password file for that role"
    )
    prep.add_argument(
        "--host-socket",
        action="store_true",
        help="Expose a Unix socket only inside the private fixture root for local controller tests",
    )
    run = sub.add_parser("test")
    run.add_argument("--manifest", type=Path, required=True)
    run.add_argument("--workspace", type=Path, default=Path(__file__).resolve().parents[1])
    run.add_argument("--cargo", default="cargo")
    run.add_argument("--auth-env-file", type=Path)
    run.add_argument("--oracle-evidence", type=Path)
    run.add_argument("--catalog-evidence", type=Path)
    run.add_argument("--validation-evidence", type=Path)
    run.add_argument("--participant-env-file", type=Path)
    run.add_argument("--native-env-file", type=Path)
    run.add_argument("--storage-test-root", type=Path)
    run.add_argument(
        "--suite",
        choices=list(SUITES),
        default="control",
    )
    args = parser.parse_args()
    config = load_config(args.reference_config)
    preparation = config["output_root"] / "preparation.json"
    if (
        preparation.is_file()
        and json.loads(preparation.read_text()).get("database_copy") == "physical-basebackup"
    ):
        from compatibility_fixture import CycleFixture

        reference = CycleFixture(config)
    else:
        reference = Fixture(config)
    try:
        if args.action == "prepare":
            binding = None
            if bool(args.legacy_role) != bool(args.legacy_password_file):
                raise ValueError("Select both the native role and its private password file")
            if args.legacy_password_file:
                path = args.legacy_password_file
                if (
                    not path.is_absolute()
                    or path.is_symlink()
                    or not path.is_file()
                    or path.stat().st_mode & 0o077
                    or path.stat().st_size > 16384
                ):
                    raise ValueError("Native password must be a bounded private regular file")
                binding = (args.legacy_role, path.read_text().strip())
            prepare(reference, args, legacy_binding=binding)
        else:
            test(reference, args)
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Control fixture failed: {reference.sanitize(str(error))}\n")


if __name__ == "__main__":
    main()
