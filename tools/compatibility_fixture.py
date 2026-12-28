"""Prepare a private physical copy for actual Java/Rust ownership-cycle tests.

This is fixture preparation, never compatibility certification. Native catalog bytes
are copied with PostgreSQL basebackup, avoiding a dump/reload structural variant.
Only the selected new root and containers are changed. Runtime Java containers have
no mount of PostgreSQL data, operator credentials, the host socket or the fixture root.
"""

import argparse
import json
import os
import re
import secrets
import shutil
import uuid
from pathlib import Path

from native_fixture import SERVICE_LAYOUT, Fixture, load_config, write_json
from native_oracle import AS_API_URL


def private(path, data):
    with open(path, "x", opener=lambda name, flags: os.open(name, flags, 0o600)) as stream:
        stream.write(data)


def properties(path, values):
    # Replace every prior assignment so retired privileged credentials cannot remain
    # readable in a service's file behind a later overriding property assignment.
    lines = path.read_text().splitlines()
    lines = [line for line in lines if line.split("=", 1)[0].strip() not in values]
    lines.extend(f"{key} = {value}" for key, value in values.items())
    path.write_text("\n".join(lines) + "\n")
    path.chmod(0o600)


class CycleFixture(Fixture):
    def operator(self, database, query):
        """Private fixture provisioning only; never used by native application work."""
        return self.engine(
            [
                "exec",
                "--interactive",
                "--user",
                "999:999",
                f"{self.prefix}-db",
                "psql",
                "-X",
                "-v",
                "ON_ERROR_STOP=1",
                "-h",
                self.mount + "/socket",
                "-U",
                "fixture_operator",
                "-d",
                database,
            ],
            input_text=query,
        )

    def execute(self, family, args, **kwargs):
        if family == "db":
            return super().execute(family, args, **kwargs)
        uid = "0:0" if self.config["namespace_mode"] == "single-id-namespace" else "65534:65534"
        return self.engine(["exec", "--user", uid, f"{self.prefix}-{family}", *args], **kwargs)

    def runtime_roots(self):
        return [
            self.root / p
            for p in (
                "installed/servers",
                "installed/data",
                "installed/datastore_commandqueue",
                "content",
                "client",
            )
        ]

    def launch_java(self, family, installation, epoch):
        # A retired container's PID has no meaning in the new PID namespace.
        # Preserve its marker only after proving this family's container absent;
        # otherwise PID reuse can make the native launcher report "already running".
        if (
            self.engine(["container", "exists", f"{self.prefix}-{family}"], check=False).returncode
            == 0
        ):
            raise ValueError("Remove the retired family container before launching a generation")
        home, _, pid_name = SERVICE_LAYOUT[family]
        pid = self.root / "installed/servers" / home / pid_name
        if pid.is_symlink():
            raise ValueError("Native PID marker must not be redirected")
        if pid.exists():
            if (
                not pid.is_file()
                or pid.stat().st_size > 64
                or not pid.read_text().strip().isdigit()
            ):
                raise ValueError("Unexpected native PID marker")
            pid.rename(
                self.root / "evidence" / f"retired-pid-{family}-{epoch}-{uuid.uuid4().hex}.txt"
            )
        marker = self.root / "installed/servers" / SERVICE_LAYOUT[family][0] / "SERVER_STARTED"
        marker.unlink(missing_ok=True)
        roots = self.runtime_roots()
        args = [
            "run",
            "--detach",
            "--name",
            f"{self.prefix}-{family}",
            "--cgroups",
            "disabled",
            "--network",
            f"container:{self.prefix}-db",
            "--ipc",
            "private",
            "--read-only",
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges",
            "--restart",
            "no",
            "--label",
            f"openmis.installation={installation}",
            "--label",
            f"openmis.epoch={epoch}",
            "--label",
            "openmis.role=storage",
        ]
        # These pinned native launchers do not derive their own homes. Supply
        # them from the selected mount so PID/ready files stay in the inventoried
        # runtime root, including after a Java restart.
        home_variable = {"dss": "DSS_HOME", "afs": "AFS_HOME"}.get(family)
        if home_variable:
            args.extend(
                [
                    "--env",
                    f"{home_variable}={self.mount}/installed/servers/{SERVICE_LAYOUT[family][0]}",
                ]
            )
        for root in roots:
            args.extend(
                ["--volume", f"{root}:{self.mount}/{root.relative_to(self.root).as_posix()}"]
            )
        # A regular entry script is the only extra host binding. All writable roots
        # above are separately inventoried, including runtime queues and journals.
        start = self.root / f"start-{family}.sh"
        args.extend(["--volume", f"{start}:{self.mount}/start-{family}.sh:ro"])
        if self.config["namespace_mode"] == "single-id-namespace":
            args.extend(["--user", "0:0"])
        else:
            args.extend(["--userns", "keep-id:uid=65534,gid=65534", "--user", "65534:65534"])
        args.extend(
            [
                "--entrypoint",
                "/bin/bash",
                self.runtime["java"]["image"],
                f"{self.mount}/start-{family}.sh",
            ]
        )
        return self.engine(args).stdout.strip()

    def run_database(self):
        args = [
            "run",
            "--detach",
            "--name",
            f"{self.prefix}-db",
            "--cgroups",
            "disabled",
            "--network",
            "none",
        ]
        for name in ("pgdata", "socket"):
            args.extend(["--volume", f"{self.root / name}:{self.mount}/{name}"])
        command = [
            "postgres",
            "-D",
            self.mount + "/pgdata",
            "-c",
            "listen_addresses=127.0.0.1",
            "-c",
            f"unix_socket_directories={self.mount}/socket",
            "-c",
            "max_prepared_transactions=64",
        ]
        if self.config["namespace_mode"] == "single-id-namespace":
            args.extend(
                [
                    "--entrypoint",
                    "/usr/bin/unshare",
                    self.runtime["postgresql"]["image"],
                    "--user",
                    "--map-user=999",
                    "--map-group=999",
                    *command,
                ]
            )
        else:
            args.extend(
                [
                    "--userns",
                    "keep-id:uid=999,gid=999",
                    "--user",
                    "999:999",
                    "--entrypoint",
                    command[0],
                    self.runtime["postgresql"]["image"],
                    *command[1:],
                ]
            )
        return self.engine(args).stdout.strip()

    def sql(self, database, query):
        result = self.execute(
            "db",
            [
                "psql",
                "-X",
                "-h",
                self.mount + "/socket",
                "-U",
                "fixture_operator",
                "-d",
                database,
                "-A",
                "-t",
                "-v",
                "ON_ERROR_STOP=1",
                "-c",
                "BEGIN READ ONLY; " + query + "; COMMIT;",
            ],
        )
        lines = [line for line in result.stdout.splitlines() if line not in ("BEGIN", "COMMIT")]
        return json.loads("\n".join(lines))

    def rpc(self, method, params):
        # The client scratch area has no operator credential; tokens are never put
        # into argv or emitted. The ordinary native fixture uses private/request.json.
        request = self.root / "client/request.json"
        request.write_text(
            json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
        )
        request.chmod(0o600)
        result = self.execute(
            "as",
            [
                "curl",
                "--max-time",
                "30",
                "--fail",
                "--silent",
                "--show-error",
                "-H",
                "Content-Type: application/json",
                "--data-binary",
                f"@{self.mount}/client/request.json",
                AS_API_URL,
            ],
        )
        response = json.loads(result.stdout)
        if response.get("error"):
            raise RuntimeError(f"Native API {method} failed; inspect private fixture diagnostics")
        return response.get("result")


