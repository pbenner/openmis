"""Explicit generation bindings and isolated Rust process for native fixture tests."""

import json
import re
import secrets
import shutil
from pathlib import Path
from urllib.parse import quote

from compatibility_fixture import private
from native_fixture import digest, write_json


def native_role(reference, epoch, *, family="openmis"):
    if not isinstance(epoch, int) or epoch < 2 or family not in ("openmis", "legacy"):
        raise ValueError("A fresh positive incoming generation is required")
    preparation = json.loads((reference.root / "preparation.json").read_text())
    if (
        preparation.get("database_copy") != "physical-basebackup"
        or preparation.get("installation") != reference.prefix
    ):
        raise ValueError("Only the explicitly prepared physical-copy fixture may receive a writer")
    roles = reference.rows(
        "postgres",
        "SELECT rolname,rolcanlogin FROM pg_roles WHERE rolname='fixture_owner' OR rolname ~ '^fixture_(legacy|openmis)_[0-9]+$' ORDER BY rolname",
    )
    if not roles or any(row["rolcanlogin"] for row in roles):
        raise ValueError("The outgoing native generation has not been fenced")
    sessions = reference.rows(
        "postgres",
        "SELECT pid FROM pg_stat_activity WHERE (usename='fixture_owner' OR usename ~ '^fixture_(legacy|openmis)_[0-9]+$') AND backend_type <> 'logical replication launcher'",
    )
    prepared = reference.rows(
        "postgres",
        "SELECT gid FROM pg_prepared_xacts WHERE database IN ('openbis_prod','messages_prod','pathinfo_prod')",
    )
    if sessions or prepared:
        raise ValueError("Outgoing native sessions or prepared transactions remain unsettled")
    running = reference.engine(
        ["ps", "--filter", "label=openmis.installation=" + reference.prefix, "--format", "{{.ID}}"]
    )
    if running.stdout.strip():
        raise ValueError("An outgoing application worker is still running")
    role = f"fixture_{family}_{epoch}"
    password = secrets.token_urlsafe(32)
    reference.secret_values.append(password)
    private(reference.root / "private" / f"{role}-password", password + "\n")
    reference.operator(
        "postgres",
        f"CREATE ROLE {role} LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD '{password}'; GRANT {role} TO fixture_recovery WITH INHERIT FALSE,SET TRUE,ADMIN FALSE;",
    )
    for database in ("openbis_prod", "messages_prod", "pathinfo_prod"):
        reference.operator(
            database,
            f"GRANT CONNECT ON DATABASE {database} TO {role}; GRANT USAGE ON SCHEMA public TO {role}; GRANT SELECT,INSERT,UPDATE,DELETE ON ALL TABLES IN SCHEMA public TO {role}; GRANT USAGE,SELECT ON ALL SEQUENCES IN SCHEMA public TO {role}; GRANT EXECUTE ON ALL FUNCTIONS IN SCHEMA public TO {role}; GRANT EXECUTE ON FUNCTION pg_control_system() TO {role};",
        )
    return role, password


def prepare_writer(reference, control_manifest, worker, *, epoch, default_datastore):
    binding_root, control = control_binding(reference, control_manifest, worker, epoch=epoch)
    return configure_writer(
        reference, worker, binding_root, control, epoch=epoch, default_datastore=default_datastore
    )


def configure_writer(reference, worker, binding_root, control, *, epoch, default_datastore):
    role, password = native_role(reference, epoch)
    readers = json.loads((reference.root / "private/generation-passwords.json").read_text())
    system_identifier = reference.rows(
        "postgres", "SELECT system_identifier::text AS identity FROM pg_control_system()"
    )[0]["identity"]
    participants = []
    for label, database in (
        ("main", "openbis_prod"),
        ("messages", "messages_prod"),
        ("pathinfo", "pathinfo_prod"),
    ):
        private(
            binding_root / f"{label}-write.url", endpoint(role, password, database, 5432) + "\n"
        )
        private(
            binding_root / f"{label}-read.url",
            endpoint("fixture_reader", readers["reader"], database, 5432) + "\n",
        )
        participants.append(
            {
                "resource": "native-" + label,
                "connection": {
                    "url_file": f"{label}-write.url",
                    "database": database,
                    "role": role,
                },
                "system_identifier": system_identifier,
            }
        )
    properties = {}
    for line in (
        (reference.root / "installed/servers/openBIS-server/jetty/etc/service.properties")
        .read_text()
        .splitlines()
    ):
        if "=" in line and not line.lstrip().startswith(("#", "!")):
            key, value = line.split("=", 1)
            properties[key.strip()] = value.strip()

    def boolean(name):
        value = properties.get(name)
        if value not in ("true", "false"):
            raise ValueError(f"Native fixture setting is missing or unsupported: {name}")
        return value == "true"

    settings = {
        "control": control,
        "migration": None,
        "main": {"url_file": "main-read.url", "database": "openbis_prod", "role": "fixture_reader"},
        "installation": reference.prefix,
        "actor": "fixture_admin",
        "output": None,
        "mutation": {
            "epoch": epoch,
            "request": "/dev/shm/openmis-request.json",
            "participants": participants,
            "main_resource": "native-main",
            "messages_resource": "native-messages",
            "messages": {
                "url_file": "messages-read.url",
                "database": "messages_prod",
                "role": "fixture_reader",
            },
            "messages_system_identifier": system_identifier,
            "default_datastore": default_datastore,
            "project_level_authorization": boolean("authorization.project-level.enabled"),
            "continuous_sample_codes": boolean("create-continuous-sample-codes"),
            "datasets_without_collection": properties.get(
                "data-set-types-with-no-experiment-needed"
            ),
        },
    }
    return launch_writer(reference, worker, binding_root, settings, epoch=epoch)


