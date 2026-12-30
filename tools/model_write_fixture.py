"""Prepare an isolated native database copy for metadata transaction tests.

The reference remains under its existing writer. Only the copied database receives
OpenMIS SQL tests. This is adapter evidence, not activation/publication certification.
"""

import argparse
import json
import secrets
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlencode, urlsplit

from compatibility_fixture import CycleFixture
from compatibility_reference import verify_installed_reference
from control_fixture import control_fixture, prepare
from native_fixture import digest, load_config, write_json


def sql(control, port, database, contents):
    return control.engine(
        [
            "exec",
            "--interactive",
            "--user",
            "999:999",
            control.prefix + "-db",
            "psql",
            "-X",
            "-v",
            "ON_ERROR_STOP=1",
            "-h",
            control.mount + "/socket",
            "-p",
            str(port),
            "-U",
            "control_admin",
            "-d",
            database,
        ],
        input_text=contents,
    )


def coordinator_access(control, args, report):
    if (
        report.get("state") != "ready"
        or report.get("native_database") != "openmis_model_native"
        or report.get("fixture_only") is not True
    ):
        raise ValueError("An explicitly prepared isolated metadata copy is required")
    sql(
        control,
        args.port,
        "postgres",
        "DO $$ BEGIN IF NOT EXISTS(SELECT 1 FROM pg_roles WHERE rolname='model_owner') THEN CREATE ROLE model_owner NOLOGIN; END IF; END $$;\n",
    )
    sql(
        control,
        args.port,
        "openmis_model_native",
        """
REASSIGN OWNED BY model_writer TO model_owner;
ALTER DATABASE openmis_model_native OWNER TO model_owner;
ALTER ROLE model_writer NOINHERIT;
GRANT CONNECT ON DATABASE openmis_model_native TO model_writer;
GRANT USAGE ON SCHEMA public TO model_writer;
GRANT SELECT,INSERT,UPDATE,DELETE ON ALL TABLES IN SCHEMA public TO model_writer;
GRANT USAGE,SELECT,UPDATE ON ALL SEQUENCES IN SCHEMA public TO model_writer;
GRANT EXECUTE ON FUNCTION pg_control_system() TO model_writer;
""",
    )
    password = (args.output / "private/admin-password").read_text().strip()
    control.secret_values.append(password)
    settings = urlencode(
        {"host": str(args.output / "socket"), "port": str(args.port), "sslmode": "disable"}
    )
    control.write_private(
        "model-admin.url",
        f"postgresql://control_admin:{password}@127.0.0.1:{args.port}/postgres?{settings}\n",
    )
    report.update(
        native_owner="model_owner",
        coordinator_ready=True,
        admin_url_file=str(args.output / "private/model-admin.url"),
    )


def run(args):
    paths = (
        args.reference_config,
        args.output,
        args.manifest,
        args.reader_url_file,
        args.profile,
        args.patch_manifest,
    )
    if any(not p.is_absolute() for p in paths):
        raise ValueError("Every fixture input and output path must be absolute")
    if args.reader_url_file.stat().st_mode & 0o077:
        raise ValueError("Reference read credentials must be private")
    reference = CycleFixture(load_config(args.reference_config))
    profile, patch = (json.loads(p.read_text()) for p in (args.profile, args.patch_manifest))
    before = verify_installed_reference(reference, profile, patch)
    if args.coordinator_only:
        report = json.loads(args.manifest.read_text())
        if report["root"] != str(args.output) or report["port"] != args.port:
            raise ValueError("Fixture manifest identity does not match the requested copy")
        control = control_fixture(reference, args.output, args.name, args.mount)
        coordinator_access(control, args, report)
        if verify_installed_reference(reference, profile, patch) != before:
            raise ValueError("Reference changed during isolated provisioning")
        write_json(args.manifest, report)
        print("Isolated native copy now has a restricted coordinator writer; reference unchanged")
        return
    endpoint = urlsplit(args.reader_url_file.read_text().strip())
    query = parse_qs(endpoint.query)
    role = query.get("user", [unquote(endpoint.username or "")])[0]
    password = query.get("password", [unquote(endpoint.password or "")])[0]
    args.host_socket = True
    prepare(reference, args, legacy_binding=(role, password))
    control = control_fixture(reference, args.output, args.name, args.mount)
    report = json.loads(args.manifest.read_text())
    report.update(
        state="copying_native",
        fixture_only=True,
        compatibility_certified=False,
        reference_before=before,
    )
    write_json(args.manifest, report)
    # pg_dump obtains a consistent read-only snapshot. No reference DDL, role
    # transition, application stop or native SQL mutation occurs on this path.
    dumped = reference.engine(
        [
            "exec",
            "--user",
            "999:999",
            reference.prefix + "-db",
            "pg_dump",
            "-h",
            reference.mount + "/socket",
            "-U",
            "fixture_operator",
            "--no-owner",
            "--no-privileges",
            "openbis_prod",
        ]
    )
    copy = args.output / "private" / "native.sql"
    copy.write_text(dumped.stdout)
    copy.chmod(0o600)
    writer_password = secrets.token_urlsafe(32)
    control.secret_values.append(writer_password)
    control.write_private("model-writer-password", writer_password)

    sql(
        control,
        args.port,
        "postgres",
        f"CREATE ROLE model_writer LOGIN PASSWORD '{writer_password}';\nCREATE DATABASE openmis_model_native OWNER model_writer;\n",
    )
    sql(control, args.port, "openmis_model_native", "SET ROLE model_writer;\n" + dumped.stdout)
    settings = urlencode(
        {"host": str(args.output / "socket"), "port": str(args.port), "sslmode": "disable"}
    )
    control.write_private(
        "model-write.url",
        f"postgresql://model_writer:{writer_password}@127.0.0.1:{args.port}/openmis_model_native?{settings}\n",
    )
    report.update(
        state="ready",
        native_database="openmis_model_native",
        native_writer="model_writer",
        native_url_file=str(args.output / "private" / "model-write.url"),
        native_dump_sha256=digest(copy),
        reference_after=verify_installed_reference(reference, profile, patch),
    )
    coordinator_access(control, args, report)
    write_json(args.manifest, report)
    print("Prepared isolated native metadata test database; reference ownership unchanged")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in (
        "reference-config",
        "output",
        "manifest",
        "reader-url-file",
        "profile",
        "patch-manifest",
    ):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--mount", required=True)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument(
        "--coordinator-only",
        action="store_true",
        help="Restrict the writer on an already prepared isolated copy",
    )
    args = parser.parse_args()
    try:
        run(args)
    except (ValueError, RuntimeError, OSError) as error:
        parser.exit(1, f"Metadata write fixture failed: {error}\n")


if __name__ == "__main__":
    main()
