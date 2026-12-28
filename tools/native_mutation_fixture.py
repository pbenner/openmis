"""Copy the pinned native databases into a separate private mutation-test cluster.

No Java service is configured to write these copies. This prepares adapter tests,
not production handover certification. Dumps and credentials remain private.
"""

import argparse
import hashlib
import json
import secrets
import shutil
from pathlib import Path
from urllib.parse import urlencode

from control_fixture import absolute, control_fixture
from native_fixture import Fixture, load_config, write_json


def run(args):
    reference = Fixture(load_config(absolute(args.reference_config)))
    metadata = json.loads(absolute(args.control_manifest).read_text())
    control = control_fixture(
        reference,
        Path(metadata["root"]),
        metadata["container_name"].removesuffix("-db"),
        metadata["native_mount"],
    )
    if metadata["network"] != "container:" + reference.prefix + "-db" or metadata["port"] == 5432:
        raise ValueError("Native copies require a separate private PostgreSQL cluster")
    root = absolute(args.output)
    for protected in (reference.root, control.root, reference.config["pack_root"]):
        if root.is_relative_to(protected) or protected.is_relative_to(root):
            raise ValueError("Mutation fixture output overlaps an existing fixture")
    if not args.fixture_only or (root.exists() and not args.resume_empty):
        raise ValueError("A fresh isolated mutation fixture is required")
    if not args.resume_empty:
        root.mkdir(mode=0o700)
        (root / "private").mkdir(mode=0o700)
    command = [
        "exec",
        "--interactive",
        "--user",
        "999:999",
        metadata["container_name"],
        "psql",
        "-X",
        "-v",
        "ON_ERROR_STOP=1",
        "-U",
        "control_admin",
        "-p",
        str(metadata["port"]),
    ]
    if metadata.get("host_socket"):
        command.extend(["-h", control.mount + "/socket"])
    passwords = {
        role: secrets.token_urlsafe(32)
        for role in ("fixture_native_1", "fixture_native_2", "fixture_native_recovery")
    }
    control.secret_values.extend(passwords.values())
    databases = ("openbis_prod", "messages_prod", "pathinfo_prod")
    existing = control.engine(
        [*command, "-d", "postgres", "-At", "-c", "SELECT datname FROM pg_database"]
    ).stdout.splitlines()
    if args.resume_empty:
        prior = json.loads((root / "manifest.json").read_text())
        if (
            prior.get("format") != "openmis.native-mutation-fixture/1"
            or prior.get("databases") != {}
            or prior.get("control_manifest") != str(absolute(args.control_manifest))
            or prior.get("reference_config") != str(absolute(args.reference_config))
        ):
            raise ValueError("Only the recorded, empty, un-restored fixture can resume")
        for database in databases:
            count = control.engine(
                [
                    *command,
                    "-d",
                    database,
                    "-At",
                    "-c",
                    "SELECT count(*) FROM pg_class WHERE relnamespace='public'::regnamespace",
                ]
            ).stdout.strip()
            if count != "0":
                raise ValueError("Resume would overwrite restored native objects")
        sql = "".join(
            f"ALTER ROLE {role} PASSWORD '{password}';\n" for role, password in passwords.items()
        )
    else:
        if any(database in existing for database in databases):
            raise ValueError("Native database copies already exist; do not overwrite them")
        sql = "CREATE ROLE fixture_native_owner NOLOGIN;\n"
        for role, password in passwords.items():
            sql += f"CREATE ROLE {role} LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD '{password}';\n"
        sql += "GRANT fixture_native_1 TO fixture_native_recovery WITH INHERIT FALSE, SET TRUE, ADMIN FALSE;\n"
        for database in databases:
            sql += f"CREATE DATABASE {database} OWNER fixture_native_owner;\n"
    control.engine([*command, "-d", "postgres"], input_text=sql)
    password_file = root / "private/passwords.json"
    password_file.write_text(json.dumps(passwords))
    password_file.chmod(0o600)
    report = {
        "format": "openmis.native-mutation-fixture/1",
        "databases": {},
        "reference_config": str(absolute(args.reference_config)),
        "control_manifest": str(absolute(args.control_manifest)),
        "production_handover_certified": False,
        "native_originals_modified": False,
    }
    write_json(root / "manifest.json", report)
    native_socket = (
        reference.rows(
            "openbis_prod", "SELECT current_setting('unix_socket_directories') AS sockets"
        )[0]["sockets"]
        .split(",")[0]
        .strip()
    )
    for database in databases:
        filename = "mutation-copy-" + database + ".dump"
        reference.execute(
            "db",
            [
                "pg_dump",
                "-h",
                native_socket,
                "-U",
                "fixture_owner",
                "-d",
                database,
                "--no-owner",
                "--no-acl",
                "--format=custom",
                "--file=" + reference.mount + "/private/" + filename,
            ],
        )
        dump = root / "private" / filename
        shutil.copyfile(reference.root / "private" / filename, dump)
        dump.chmod(0o600)
        target = control.root / "private" / filename
        if target.exists():
            raise ValueError("Private restore input already exists")
        shutil.copyfile(dump, target)
        target.chmod(0o600)
        restore = [
            "pg_restore",
            "-U",
            "control_admin",
            "-p",
            str(metadata["port"]),
            "-d",
            database,
            "--exit-on-error",
            "--no-owner",
            "--no-acl",
            "--role=fixture_native_owner",
        ]
        if metadata.get("host_socket"):
            restore.extend(["-h", control.mount + "/socket"])
        restore.append(control.mount + "/private/" + filename)
        control.engine(["exec", "--user", "999:999", metadata["container_name"], *restore])
        control.engine(
            [*command, "-d", database],
            input_text="""SET ROLE fixture_native_owner;
GRANT USAGE ON SCHEMA public TO fixture_native_1, fixture_native_2;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO fixture_native_1, fixture_native_2;
GRANT USAGE, SELECT, UPDATE ON ALL SEQUENCES IN SCHEMA public TO fixture_native_1, fixture_native_2;
RESET ROLE;
GRANT EXECUTE ON FUNCTION pg_catalog.pg_control_system() TO fixture_native_1, fixture_native_2, fixture_native_recovery;
""",
        )
        with dump.open("rb") as stream:
            report["databases"][database] = {
                "dump_sha256": hashlib.file_digest(stream, "sha256").hexdigest(),
                "restored": True,
            }
        write_json(root / "manifest.json", report)
    system_identifier = control.engine(
        [
            *command,
            "-d",
            "postgres",
            "-At",
            "-c",
            "SELECT system_identifier::text FROM pg_control_system()",
        ]
    ).stdout.strip()
    query = {"sslmode": "disable"}
    if metadata.get("host_socket"):
        query.update(host=metadata["host_socket"], port=str(metadata["port"]))
    environment = {}
    for suffix, database in zip(("MAIN", "MESSAGES", "PATHINFO"), databases, strict=True):
        prefix = "OPENMIS_NATIVE_" + suffix + "_"
        environment.update(
            {
                prefix
                + "URL": f"postgresql://fixture_native_1:{passwords['fixture_native_1']}@127.0.0.1:{metadata['port']}/{database}?{urlencode(query)}",
                prefix + "DATABASE": database,
                prefix + "ROLE": "fixture_native_1",
                prefix + "SYSTEM_IDENTIFIER": system_identifier,
            }
        )
    path = root / "private/native.env"
    path.write_text("\n".join(f"{key}={value}" for key, value in environment.items()) + "\n")
    path.chmod(0o600)
    report.update(
        private_environment=str(path), complete=True, native_java_services_target_copies=False
    )
    write_json(root / "manifest.json", report)
    print("Native database copies ready with a separate owner and restricted generation roles")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference-config", "control-manifest", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--fixture-only", action="store_true", required=True)
    parser.add_argument("--resume-empty", action="store_true")
    try:
        run(parser.parse_args())
    except (OSError, ValueError, RuntimeError) as error:
        parser.exit(1, f"Native mutation fixture failed: {error}\n")


if __name__ == "__main__":
    main()