def endpoint(role, password, database, port, *, socket=None):
    if not re.fullmatch(r"[a-z_][a-z0-9_]{0,62}", role) or not re.fullmatch(
        r"[a-z_][a-z0-9_]{0,62}", database
    ):
        raise ValueError("Invalid fixture database binding")
    suffix = "?sslmode=disable"
    if socket is not None:
        if not socket.is_absolute():
            raise ValueError("An absolute private database socket is required")
        suffix += "&host=" + quote(str(socket), safe="")
    return f"postgresql://{role}:{quote(password, safe='')}@127.0.0.1:{port}/{database}{suffix}"


def control_binding(reference, control_manifest, worker, *, epoch, family="openmis", label=None):
    """Initialize a separate test store; does not activate the operator ownership store."""
    import subprocess

    if family not in ("openmis", "openbis"):
        raise ValueError("Invalid fixture generation family")
    if label is not None and not re.fullmatch(r"[a-z][a-z0-9_]{0,40}", label):
        raise ValueError("Invalid fixture binding label")
    binding_name = f"generation-{epoch}" + ("-" + label if label else "")
    metadata = json.loads(control_manifest.read_text())
    if metadata["network"] != "container:" + reference.prefix + "-db":
        raise ValueError("Control fixture is outside the copied native network")
    root = Path(metadata["root"])
    binding_root = reference.root / "private" / binding_name
    binding_root.mkdir(mode=0o700)
    for name in ("runtime", "migration"):
        password = (root / f"private/{name}-password").read_text().strip()
        role = metadata[f"{name}_role"]
        value = endpoint(
            role,
            password,
            metadata["control_database"],
            metadata["port"],
            socket=Path(metadata["host_socket"]),
        )
        private(binding_root / f"control-{name}-host.url", value + "\n")
        private(
            binding_root / f"control-{name}.url",
            endpoint(role, password, metadata["control_database"], metadata["port"]) + "\n",
        )

    def connection(name, host=True):
        return {
            "url_file": f"control-{name}{'-host' if host else ''}.url",
            "database": metadata["control_database"],
            "role": metadata[f"{name}_role"],
        }

    config = {
        "control": connection("runtime"),
        "migration": connection("migration"),
        "main": {
            "url_file": "../main-read.url",
            "database": "openbis_prod",
            "role": "fixture_reader",
        },
        "installation": reference.prefix,
        "actor": "fixture_admin",
        "output": str(reference.root / "evidence" / (binding_name + "-initialized.json")),
    }
    private(binding_root / "initialize.json", json.dumps(config, indent=2) + "\n")
    subprocess.run(
        [
            str(worker),
            "compatibility-worker",
            "--settings",
            str(binding_root / "initialize.json"),
            "--action",
            "initialize",
        ],
        check=True,
    )
    # This fixture setup is a controlled ownership state for exercising native
    # mutations. It is not a successful controller activation or acceptance receipt.
    updated = reference.engine(
        [
            "exec",
            "--interactive",
            "--user",
            "999:999",
            metadata["container_name"],
            "psql",
            "-X",
            "-v",
            "ON_ERROR_STOP=1",
            "-h",
            metadata["native_mount"] + "/socket",
            "-p",
            str(metadata["port"]),
            "-U",
            "control_admin",
            "-d",
            metadata["control_database"],
        ],
        input_text=f"UPDATE openmis_control.installation SET active_family='{family}',mode='{'enabled' if family == 'openmis' else 'read_only'}',epoch={epoch},admission_open={'true' if family == 'openmis' else 'false'} WHERE singleton AND active_family='openbis' AND epoch=0;",
    )
    if updated.stdout.strip() != "UPDATE 1":
        raise ValueError("Controlled generation setup did not match the initial fixture state")
    scope = {
        "fixture_only": True,
        "compatibility_certified": False,
        "controller_activation": False,
        "control_manifest": str(control_manifest),
        "installation": reference.prefix,
        "epoch": epoch,
        "family": family,
        "purpose": "Controlled generation state for native mutation differential tests after physical retirement; operator ownership store is separate.",
    }
    write_json(reference.root / "evidence" / (binding_name + "-test-scope.json"), scope)
    return binding_root, connection("runtime", host=False)


