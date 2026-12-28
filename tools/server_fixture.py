"""Exercise the installed read-only server in the reference fixture's private network.

Creates a temporary SELECT-only PostgreSQL login in the isolated native fixture,
then removes its grants/login after stopping all test processes. Research rows are
never seeded or changed here. Roots are explicit, and existing evidence is preserved.
"""

import argparse
import json
import secrets
import subprocess
import time
from pathlib import Path

from native_fixture import Fixture, create_output, load_config, write_json


def native_sql(reference, sql):
    return reference.engine(
        [
            "exec",
            "--interactive",
            "--user",
            "999:999",
            reference.prefix + "-db",
            "psql",
            "-X",
            "-v",
            "ON_ERROR_STOP=1",
            "-h",
            "/tmp",
            "-U",
            "fixture_owner",
            "-d",
            "openbis_prod",
        ],
        input_text=sql,
    )


def inventory(reference):
    result = {}
    for relation in [
        "samples",
        "experiments",
        "data",
        "sample_properties",
        "experiment_properties",
        "data_set_properties",
    ]:
        result[relation] = reference.rows(
            "openbis_prod",
            f"SELECT count(*) AS count,md5(coalesce(string_agg(to_jsonb(t)::text,E'\\n' ORDER BY to_jsonb(t)::text),'')) AS fingerprint FROM public.{relation} t",
        )
    result["relations"] = reference.rows(
        "openbis_prod",
        "SELECT relname,relkind::text FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='public' ORDER BY relname",
    )
    return result


