"""Pinned native-reference driver, embedded by the Rust xtask entry point.

Only fresh, explicitly configured fixture roots and private container networks are used.
Native paths below belong to the inspected 7.0.0 distribution, not OpenMIS deployment.
No observation here certifies OpenMIS compatibility or writer fencing.
"""

import argparse
import hashlib
import json
import os
import re
import secrets
import shlex
import shutil
import subprocess
import time
from datetime import UTC, datetime
from pathlib import Path, PurePosixPath

RELEASE_SHA256 = "7e213dfa00cff20d514acd0ce2b1c4b4a9cffe944372e598df00c6b4baedd80c"
PATH_FIELDS = (
    "release_archive",
    "source_manifest",
    "runtime_manifest",
    "pack_inventory",
    "pack_root",
    "output_root",
    "manifest_path",
    "unzip",
    "zipinfo",
)
CONFIG_FIELDS = {
    *PATH_FIELDS,
    "container_command",
    "container_env",
    "container_name",
    "native_mount",
    "namespace_mode",
}
SERVICE_LAYOUT = {
    "as": ("openBIS-server/jetty", "./bin/startup.sh", "openbis.pid"),
    "dss": ("datastore_server", "./datastore_server.sh start", "datastore_server.pid"),
    "afs": ("afs-server", "./bin/afs_server.sh start", "afs_server.pid"),
}
PACKS = {
    "openBIS Server": "as-distribution",
    "AFS Server": "installed",
    "Datastore Server": "installed",
    "Administration Scripts": "installed",
}


def load_config(path):
    path = Path(path)
    if not path.is_absolute():
        raise ValueError("Fixture configuration path must be absolute")
    data = json.loads(path.read_text())
    if not isinstance(data, dict) or set(data) != CONFIG_FIELDS:
        raise ValueError("Fixture configuration contains missing or unknown keys")
    for key in PATH_FIELDS:
        if not isinstance(data[key], str) or not data[key]:
            raise ValueError(f"Invalid fixture path: {key}")
        data[key] = (path.parent / data[key]).resolve()
    root = data["output_root"]
    for key in PATH_FIELDS:
        if key not in ("output_root", "manifest_path") and (
            root.is_relative_to(data[key]) or data[key].is_relative_to(root)
        ):
            raise ValueError(f"Fixture output overlaps input: {key}")
        report = data["manifest_path"]
        if key not in ("output_root", "manifest_path") and (
            report.is_relative_to(data[key]) or data[key].is_relative_to(report)
        ):
            raise ValueError(f"Fixture manifest overlaps input: {key}")
    if not re.fullmatch(r"[a-z][a-z0-9-]{0,40}", data["container_name"]):
        raise ValueError("Invalid fixture container name")
    mount = data["native_mount"]
    if (
        not isinstance(mount, str)
        or not re.fullmatch(r"/[a-zA-Z0-9_/-]+", mount)
        or ".." in mount.split("/")
        or mount == "/"
    ):
        raise ValueError("Native mount must be an absolute private container path")
    if data["namespace_mode"] not in ("standard", "single-id-namespace"):
        raise ValueError("Unknown namespace mode")
    if (
        not isinstance(data["container_command"], list)
        or not data["container_command"]
        or any(not isinstance(x, str) or not x for x in data["container_command"])
    ):
        raise ValueError("container_command must contain an executable and optional arguments")
    if not isinstance(data["container_env"], dict) or any(
        not isinstance(k, str) or not isinstance(v, str) for k, v in data["container_env"].items()
    ):
        raise ValueError("Invalid container environment")
    return data


def safe_relative(name):
    path = PurePosixPath(name)
    if (
        not name
        or path.is_absolute()
        or ".." in path.parts
        or "\\" in name
        or "\0" in name
        or ":" in name
    ):
        raise ValueError(f"Unsafe native payload path: {name!r}")
    return path