def launch_writer(reference, worker, binding_root, settings, *, epoch):
    """No host writable mounts: requests/results use only private container IPC."""
    executable = binding_root / "xtask"
    with worker.open("rb") as source, executable.open("xb") as destination:
        shutil.copyfileobj(source, destination, 1_048_576)
    executable.chmod(0o700)
    worker = executable
    config = binding_root / "worker.json"
    private(config, json.dumps(settings, indent=2) + "\n")
    files = [config, worker]
    for value in [
        settings["control"],
        settings["main"],
        settings["mutation"]["messages"],
        *(p["connection"] for p in settings["mutation"]["participants"]),
    ]:
        path = (binding_root / value["url_file"]).resolve()
        if path not in files:
            files.append(path)
    args = [
        "run",
        "--detach",
        "--name",
        f"{reference.prefix}-rust-{epoch}",
        "--cgroups",
        "disabled",
        "--network",
        "container:" + reference.prefix + "-db",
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
        "openmis.installation=" + reference.prefix,
        "--label",
        f"openmis.epoch={epoch}",
        "--label",
        "openmis.role=mutation",
    ]
    # Exact same paths allow private settings to resolve without machine-specific
    # rewrite rules. Only individual regular files are exposed, never directories.
    for path in files:
        args.extend(["--volume", f"{path}:{path}:ro"])
    if reference.config["namespace_mode"] == "single-id-namespace":
        args.extend(["--user", "0:0"])
    else:
        args.extend(["--userns", "keep-id:uid=65534,gid=65534", "--user", "65534:65534"])
    args.extend(["--entrypoint", "/bin/sleep", reference.runtime["java"]["image"], "infinity"])
    worker_id = reference.engine(args).stdout.strip()
    record = {
        "id": worker_id,
        "epoch": epoch,
        "kind": "mutation",
        "readonly_files": [str(p) for p in files],
        "writable_roots": [],
        "settings": str(config),
        "worker": str(worker),
        "executable_sha256": digest(worker),
    }
    write_json(reference.root / f"evidence/generation-{epoch}-worker.json", record)
    return record


def command(reference, worker, request, evidence):
    if evidence.exists() or not evidence.is_absolute():
        raise ValueError("A fresh command evidence path is required")
    request_evidence = evidence.with_name(evidence.stem + "-request.json")
    if request_evidence.exists():
        if json.loads(request_evidence.read_text()) != request:
            raise ValueError("A prior fixture request has different intent")
    else:
        write_json(request_evidence, request)
    settings = json.loads(Path(worker["settings"]).read_text())
    observed = reference.engine(
        ["exec", worker["id"], "sha256sum", worker["worker"]]
    ).stdout.split()[0]
    if observed != worker["executable_sha256"]:
        raise ValueError("The running fixture executable differs from its captured generation")
    request_path = settings["mutation"]["request"]
    if request_path != "/dev/shm/openmis-request.json":
        raise ValueError("Unexpected private fixture request path")
    reference.engine(
        [
            "exec",
            "--interactive",
            worker["id"],
            "/bin/sh",
            "-c",
            "umask 077; cat > /dev/shm/openmis-request.json",
        ],
        input_text=json.dumps(request),
    )
    result = reference.engine(
        [
            "exec",
            worker["id"],
            worker["worker"],
            "compatibility-worker",
            "--settings",
            worker["settings"],
            "--action",
            "mutate",
        ]
    )
    value = json.loads(result.stdout)
    if value.get("format") != "openmis.native-command-observation/1":
        raise ValueError("Unexpected fixture command result")
    value["worker_id"] = worker["id"]
    value["executable_sha256"] = worker["executable_sha256"]
    write_json(evidence, value)
    return value


def read_snapshot(reference, worker, output):
    import subprocess

    if not output.is_absolute() or output.exists():
        raise ValueError("A fresh read observation path is required")
    base = Path(worker["settings"]).parent
    settings = json.loads(Path(worker["settings"]).read_text())
    settings["project_level_authorization"] = settings.pop("mutation")[
        "project_level_authorization"
    ]
    settings["control"]["url_file"] = "control-runtime-host.url"
    settings["main"]["url_file"] = str(reference.root / "private/main-read.url")
    settings["output"] = str(output)
    config = base / ("read-" + output.name)
    private(config, json.dumps(settings, indent=2) + "\n")
    subprocess.run(
        [
            worker.get("executable_snapshot", worker["worker"]),
            "compatibility-worker",
            "--settings",
            str(config),
            "--action",
            "snapshot",
        ],
        check=True,
    )
    return json.loads(output.read_text())
