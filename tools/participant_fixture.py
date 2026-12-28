"""Provision isolated PostgreSQL participants beside an existing control fixture.

Creates only fixture databases/roles in the selected private control cluster. Native
openBIS databases and storage are not participants in these protocol unit scenarios.
"""

import argparse
import json
import secrets
import subprocess
from pathlib import Path
from urllib.parse import urlencode

from control_fixture import absolute, control_fixture
from native_fixture import Fixture, load_config, write_json


def run(args):
    reference = Fixture(load_config(args.reference_config))
    metadata = json.loads(absolute(args.control_manifest).read_text())
    control = control_fixture(
        reference,
        Path(metadata["root"]),
        metadata["container_name"].removesuffix("-db"),
        metadata["native_mount"],
    )
    if metadata["network"] != "container:" + reference.prefix + "-db" or metadata["port"] == 5432:
        raise ValueError("Participants require the separate private control cluster")
    root = absolute(args.output)
    for protected in [reference.root, Path(metadata["root"]), reference.config["pack_root"]]:
        if root.is_relative_to(protected) or protected.is_relative_to(root):
            raise ValueError("Participant output overlaps an existing fixture or reference root")
    root.mkdir(mode=0o700)
    private = root / "private"
    private.mkdir(mode=0o700)
    passwords = {
        role: secrets.token_urlsafe(32)
        for role in ["fixture_generation_1", "fixture_generation_2", "fixture_recovery"]
    }
    control.secret_values.extend(passwords.values())
    port = str(metadata["port"])
    command = [
        "exec",
        "--interactive",
        "--user",
        "999:999",
        metadata["container_name"],
        "psql",
        "-X",
        *(["-h", f"{control.mount}/socket"] if metadata.get("host_socket") else []),
        "-v",
        "ON_ERROR_STOP=1",
        "-p",
        port,
        "-U",
        "control_admin",
    ]
    sql = "CREATE ROLE fixture_participant_owner NOLOGIN;\n"
    for role, password in passwords.items():
        sql += f"CREATE ROLE {role} LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD '{password}';\n"
    sql += "GRANT fixture_generation_1 TO fixture_recovery WITH INHERIT FALSE, SET TRUE, ADMIN FALSE;\n"
    for database in ["participant_a", "participant_b"]:
        sql += f"CREATE DATABASE {database} OWNER fixture_participant_owner;\n"
    control.engine([*command, "-d", "postgres"], input_text=sql)
    for database in ["participant_a", "participant_b"]:
        control.engine(
            [*command, "-d", database],
            input_text="""SET ROLE fixture_participant_owner;
CREATE TABLE public.fixture_counter (id text PRIMARY KEY, amount bigint NOT NULL);
GRANT SELECT, INSERT, UPDATE, DELETE ON public.fixture_counter TO fixture_generation_1, fixture_generation_2;
RESET ROLE;
GRANT EXECUTE ON FUNCTION pg_catalog.pg_control_system() TO fixture_generation_1, fixture_generation_2, fixture_recovery;
""",
        )
    info = control.engine(
        [
            *command,
            "-d",
            "postgres",
            "-At",
            "-c",
            "SELECT json_build_object('system_identifier',system_identifier::text,'server_version',current_setting('server_version'),'max_prepared',current_setting('max_prepared_transactions')::int) FROM pg_control_system()",
        ]
    )
    identity = json.loads(info.stdout)
    if not identity["server_version"].startswith("18.") or identity["max_prepared"] < 4:
        raise ValueError(
            "Participant fixture requires verified PostgreSQL 18 with prepared capacity"
        )
    environment = {}
    admin_password = (Path(metadata["root"]) / "private/admin-password").read_text().strip()
    query = {"sslmode": "disable"}
    if metadata.get("host_socket"):
        query.update(host=metadata["host_socket"], port=port)
    query = urlencode(query)
    for suffix in ["A", "B"]:
        database = "participant_" + suffix.lower()
        prefix = "OPENMIS_PARTICIPANT_" + suffix + "_"
        environment.update(
            {
                prefix
                + "URL": f"postgresql://fixture_generation_1:{passwords['fixture_generation_1']}@127.0.0.1:{port}/{database}?{query}",
                prefix + "DATABASE": database,
                prefix + "ROLE": "fixture_generation_1",
                prefix + "SYSTEM_IDENTIFIER": identity["system_identifier"],
                prefix
                + "ADMIN_URL": f"postgresql://control_admin:{admin_password}@127.0.0.1:{port}/{database}?{query}",
            }
        )
    environment["OPENMIS_PARTICIPANT_RECOVERY_ROLE"] = "fixture_recovery"
    environment["OPENMIS_PARTICIPANT_RECOVERY_PASSWORD"] = passwords["fixture_recovery"]
    environment["OPENMIS_PARTICIPANT_NEXT_ROLE"] = "fixture_generation_2"
    environment["OPENMIS_PARTICIPANT_NEXT_PASSWORD"] = passwords["fixture_generation_2"]
    env_file = private / "participants.env"
    env_file.write_text("\n".join(f"{key}={value}" for key, value in environment.items()) + "\n")
    env_file.chmod(0o600)
    write_json(
        root / "manifest.json",
        {
            "control_manifest": str(absolute(args.control_manifest)),
            "private_environment": str(env_file),
            "postgresql": identity,
            "databases": ["participant_a", "participant_b"],
            "generation_roles": ["fixture_generation_1", "fixture_generation_2"],
            "recovery_role": "fixture_recovery",
            "native_databases_modified": False,
        },
    )
    print(
        "Separate fixture participants prepared; generation roles have no schema or role-management privileges."
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference-config", type=Path, required=True)
    parser.add_argument("--control-manifest", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    try:
        run(args)
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Participant fixture failed: {error}\n")


if __name__ == "__main__":
    main()