def digest(path):
    with Path(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify_file(path, expected):
    if digest(path) != expected:
        raise ValueError(f"Reference checksum mismatch: {path.name}")


def create_output(path):
    if path.exists() or path.is_symlink():
        raise ValueError("Fixture output already exists; existing installation preserved")
    path.mkdir(parents=True, mode=0o700)


def redact(text, secret_values):
    for value in sorted((v for v in secret_values if v), key=len, reverse=True):
        text = text.replace(value, "[REDACTED]")
    # Native services log their own sessions, which the driver never receives.
    return re.sub(r"\b[\w.@-]+-\d{12,18}x[0-9A-Fa-f]{32}\b", "[REDACTED_SESSION]", text)


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n")


def retain_observation(root, manifest):
    """Keep prior evidence intact when inspection follows native mutations."""
    evidence = root / "evidence"
    snapshot = evidence / "observations" / datetime.now(UTC).strftime("%Y%m%dT%H%M%S%fZ")
    snapshot.mkdir(parents=True, exist_ok=False)
    manifest = dict(manifest)
    manifest["evidence_sha256"] = {}
    for path in sorted(evidence.iterdir()):
        if path.is_file():
            target = snapshot / path.name
            shutil.copyfile(path, target)
            manifest["evidence_sha256"][path.name] = digest(target)
    fields = ["schema_manifest", "storage_manifest", "oracle_observations"]
    if "seed_observations" in manifest:
        fields.append("seed_observations")
    snapshot_manifest = dict(manifest)
    for field in fields:
        name = Path(manifest[field]).name
        manifest[field] = (snapshot / name).relative_to(root).as_posix()
        snapshot_manifest[field] = name
    write_json(snapshot / "manifest.json", snapshot_manifest)
    write_json(root / "manifest.json", manifest)
    return manifest, snapshot, fields


def redact_evidence(value, secret_values):
    """Preserve native catalog structure without exporting credentials or sessions."""
    if isinstance(value, dict):
        return {
            key: "[REDACTED]"
            if key.lower() in {"session_token", "password", "secret"}
            else redact_evidence(item, secret_values)
            for key, item in value.items()
        }
    if isinstance(value, list):
        return [redact_evidence(item, secret_values) for item in value]
    if isinstance(value, str):
        return redact(value, secret_values)
    return value


class Fixture:
    def __init__(self, config):
        self.config = config
        self.root = config["output_root"]
        self.mount = config["native_mount"].rstrip("/")
        self.prefix = config["container_name"]
        self.runtime = json.loads(config["runtime_manifest"].read_text())
        self.secret_values = []
        private = self.root / "private"
        if private.is_dir():
            self.secret_values = [p.read_text().strip() for p in private.glob("*-password")]
        for field in ("java", "postgresql"):
            image = self.runtime[field]["image"]
            if not re.fullmatch(r"[a-z0-9./_-]+@sha256:[0-9a-f]{64}", image):
                raise ValueError("Native runtime images must be pinned by digest")
        if self.runtime.get("release_bundle_sha256") != RELEASE_SHA256:
            raise ValueError("Runtime manifest does not describe the pinned release")

    def engine(self, args, *, check=True, input_text=None, timeout=180):
        env = dict(os.environ)
        env.update(self.config["container_env"])
        result = subprocess.run(
            self.config["container_command"] + args,
            env=env,
            input=input_text,
            capture_output=True,
            text=True,
            timeout=timeout,
        )
        if check and result.returncode:
            detail = redact(result.stderr[-3000:], self.secret_values)
            raise RuntimeError(
                f"Native container operation {args[0]} failed ({result.returncode}): {detail}"
            )
        return result

    def execute(self, family, args, **kwargs):
        uid = "999:999" if family == "db" else "65534:65534"
        return self.engine(["exec", "--user", uid, f"{self.prefix}-{family}", *args], **kwargs)

    def run_container(self, family, command, *, detached=True, network=None):
        image = self.runtime["postgresql" if family == "db" else "java"]["image"]
        args = [
            "run",
            "--cgroups",
            "disabled",
            "--network",
            network or "none",
            "--volume",
            f"{self.root}:{self.mount}",
        ]
        if detached:
            args += ["--detach", "--name", f"{self.prefix}-{family}"]
        else:
            args += ["--rm"]
        uid = "999" if family == "db" else "65534"
        if self.config["namespace_mode"] == "single-id-namespace":
            args += [
                "--entrypoint",
                "/usr/bin/unshare",
                image,
                "--user",
                f"--map-user={uid}",
                f"--map-group={uid}",
                *command,
            ]
        else:
            args += [
                "--userns",
                f"keep-id:uid={uid},gid={uid}",
                "--user",
                f"{uid}:{uid}",
                "--entrypoint",
                command[0],
                image,
                *command[1:],
            ]
        return self.engine(args)

    def write_private(self, name, content):
        path = self.root / "private" / name
        path.write_text(content)
        path.chmod(0o600)

    def sanitize(self, value):
        return redact_evidence(value, self.secret_values)

    def properties(self, path, values):
        with path.open("a") as stream:
            stream.write("\n# Explicit isolated reference settings\n")
            for key, value in values.items():
                if "\n" in str(value) or "\r" in str(value):
                    raise ValueError("Invalid native property value")
                stream.write(f"{key} = {value}\n")
        path.chmod(0o600)

    def verify_inputs(self):
        verify_file(self.config["release_archive"], RELEASE_SHA256)
        source = json.loads(self.config["source_manifest"].read_text())
        inventory = self.config["pack_inventory"]
        records = [
            item
            for item in source["inventories"]
            if Path(item["path"]).name == "pack-inventory.json"
        ]
        if len(records) != 1 or source["release_bundle"]["sha256"] != RELEASE_SHA256:
            raise ValueError("Missing pinned service-pack provenance")
        verify_file(inventory, records[0]["sha256"])
        entries = json.loads(inventory.read_text())
        selected = []
        for entry in entries:
            pack = entry["pack"].removeprefix("resources/packs/pack-")
            if pack not in PACKS:
                continue
            target = entry["target"]
            prefix = (
                "$INSTALL_TMPEXTRACT/openBIS-server/"
                if pack == "openBIS Server"
                else "$INSTALL_PATH/"
            )
            if not target.startswith(prefix):
                if pack == "Datastore Server" and target.startswith(
                    ("$DSS_ROOT_DIR/", "$DATA_TMPEXTRACT/data/")
                ):
                    continue  # Installer examples are not enabled fixture dropboxes.
                if target.startswith("$INSTALL_TMPEXTRACT/"):
                    continue
                raise ValueError(f"Unrecognized native installation target in {pack}")
            relative = safe_relative(target.removeprefix(prefix))
            blob = self.config["pack_root"] / safe_relative(entry["blob"])
            if not blob.resolve().is_relative_to(self.config["pack_root"]):
                raise ValueError("Native blob escapes input root")
            verify_file(blob, entry["sha256"])
            selected.append((blob, Path(PACKS[pack]) / relative, entry["sha256"]))
        if {path.parts[0] for _, path, _ in selected} != {"installed", "as-distribution"}:
            raise ValueError("Native service packs are incomplete")
        return selected

    def assemble(self):
        selected = self.verify_inputs()
        for family in ("db", "as", "dss", "afs"):
            if (
                self.engine(
                    ["container", "exists", f"{self.prefix}-{family}"], check=False
                ).returncode
                == 0
            ):
                raise ValueError(
                    "Fixture container name already exists; existing service preserved"
                )
        create_output(self.root)
        for folder in ("private", "evidence", "tools", "pgdata"):
            (self.root / folder).mkdir(mode=0o700)
        for blob, relative, expected in selected:
            target = self.root / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            if target.exists():
                verify_file(target, expected)
            else:
                shutil.copyfile(blob, target)
            if target.suffix == ".sh" or target.name == "setup-env":
                target.chmod(0o755)
        for tool in ("unzip", "zipinfo"):
            shutil.copyfile(self.config[tool], self.root / "tools" / tool)
            (self.root / "tools" / tool).chmod(0o755)
        (self.root / "as-distribution/base/webapps").mkdir(parents=True, exist_ok=True)
        command = f"set -eu; export PATH={shlex.quote(self.mount + '/tools')}:$PATH; cd {shlex.quote(self.mount + '/as-distribution')}; ./install.sh {shlex.quote(self.mount + '/installed/servers/openBIS-server')}"
        result = self.run_container("as", ["/bin/bash", "-c", command], detached=False)
        (self.root / "evidence/install.log").write_text(result.stdout + result.stderr)
        write_json(
            self.root / "evidence/assembly.json",
            {
                "release_bundle_sha256": RELEASE_SHA256,
                "selected_files": len(selected),
                "pack_inventory_sha256": digest(self.config["pack_inventory"]),
                "tools": {name: digest(self.config[name]) for name in ("unzip", "zipinfo")},
            },
        )

    def configure(self):
        credentials = {
            name: secrets.token_urlsafe(32)
            for name in ("db", "fixture_admin", "etlserver", "afsserver")
        }
        for name, password in credentials.items():
            self.write_private(f"{name}-password", password)
        coordinator, interactive = secrets.token_urlsafe(32), secrets.token_urlsafe(32)
        self.write_private("coordinator-password", coordinator)
        self.write_private("interactive-password", interactive)
        self.secret_values += [*credentials.values(), coordinator, interactive]
        servers = self.root / "installed/servers"
        as_props = {
            "download-url": "http://127.0.0.1:8080",
            "api.v3.transaction.coordinator-key": coordinator,
            "api.v3.transaction.interactive-session-key": interactive,
            "api.v3.transaction.participant.application-server.url": "http://127.0.0.1:8080",
            "api.v3.transaction.participant.afs-server.url": "http://127.0.0.1:8085/afs-server",
        }
        for prefix in ("database", "messages-database"):
            for key, value in {
                "url-host-part": "127.0.0.1:5432",
                "owner": "fixture_owner",
                "owner-password": credentials["db"],
                "admin-user": "fixture_owner",
                "admin-password": credentials["db"],
            }.items():
                as_props[f"{prefix}.{key}"] = value
        self.properties(servers / "openBIS-server/jetty/etc/service.properties", as_props)
        self.properties(
            servers / "datastore_server/etc/service.properties",
            {
                "host-address": "http://127.0.0.1",
                "root-dir": self.mount + "/content",
                "password": credentials["etlserver"],
                "path-info-db.urlHostPart": "127.0.0.1:5432",
                "path-info-db.owner": "fixture_owner",
                "path-info-db.password": credentials["db"],
                "path-info-db.adminUser": "fixture_owner",
                "path-info-db.adminPassword": credentials["db"],
            },
        )
        self.properties(
            servers / "afs-server/etc/service.properties",
            {
                "httpServerPublicUrl": "http://127.0.0.1:8085/afs-server",
                "openBISUrl": "http://127.0.0.1:8080",
                "writeAheadLogRoot": self.mount + "/content/transactions",
                "storageRoot": self.mount + "/content/store",
                # Native AFS resolves this from the registered DSS shared storage.
                "storageUuid": "",
                "apiServerInteractiveSessionKey": interactive,
                "apiServerTransactionManagerKey": coordinator,
                "openBISPassword": credentials["afsserver"],
            },
        )
        for folder in (
            "content/store/1",
            "content/transactions",
            "installed/data/dss-cache",
            "installed/datastore_commandqueue",
            "installed/servers/datastore_server/log",
            "installed/servers/openBIS-server/jetty/logs",
        ):
            (self.root / folder).mkdir(parents=True, exist_ok=True)
        script = f"""#!/bin/sh
set -eu
export PATH=/usr/lib/postgresql/18/bin:$PATH
initdb -D {self.mount}/pgdata --username=fixture_owner --pwfile={self.mount}/private/db-password --auth-local=trust --auth-host=scram-sha-256
exec postgres -D {self.mount}/pgdata -c listen_addresses=127.0.0.1 -c unix_socket_directories=/tmp -c max_prepared_transactions=64
"""
        (self.root / "start-db.sh").write_text(script)
        for family, (home, start, pid) in SERVICE_LAYOUT.items():
            script = f"""#!/bin/bash
set -eu
export PATH={self.mount}/tools:$PATH
export {family.upper()}_HOME={self.mount}/installed/servers/{home}
cd {self.mount}/installed/servers/{home}
{start}
child=$(cat {pid})
trap 'kill -TERM "$child"; wait "$monitor" || true; exit 0' TERM INT
tail --pid="$child" -f /dev/null &
monitor=$!
wait "$monitor"
"""
            (self.root / f"start-{family}.sh").write_text(script)

    def wait_ready(self, family):
        deadline = time.monotonic() + 150
        while time.monotonic() < deadline:
            if family == "db":
                if (
                    self.execute(
                        "db",
                        ["pg_isready", "-h", "/tmp", "-U", "fixture_owner", "-d", "postgres"],
                        check=False,
                    ).returncode
                    == 0
                ):
                    return
            else:
                marker = (
                    self.root / "installed/servers" / SERVICE_LAYOUT[family][0] / "SERVER_STARTED"
                )
                if marker.is_file():
                    return
            state = self.engine(
                ["inspect", "--format", "{{.State.Running}}", f"{self.prefix}-{family}"]
            )
            if state.stdout.strip() != "true":
                raise RuntimeError(
                    f"Native {family} stopped before readiness; inspect its retained logs"
                )
            time.sleep(1)
        raise RuntimeError(f"Native {family} readiness timed out")

    def rpc(self, method, params):
        self.write_private(
            "request.json",
            json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}),
        )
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
                f"@{self.mount}/private/request.json",
                "http://127.0.0.1:8080/openbis/openbis/rmi-application-server-v3.json",
            ],
        )
        response = json.loads(result.stdout)
        if response.get("error"):
            raise RuntimeError(f"Native API {method} failed; no acceptance result was produced")
        return response.get("result")

    def login(self):
        token = self.rpc(
            "login", ["fixture_admin", (self.root / "private/fixture_admin-password").read_text()]
        )
        if not isinstance(token, str) or not token:
            raise RuntimeError("Native login did not issue a session")
        self.secret_values.append(token)
        return token

    def prepare(self):
        self.assemble()
        self.configure()
        self.run_container("db", ["/bin/sh", self.mount + "/start-db.sh"])
        self.wait_ready("db")
        self.execute("db", ["createdb", "-h", "/tmp", "-U", "fixture_owner", "fixture_owner"])
        self.run_container(
            "as", ["/bin/bash", self.mount + "/start-as.sh"], network=f"container:{self.prefix}-db"
        )
        self.wait_ready("as")
        script = f"""set -eu
for account in fixture_admin etlserver afsserver; do
 {self.mount}/installed/servers/openBIS-server/jetty/bin/passwd.sh add "$account" -p "$(cat {self.mount}/private/$account-password)" -e "$account@example.invalid"
done
"""
        self.execute("as", ["/bin/bash", "-c", script])
        token = self.login()
        self.rpc(
            "createPersons",
            [
                token,
                [
                    {"@type": "as.dto.person.create.PersonCreation", "userId": user}
                    for user in ("etlserver", "afsserver")
                ],
            ],
        )
        self.rpc(
            "createRoleAssignments",
            [
                token,
                [
                    {
                        "@type": "as.dto.roleassignment.create.RoleAssignmentCreation",
                        "userId": {"@type": "as.dto.person.id.PersonPermId", "permId": user},
                        "role": "ETL_SERVER",
                    }
                    for user in ("etlserver", "afsserver")
                ],
            ],
        )
        self.rpc("logout", [token])
        for family in ("dss", "afs"):
            self.run_container(
                family,
                ["/bin/bash", f"{self.mount}/start-{family}.sh"],
                network=f"container:{self.prefix}-db",
            )
            self.wait_ready(family)
        self.inspect()

    def sql(self, database, query):
        # Queries are authored here, identifiers come only from the isolated catalog.
        result = self.execute(
            "db",
            [
                "psql",
                "-X",
                "-h",
                "/tmp",
                "-U",
                "fixture_owner",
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

    def rows(self, database, query):
        return self.sql(
            database, f"SELECT coalesce(jsonb_agg(to_jsonb(row)), '[]'::jsonb) FROM ({query}) row"
        )

    def collect_logs(self):
        if not (self.root / "evidence").is_dir():
            return
        for family in ("db", "as", "dss", "afs"):
            result = self.engine(["logs", f"{self.prefix}-{family}"], check=False)
            (self.root / "evidence" / f"{family}.log").write_text(
                redact(result.stdout + result.stderr, self.secret_values)
            )

    def inspect(self):
        self.verify_inputs()
        evidence = self.root / "evidence"
        if not evidence.is_dir():
            raise ValueError("Fixture is not prepared; evidence directory is missing")
        services = {}
        for family in ("db", "as", "dss", "afs"):
            result = self.engine(
                ["inspect", "--format", "{{json .State}}", f"{self.prefix}-{family}"]
            )
            state = json.loads(result.stdout)
            if not state["Running"]:
                raise RuntimeError(f"Native {family} is not running")
            services[family] = {key: state[key] for key in ("Running", "StartedAt")}
        build = (
            (
                self.root
                / "installed/servers/openBIS-server/jetty/webapps/openbis/WEB-INF/classes/BUILD-openbis.INFO"
            )
            .read_text()
            .strip()
        )
        if build != self.runtime["observed_build"]:
            raise ValueError("Native build identity differs from pinned runtime")
        database_names = self.rows(
            "postgres", "SELECT datname FROM pg_database WHERE NOT datistemplate ORDER BY datname"
        )
        names = {row["datname"] for row in database_names}
        if not {"openbis_prod", "messages_prod", "pathinfo_prod"} <= names:
            raise RuntimeError("Configured native databases were not all created")
        schema = {"release_bundle_sha256": RELEASE_SHA256, "databases": {}}
        queries = {
            "relations": "SELECT n.nspname AS schema, c.relname AS name, c.relkind AS kind FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND n.nspname NOT LIKE 'pg_toast%' ORDER BY 1,2",
            "columns": "SELECT * FROM information_schema.columns WHERE table_schema NOT IN ('pg_catalog','information_schema') ORDER BY table_schema,table_name,ordinal_position",
            "constraints": "SELECT n.nspname AS schema, c.conname AS name, c.contype AS type, c.conrelid::regclass::text AS relation, pg_get_constraintdef(c.oid) AS definition FROM pg_constraint c JOIN pg_namespace n ON n.oid=c.connamespace WHERE n.nspname NOT IN ('pg_catalog','information_schema') ORDER BY 1,2",
            "triggers": "SELECT n.nspname AS schema, c.relname AS relation, t.tgname AS name, t.tgenabled AS enabled, pg_get_triggerdef(t.oid) AS definition FROM pg_trigger t JOIN pg_class c ON c.oid=t.tgrelid JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname NOT IN ('pg_catalog','information_schema') ORDER BY 1,2,3",
            "functions": "SELECT n.nspname AS schema, p.proname AS name, pg_get_function_identity_arguments(p.oid) AS arguments, pg_get_functiondef(p.oid) AS definition FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND p.prokind='f' ORDER BY 1,2,3",
            "sequences": "SELECT * FROM pg_sequences WHERE schemaname NOT IN ('pg_catalog','information_schema') ORDER BY schemaname,sequencename",
            "indexes": "SELECT * FROM pg_indexes WHERE schemaname NOT IN ('pg_catalog','information_schema') ORDER BY schemaname,tablename,indexname",
            "views": "SELECT table_schema,table_name,view_definition FROM information_schema.views WHERE table_schema NOT IN ('pg_catalog','information_schema') ORDER BY 1,2",
            "types": "SELECT n.nspname AS schema,t.typname AS name,t.typtype AS kind,format_type(t.typbasetype,t.typtypmod) AS base FROM pg_type t JOIN pg_namespace n ON n.oid=t.typnamespace WHERE n.nspname NOT IN ('pg_catalog','information_schema','pg_toast') ORDER BY 1,2",
        }
        for name in sorted(names - {"postgres", "fixture_owner"}):
            catalog = {field: self.rows(name, query) for field, query in queries.items()}
            table_names = {row["name"] for row in catalog["relations"] if row["schema"] == "public"}
            if "database_version_logs" not in table_names:
                raise RuntimeError(f"Native database {name} has no version evidence")
            catalog["version_records"] = self.rows(
                name, "SELECT * FROM database_version_logs ORDER BY run_status_timestamp"
            )
            if not catalog["version_records"] or any(
                row["run_status"] != "SUCCESS" for row in catalog["version_records"]
            ):
                raise RuntimeError(f"Native database {name} has incomplete migration evidence")
            dump = self.execute(
                "db",
                [
                    "pg_dump",
                    "-h",
                    "/tmp",
                    "-U",
                    "fixture_owner",
                    "--schema-only",
                    "--no-owner",
                    "--no-privileges",
                    name,
                ],
            )
            (evidence / f"{name}.schema.sql").write_text(dump.stdout)
            schema["databases"][name] = catalog
        write_json(evidence / "schema.json", schema)

        native_tables = {
            row["name"]
            for row in schema["databases"]["openbis_prod"]["relations"]
            if row["schema"] == "public"
        }
        behavior_tables = {
            "scripts",
            "property_types",
            "sample_types",
            "experiment_types",
            "data_set_types",
            "material_types",
            "data_types",
            "sample_type_property_types",
            "experiment_type_property_types",
            "data_set_type_property_types",
            "material_type_property_types",
            "data_stores",
            "role_assignments",
        }
        behavior = {
            name: self.rows("openbis_prod", f'SELECT * FROM "{name}"')
            for name in sorted(behavior_tables & native_tables)
        }
        stores = behavior.get("data_stores", [])
        if {row["code"] for row in stores} != {"DSS1", "AFS"}:
            raise RuntimeError("DSS and AFS registration evidence is missing")
        if len({row["uuid"] for row in stores}) != 1 or not stores[0]["uuid"]:
            raise RuntimeError("DSS and AFS storage UUIDs do not agree")
        token = self.login()
        self.rpc("logout", [token])
        bad_login = self.rpc("login", ["fixture_admin", secrets.token_urlsafe(32)])
        if bad_login is not None:
            raise RuntimeError("Native authentication accepted an incorrect password")
        behavior["authentication"] = {
            "provider": "file-authentication-service",
            "valid_login": True,
            "logout": True,
            "incorrect_password_rejected": True,
            "scope": "Native fixture only; first native login bootstraps its administrator. OpenMIS must not inherit that behavior.",
        }
        behavior["core_plugins"] = (
            self.root / "installed/servers/core-plugins/core-plugins.properties"
        ).read_text()
        behavior["coverage"] = (
            "Installed schema, constraints, sequences, triggers, configured scripts/types and native authentication observations. Seeded lifecycle observations, when available, are recorded separately."
        )
        write_json(evidence / "oracle.json", redact_evidence(behavior, self.secret_values))

        roots = [
            "content",
            "installed/datastore_commandqueue",
            "installed/data/dss-cache",
            "installed/servers/openBIS-server/jetty/logs/transaction-logs",
        ]
        entries = []
        for relative in roots:
            base = self.root / relative
            if not base.is_dir():
                raise RuntimeError(f"Native storage/journal root missing: {relative}")
            for path in [base, *sorted(base.rglob("*"))]:
                item = {
                    "path": path.relative_to(self.root).as_posix(),
                    "kind": "directory" if path.is_dir() else "file",
                }
                if path.is_symlink():
                    item = {
                        "path": path.relative_to(self.root).as_posix(),
                        "kind": "symlink",
                        "target": os.readlink(path),
                    }
                elif path.is_file():
                    item.update(bytes=path.stat().st_size, sha256=digest(path))
                entries.append(item)
        write_json(
            evidence / "storage.json",
            {
                "native_mount": self.mount,
                "roots": roots,
                "entries": entries,
                "configured": {
                    "dss_root": "content",
                    "shared_store": "content/store",
                    "incoming_share": "1",
                    "afs_write_ahead_log": "content/transactions",
                    "as_transaction_log": roots[-1],
                },
            },
        )
        self.collect_logs()
        manifest = {
            "release": "7.0.0",
            "source_commit": None,
            "release_bundle_sha256": RELEASE_SHA256,
            "installer_jar_sha256": self.runtime["installer_jar"]["sha256"],
            "observed_build": build,
            "recorded_at": datetime.now(UTC).isoformat(),
            "native_services_started": True,
            "services": services,
            "runtime_manifest_sha256": digest(self.config["runtime_manifest"]),
            "source_manifest_sha256": digest(self.config["source_manifest"]),
            "images": {name: self.runtime[name]["image"] for name in ("java", "postgresql")},
            "database_versions": {
                name: sorted({row["db_version"] for row in catalog["version_records"]})
                for name, catalog in schema["databases"].items()
            },
            "schema_manifest": "evidence/schema.json",
            "storage_manifest": "evidence/storage.json",
            "oracle_observations": "evidence/oracle.json",
            "namespace_mode": self.config["namespace_mode"],
            "compatibility_certified": False,
            "remaining": [
                "Production ownership and writer-fencing verification",
                "OpenMIS behavior and complete differential acceptance",
            ],
        }
        seed_path = evidence / "seed-progress.json"
        if seed_path.is_file():
            seed = json.loads(seed_path.read_text())
            manifest["seed_observations"] = "evidence/seed-progress.json"
            manifest["seed_state"] = seed["state"]
            manifest["seed_cases"] = sorted(seed["cases"])
        else:
            manifest["seed_state"] = "not_attempted"
        if manifest["seed_state"] != "complete":
            manifest["remaining"].insert(0, "T012 complete seeded lifecycle observations")
        manifest, snapshot, fields = retain_observation(self.root, manifest)
        report = self.config["manifest_path"]
        report.parent.mkdir(parents=True, exist_ok=True)
        canonical = dict(manifest)
        for field in fields:
            canonical[field] = os.path.relpath(self.root / manifest[field], report.parent)
        canonical["fixture_manifest"] = os.path.relpath(snapshot / "manifest.json", report.parent)
        write_json(report, canonical)
        print(
            f"Native reference inspected: {len(schema['databases'])} databases; manifest: {self.root / 'manifest.json'}",
            flush=True,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("prepare", "inspect", "seed"))
    parser.add_argument("--config", required=True, type=Path)
    parser.add_argument("--profile", default="acceptance")
    args = parser.parse_args()
    fixture = None
    try:
        fixture = Fixture(load_config(args.config))
        if args.action == "prepare":
            fixture.prepare()
        elif args.action == "seed":
            oracle = globals().get("NativeOracle")
            definition = globals().get("NATIVE_SEED_DEFINITION")
            if oracle is None or definition is None:
                raise ValueError(
                    "Use xtask fixture seed to load the pinned seed profile and oracle"
                )
            oracle(fixture, json.loads(definition)).run(args.profile)
        else:
            fixture.inspect()
    except (
        OSError,
        ValueError,
        KeyError,
        TypeError,
        RuntimeError,
        subprocess.SubprocessError,
    ) as error:
        if fixture is not None:
            fixture.collect_logs()
        detail = redact(str(error), fixture.secret_values if fixture else [])
        parser.exit(
            1, f"Native fixture failed: {detail}\nNo compatibility acceptance was produced.\n"
        )


if __name__ == "__main__":
    main()