def prepare(args):
    original = Fixture(load_config(args.reference_config))
    if not args.output.is_absolute() or args.output.exists() or not args.fixture_only:
        raise ValueError("An explicit fresh absolute fixture root is required")
    if not re.fullmatch(r"[a-z][a-z0-9-]{0,40}", args.container_name):
        raise ValueError("Invalid fixture container prefix")
    if not re.fullmatch(r"/[a-zA-Z0-9_-]+", args.native_mount):
        raise ValueError("Select one private absolute native mount component")
    output = args.output.resolve()
    for existing in (original.root, original.config["pack_root"]):
        if output.is_relative_to(existing) or existing.is_relative_to(output):
            raise ValueError("New fixture must not overlap reference inputs")
    config = dict(
        original.config,
        output_root=output,
        container_name=args.container_name,
        native_mount=args.native_mount,
        manifest_path=output / "native-manifest.json",
    )
    clone = CycleFixture(config)
    for family in ("db", "as", "dss", "afs"):
        if (
            clone.engine(
                ["container", "exists", f"{clone.prefix}-{family}"], check=False
            ).returncode
            == 0
        ):
            raise ValueError("Fixture container already exists")
    output.mkdir(mode=0o700)
    for name in ("private", "client", "socket", "evidence"):
        (output / name).mkdir(mode=0o700)
    saved_config = {k: str(v) if isinstance(v, Path) else v for k, v in config.items()}
    private(output / "fixture.json", json.dumps(saved_config, indent=2) + "\n")
    manifest = {
        "format": "openmis.native-cycle-fixture/1",
        "state": "preparing",
        "compatibility_certified": False,
        "reference_config": str(args.reference_config),
        "database_copy": "physical-basebackup",
        "installation": clone.prefix,
        "epoch": 1,
        "workers": [],
    }
    write_json(output / "preparation.json", manifest)
    # Native service data is deliberately separated from cluster/operator state.
    # Completed logs/caches/PIDs are regenerated; committed bytes and journal roots
    # remain exact copies and are checked by the eventual scenario inventory.
    print("Copying native service resources and committed content", flush=True)
    shutil.copytree(
        original.root / "installed",
        output / "installed",
        ignore=shutil.ignore_patterns("*.log", "*.log.*", "*.pid", "SERVER_STARTED"),
        symlinks=True,
    )
    shutil.copytree(original.root / "content", output / "content")
    for name in ("installed/data", "installed/datastore_commandqueue"):
        (output / name).mkdir(parents=True, exist_ok=True)
    for source in (original.root / "private").glob("*-password"):
        if source.name != "db-password":
            private(output / "private" / source.name, source.read_text())
    password = (original.root / "private/db-password").read_text().strip()
    clone.secret_values.append(password)
    passfile = output / "private/backup.pgpass"
    private(passfile, f"127.0.0.1:5432:replication:fixture_owner:{password}\n")
    print("Taking a physical PostgreSQL backup", flush=True)
    clone.run_container(
        "db",
        [
            "/usr/bin/env",
            f"PGPASSFILE={clone.mount}/private/backup.pgpass",
            "pg_basebackup",
            "-h",
            "127.0.0.1",
            "-U",
            "fixture_owner",
            "-D",
            clone.mount + "/pgdata",
            "--wal-method=stream",
            "--checkpoint=fast",
            "--no-password",
        ],
        detached=False,
        network=f"container:{original.prefix}-db",
    )
    passfile.unlink()
    clone.run_database()
    # Use the copied original owner only for this one-time operator setup. It has no
    # Java binding and is disabled before any generation-specific service is launched.
    import time

    for _ in range(60):
        if (
            clone.execute(
                "db",
                [
                    "pg_isready",
                    "-h",
                    clone.mount + "/socket",
                    "-U",
                    "fixture_owner",
                    "-d",
                    "postgres",
                ],
                check=False,
            ).returncode
            == 0
        ):
            break
        time.sleep(1)
    else:
        raise RuntimeError("Copied PostgreSQL did not become ready")
    credentials = {
        name: secrets.token_urlsafe(32) for name in ("operator", "legacy_1", "recovery", "reader")
    }
    clone.secret_values.extend(credentials.values())
    private(output / "private/generation-passwords.json", json.dumps(credentials))
    sql = f"CREATE ROLE fixture_operator LOGIN SUPERUSER PASSWORD '{credentials['operator']}'; CREATE ROLE fixture_legacy_1 LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD '{credentials['legacy_1']}'; CREATE ROLE fixture_recovery LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD '{credentials['recovery']}'; GRANT fixture_legacy_1 TO fixture_recovery WITH INHERIT FALSE, SET TRUE, ADMIN FALSE; ALTER ROLE fixture_owner NOLOGIN;"
    clone.engine(
        [
            "exec",
            "--interactive",
            "--user",
            "999:999",
            f"{clone.prefix}-db",
            "psql",
            "-X",
            "-v",
            "ON_ERROR_STOP=1",
            "-h",
            clone.mount + "/socket",
            "-U",
            "fixture_owner",
            "-d",
            "postgres",
        ],
        input_text=sql,
    )
    clone.engine(
        [
            "exec",
            "--interactive",
            "--user",
            "999:999",
            f"{clone.prefix}-db",
            "psql",
            "-X",
            "-v",
            "ON_ERROR_STOP=1",
            "-h",
            clone.mount + "/socket",
            "-U",
            "fixture_operator",
            "-d",
            "postgres",
        ],
        input_text="CREATE DATABASE fixture_legacy_1 OWNER fixture_owner;\nREVOKE CONNECT ON DATABASE fixture_legacy_1 FROM PUBLIC;\nGRANT CONNECT ON DATABASE fixture_legacy_1 TO fixture_legacy_1;\n",
    )
    for database in ("openbis_prod", "messages_prod", "pathinfo_prod"):
        sql = f"REVOKE CONNECT ON DATABASE {database} FROM PUBLIC; GRANT CONNECT ON DATABASE {database} TO fixture_legacy_1,fixture_recovery; GRANT USAGE ON SCHEMA public TO fixture_legacy_1; GRANT SELECT,INSERT,UPDATE,DELETE ON ALL TABLES IN SCHEMA public TO fixture_legacy_1; GRANT USAGE,SELECT ON ALL SEQUENCES IN SCHEMA public TO fixture_legacy_1; GRANT EXECUTE ON FUNCTION pg_control_system() TO fixture_legacy_1;"
        clone.engine(
            [
                "exec",
                "--interactive",
                "--user",
                "999:999",
                f"{clone.prefix}-db",
                "psql",
                "-X",
                "-v",
                "ON_ERROR_STOP=1",
                "-h",
                clone.mount + "/socket",
                "-U",
                "fixture_operator",
                "-d",
                database,
            ],
            input_text=sql,
        )
    from compatibility_reader import provision

    write_json(
        output / "reader-provisioning.json",
        {"mutable_routines": provision(clone, credentials), "fixture_only": True},
    )
    configure_and_start(original, clone, credentials, manifest)


