"""Fresh controlled PostgreSQL participant for process-journal integration tests.

This never uses the reference openBIS database as a test participant.
"""

import time
from urllib.parse import urlsplit, urlunsplit


def prepare(control, metadata):
    database = f"guidance_participant_{time.time_ns()}"
    command = [
        "exec",
        "--interactive",
        "--user",
        "999:999",
        control.prefix + "-db",
        "psql",
        "-X",
        "-v",
        "ON_ERROR_STOP=1",
        "-p",
        str(metadata["port"]),
        "-U",
        "control_admin",
    ]
    if metadata.get("host_socket"):
        command += ["-h", control.mount + "/socket"]
    control.engine(
        command + ["-d", "postgres"],
        input_text=f"CREATE DATABASE {database} OWNER fixture_migrator;",
    )
    control.engine(
        command + ["-d", database],
        input_text=(
            "CREATE TABLE public.guidance_counter(id text PRIMARY KEY); "
            "GRANT SELECT,INSERT ON public.guidance_counter TO fixture_runtime; "
            "GRANT EXECUTE ON FUNCTION pg_catalog.pg_control_system() TO fixture_runtime;"
        ),
    )
    result = control.engine(
        command
        + ["-d", database, "-At", "-c", "SELECT system_identifier::text FROM pg_control_system()"]
    )
    system = result.stdout.strip()
    if not system.isdigit():
        raise ValueError("Controlled participant identity is unavailable")
    # Parse fixture files as data; never source credential files as shell code.
    entries = dict(
        line.split("=", 1) for line in (control.root / "private/test.env").read_text().splitlines()
    )
    endpoint = urlsplit(entries["OPENMIS_CONTROL_RUNTIME_TEST_URL"])
    values = {
        "URL": urlunsplit(endpoint._replace(path="/" + database)),
        "DATABASE": database,
        "ROLE": "fixture_runtime",
        "SYSTEM_IDENTIFIER": system,
    }
    name = database + ".env"
    control.write_private(
        name,
        "\n".join(f"OPENMIS_GUIDANCE_PARTICIPANT_{key}={value}" for key, value in values.items())
        + "\n",
    )
    return control.root / "private" / name