def exercise(reference, args):
    root = args.output.resolve()
    if not args.output.is_absolute() or not args.control_manifest.is_absolute():
        raise ValueError("Select absolute output and control manifest paths")
    for path in [reference.root, reference.config["pack_root"], args.control_manifest.resolve()]:
        if root.is_relative_to(path) or path.is_relative_to(root):
            raise ValueError("Output overlaps a fixture input")
    control = json.loads(args.control_manifest.read_text())
    if control["network"] != "container:" + reference.prefix + "-db":
        raise ValueError("Control fixture is not in the reference network")
    create_output(root)
    private = root / "private"
    private.mkdir(mode=0o700)
    build = subprocess.run(
        [args.cargo, "build", "--locked", "-p", "openmis-server", "--message-format=json"],
        cwd=args.workspace,
        capture_output=True,
        text=True,
        check=True,
    )
    binaries = [
        item["executable"]
        for line in build.stdout.splitlines()
        if (item := json.loads(line)).get("reason") == "compiler-artifact"
        and item.get("target", {}).get("name") == "openmis-server"
        and item.get("executable")
    ]
    if len(binaries) != 1:
        raise RuntimeError("Server executable was not uniquely identified")
    native_before = inventory(reference)
    role = "om_reader_" + secrets.token_hex(8)
    password = secrets.token_urlsafe(32)
    runtime_password = (Path(control["root"]) / "private/runtime-password").read_text().strip()
    admin_password = (reference.root / "private/db-password").read_text().strip()
    reference.secret_values.extend([password, runtime_password, admin_password])
    native_sql(
        reference,
        f"CREATE ROLE {role} LOGIN PASSWORD '{password}'; GRANT CONNECT ON DATABASE openbis_prod TO {role}; GRANT USAGE ON SCHEMA public TO {role}; GRANT SELECT ON ALL TABLES IN SCHEMA public TO {role};",
    )
    write_json(root / "manifest.json", json.loads(reference.config["manifest_path"].read_text()))
    containers = []
    logs = []

    def environment(reader_password, reader_role, name):
        path = private / name
        path.write_text(
            f"TEST_READER=postgresql://{reader_role}:{reader_password}@127.0.0.1:5432/openbis_prod?sslmode=disable\nTEST_CONTROL=postgresql://{control['runtime_role']}:{runtime_password}@127.0.0.1:{control['port']}/{control['control_database']}?sslmode=disable\nTEST_WORKER=postgresql://unused:unused@127.0.0.1:5432/openbis_prod?sslmode=disable\n"
        )
        path.chmod(0o600)
        return path

    def command(name, config, env, action="serve", detached=True):
        result = [
            "run",
            "--read-only",
            "--name",
            name,
            "--cgroups",
            "disabled",
            "--network",
            control["network"],
            "--workdir",
            "/",
            "--volume",
            binaries[0] + ":/openmis-server:ro",
            "--volume",
            str(root) + ":/server-fixture:rw",
            "--volume",
            str(reference.root / "content") + ":/native-input:ro",
            "--env-file",
            str(env),
        ]
        if detached:
            result += ["--detach"]
        if reference.config["namespace_mode"] == "single-id-namespace":
            result += [
                "--entrypoint",
                "/usr/bin/unshare",
                reference.runtime["java"]["image"],
                "--user",
                "--map-user=65534",
                "--map-group=65534",
                "/openmis-server",
            ]
        else:
            result += [
                "--userns",
                "keep-id:uid=65534,gid=65534",
                "--user",
                "65534:65534",
                "--entrypoint",
                "/openmis-server",
                reference.runtime["java"]["image"],
            ]
        return result + [action, "--config", config]

    def request(address, route, token=None):
        cmd = [
            "curl",
            "--silent",
            "--show-error",
            "--max-time",
            "10",
            "--write-out",
            "\n%{http_code}",
        ]
        if token:
            cmd += ["-H", "Authorization: Bearer " + token]
        cmd += ["http://" + address + route]
        response = reference.execute("as", cmd)
        body, status = response.stdout.rsplit("\n", 1)
        return int(status), json.loads(body)

    try:
        env = environment(password, role, "runtime.env")
        settings = []
        addresses = []
        for index in range(2):
            directory = root / f"instance {index} ü"
            directory.mkdir()
            for name in ["state", "staging", "cache", "temporary"]:
                (directory / name).mkdir()
            config = directory / "settings.toml"
            config.write_text("""[installation]
profile_id = "openbis-7.0.0"
manifest = "../manifest.json"
[http]
bind = "127.0.0.1:0"
request_timeout_seconds = 2
active_requests = 4
file_streams = 2
[legacy]
read_url_env = "TEST_READER"
max_connections = 2
[control]
url_env = "TEST_CONTROL"
database_name = "openmis_control"
max_connections = 2
[worker]
mutation_url_env = "TEST_WORKER"
[storage]
committed_root = "/native-input"
state_root = "state"
staging_root = "staging"
cache_root = "cache"
temporary_root = "temporary"
""")
            target = "/server-fixture/" + str(config.relative_to(root))
            settings.append(target)
            name = role.replace("_", "-") + f"-{index}"
            containers.append(name)
            reference.engine(command(name, target, env))
            for _ in range(80):
                output = reference.engine(["logs", name], check=False)
                lines = output.stdout + output.stderr
                events = [json.loads(line) for line in lines.splitlines() if line.startswith("{")]
                started = [
                    e for e in events if e.get("fields", {}).get("message") == "server_started"
                ]
                if started:
                    address = started[0]["fields"]["address"]
                    break
                if any(e.get("level") == "ERROR" for e in events):
                    raise RuntimeError("Server startup failed: " + reference.sanitize(lines))
                time.sleep(0.25)
            else:
                raise RuntimeError("Server startup deadline exceeded")
            addresses.append(address)
            status, health = request(address, "/api/v1/health")
            assert status == 200 and health["status"] == "ok"
            assert request(address, "/api/v1/capabilities")[0] == 401
            assert request(address, "/api/v1/capabilities", "test-private-session")[0] == 503
            assert request(address, "/unknown-secret?password=hidden-secret")[0] == 404
        assert len(set(addresses)) == 2
        # A writer/admin credential is rejected before the HTTP listener is bound.
        bad_env = environment(admin_password, "fixture_owner", "writer-rejection.env")
        bad_name = role.replace("_", "-") + "-rejected"
        containers.append(bad_name)
        result = reference.engine(
            command(bad_name, settings[0], bad_env, detached=False), check=False
        )
        assert (
            result.returncode != 0
            and "native_reader_identity_or_privileges_rejected" in result.stdout + result.stderr
        )
        logs.append(result.stdout + result.stderr)
        worker_name = role.replace("_", "-") + "-worker"
        containers.append(worker_name)
        reference.engine(command(worker_name, settings[0], env, action="worker"))
        for _ in range(80):
            result = reference.engine(["logs", worker_name], check=False)
            if '"message":"worker_started"' in result.stdout + result.stderr:
                break
            time.sleep(0.25)
        else:
            raise RuntimeError("Read-only worker did not start")
    finally:
        for name in containers:
            reference.engine(["stop", "--time", "5", name], check=False)
            result = reference.engine(["logs", name], check=False)
            logs.append(result.stdout + result.stderr)
        native_sql(reference, f"DROP OWNED BY {role}; DROP ROLE {role};")
        text = "\n".join(logs)
        (root / "server-output.log").write_text(reference.sanitize(text))
    for secret in [
        password,
        runtime_password,
        admin_password,
        "test-private-session",
        "hidden-secret",
        "unknown-secret",
    ]:
        if secret in text:
            raise RuntimeError("Sensitive request/configuration value appeared in logs")
    if inventory(reference) != native_before:
        raise RuntimeError("Native research rows or relation inventory changed")
    write_json(
        root / "result.json",
        {
            "passed": True,
            "instances": 2,
            "distinct_listeners": True,
            "application_files_read_only": True,
            "cwd": "/",
            "file_relative_roots_with_spaces_and_unicode": True,
            "native_rows_and_relations_unchanged": True,
            "writer_credentials_rejected": True,
            "worker_read_only": True,
            "credentials_and_request_secrets_absent_from_logs": True,
            "compatibility_certified": False,
        },
    )
    print(
        "Server fixture passed: two isolated settings, read-only native access, denied writer credential, worker and log redaction."
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference-config", type=Path, required=True)
    parser.add_argument("--control-manifest", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--workspace", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--cargo", default="cargo")
    args = parser.parse_args()
    reference = Fixture(load_config(args.reference_config))
    try:
        exercise(reference, args)
    except (OSError, ValueError, RuntimeError, AssertionError, subprocess.SubprocessError) as error:
        parser.exit(1, "Server fixture failed: " + reference.sanitize(str(error)) + "\n")


if __name__ == "__main__":
    main()