def adapt_rootless_launchers(clone, manifest):
    if clone.config["namespace_mode"] != "single-id-namespace":
        return
    if os.geteuid() == 0:
        raise ValueError("The UID-zero fixture launcher requires an unprivileged host user")
    import hashlib

    entries = []
    for relative in (
        "openBIS-server/jetty/bin/startup.sh",
        "datastore_server/datastore_server.sh",
        "afs-server/bin/afs_server.sh",
    ):
        path = clone.root / "installed/servers" / relative
        before = path.read_bytes()
        marker = b"# Fixture: namespace UID 0 maps only to the unprivileged host user."
        after, count = re.subn(
            rb"(?m)^([ \t]*)checkNotRoot[ \t]*$", lambda m, marker=marker: m[1] + marker, before
        )
        if count != 1 and not (count == 0 and marker in before):
            raise ValueError("Unexpected native launcher root guard")
        path.write_bytes(after)
        entries.append(
            {
                "path": relative,
                "sha256": hashlib.sha256(after).hexdigest(),
                "change": "rootless-fixture-uid-guard-only",
            }
        )
    manifest["launcher_adaptations"] = entries


def configure_and_start(original, clone, credentials, manifest):
    output = clone.root
    password = (original.root / "private/db-password").read_text().strip()
    clone.secret_values.extend([password, *credentials.values()])
    # Native paths belong to this version-specific fixture adapter. Relocate all
    # copied text configuration; binary artifacts are never rewritten.
    for path in (output / "installed").rglob("*"):
        if path.is_file() and path.suffix in (".properties", ".conf", ".xml", ".sh"):
            text = path.read_bytes()
            changed = text.replace((original.mount + "/").encode(), (clone.mount + "/").encode())
            changed = changed.replace(password.encode(), credentials["legacy_1"].encode())
            if changed != text:
                path.write_bytes(changed)
    adapt_rootless_launchers(clone, manifest)
    servers = output / "installed/servers"
    values = {}
    for prefix in ("database", "messages-database"):
        for key, value in {
            "owner": "fixture_legacy_1",
            "owner-password": credentials["legacy_1"],
            "admin-user": "fixture_legacy_1",
            "admin-password": credentials["legacy_1"],
        }.items():
            values[f"{prefix}.{key}"] = value
    properties(servers / "openBIS-server/jetty/etc/service.properties", values)
    properties(
        servers / "datastore_server/etc/service.properties",
        {
            "path-info-db.owner": "fixture_legacy_1",
            "path-info-db.password": credentials["legacy_1"],
            "path-info-db.adminUser": "fixture_legacy_1",
            "path-info-db.adminPassword": credentials["legacy_1"],
        },
    )
    for family, (home, start, pid) in SERVICE_LAYOUT.items():
        # No privileged bootstrap, package installer or nested namespace operation
        # remains in a generation runtime.
        script = f'#!/bin/bash\nset -eu\ncd {clone.mount}/installed/servers/{home}\n{start}\nchild=$(cat {pid})\nexec tail --pid="$child" -f /dev/null\n'
        private(output / f"start-{family}.sh", script)
        print(f"Starting isolated {family} generation", flush=True)
        worker = clone.launch_java(family, clone.prefix, 1)
        manifest["workers"].append(
            {
                "family": family,
                "id": worker,
                "kind": "storage",
                "writable_roots": [str(p) for p in clone.runtime_roots()],
                "readonly_files": [str(output / f"start-{family}.sh")],
            }
        )
        write_json(output / "preparation.json", manifest)
        clone.wait_ready(family)
    token = clone.login()
    clone.rpc("logout", [token])
    manifest["state"] = "java-ready"
    write_json(output / "preparation.json", manifest)
    print("Isolated native cycle fixture is ready; compatibility remains unqualified.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference-config", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--container-name", required=True)
    parser.add_argument("--native-mount", required=True)
    parser.add_argument("--fixture-only", required=True, action="store_true")
    args = parser.parse_args()
    try:
        prepare(args)
    except (OSError, ValueError, RuntimeError) as error:
        parser.exit(
            1,
            f"Cycle fixture preparation stopped: {type(error).__name__}. Retained state requires inspection; no compatibility result was produced.\n",
        )


if __name__ == "__main__":
    main()
