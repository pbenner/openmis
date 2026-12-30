"""Physical retirement of the measured cycle's explicitly scoped fixture writers."""

import json
import subprocess
import time
from copy import deepcopy
from pathlib import Path

from compatibility_fixture import private, properties
from compatibility_generation import native_role
from native_fixture import digest, write_json


def start_storage_probe(reference, epoch, probe):
    """Launch an actual isolated stale-descriptor probe for physical retirement."""
    root = reference.root
    probe_root = root / f"content/cycle-fence-{epoch}"
    probe_root.mkdir(mode=0o700)
    args = [
        "run",
        "--detach",
        "--name",
        f"{reference.prefix}-storage-{epoch}",
        "--cgroups",
        "disabled",
        "--network",
        "none",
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
        "openmis.role=storage",
    ]
    for path in reference.runtime_roots():
        args.extend(["--volume", f"{path}:{path}"])
    args.extend(["--volume", f"{probe}:{probe}:ro"])
    if reference.config["namespace_mode"] == "single-id-namespace":
        args.extend(["--user", "0:0"])
    else:
        args.extend(["--userns", "keep-id:uid=65534,gid=65534", "--user", "65534:65534"])
    args.extend(["--entrypoint", str(probe), reference.runtime["java"]["image"], str(probe_root)])
    probe_id = reference.engine(args).stdout.strip()
    for _ in range(100):
        if (probe_root / "ready").is_file():
            break
        time.sleep(0.1)
    else:
        raise ValueError("The stale-descriptor fixture did not become ready")
    if (probe_root / "held-file").read_bytes() != b"original":
        raise ValueError("Unexpected stale-descriptor fixture state")
    return {
        "resource": f"rust-storage-{epoch}",
        "container_id": probe_id,
        "kind": "storage",
        "writable_roots": [str(p) for p in reference.runtime_roots()],
        "readonly_files": [str(probe)],
        "storage": None,
    }, probe_root


def retire_rust(reference, worker, template, executable, probe):
    epoch = worker["epoch"]
    root = reference.root
    output = root / f"evidence/retire-rust-{epoch}.json"
    config = deepcopy(json.loads(template.read_text()))
    config.update(action="retire", handover_id=None)
    if public := worker.get("public_handover"):
        config.update(
            handover_id=public["id"], compatibility_report_id=public["compatibility_report_id"]
        )
    physical = config["physical"]
    physical.update(epoch=epoch, report=str(output))
    physical["control"] = {
        "url_file": str(Path(worker["settings"]).parent / "control-runtime-host.url"),
        "database": json.loads(Path(worker["settings"]).read_text())["control"]["database"],
        "role": "fixture_runtime",
    }
    for database in physical["databases"]:
        database["connection"]["url_file"] = str(
            template.parent / database["connection"]["url_file"]
        )
        database["retired_roles"] = [f"fixture_openmis_{epoch}"]
    for name in ("profile", "observation"):
        config[name] = str((template.parent / config[name]).resolve())
    for name in ("pre-commit", "pre-staging", "rpc-incoming", "staging"):
        config["drains"].append(
            {
                "resource": "share-" + name,
                "kind": "transfer",
                "path": str(root / "content/store/1" / name),
                "native_command_queue": False,
            }
        )
    storage, probe_root = start_storage_probe(reference, epoch, probe)
    probe_id = storage["container_id"]
    physical["workers"] = [
        {
            "resource": f"rust-mutation-{epoch}",
            "container_id": worker["id"],
            "kind": "mutation",
            "writable_roots": [],
            "readonly_files": worker["readonly_files"],
            "storage": None,
        },
        storage,
        *worker.get("storage_workers", []),
    ]
    selected = root / f"private/retire-rust-{epoch}.json"
    private(selected, json.dumps(config, indent=2) + "\n")
    subprocess.run(
        [
            str(executable),
            "handover",
            "--operator-config",
            str(selected),
            "--target",
            "openbis-7.0.0",
            "--to",
            "legacy",
            "--fixture-only",
        ],
        check=True,
    )
    # Releasing the retired descendant must no longer be able to append its bytes.
    (probe_root / "release").write_text("release\n")
    for identity in (
        worker["id"],
        probe_id,
        *(w["container_id"] for w in worker.get("storage_workers", [])),
    ):
        if reference.engine(["container", "exists", identity], check=False).returncode == 0:
            raise ValueError("A retired cycle container still exists")
    if (probe_root / "held-file").read_bytes() != b"original":
        raise ValueError("A retired descendant retained write access")
    receipt = json.loads(output.read_text())
    if receipt["status"] != "verified_transition":
        raise ValueError("The cycle retirement did not verify")
    write_json(
        root / f"evidence/retire-rust-{epoch}-scope.json",
        {
            "fixture_only": True,
            "compatibility_certified": False,
            "controller_activation": False,
            "retirement": str(output),
            "retirement_sha256": digest(output),
            "probe_executable_sha256": digest(probe),
            "stale_descriptor_unchanged": True,
            "removed_workers": [worker["id"], probe_id],
        },
    )
    return receipt


def start_legacy(reference, *, epoch, prepare_only=False):
    """Provision the next isolated oracle generation after physical retirement.

    This is test fixture setup, not an operator-controller activation receipt.
    """
    role, password = native_role(reference, epoch, family="legacy")
    reference.operator(
        "postgres",
        f"CREATE DATABASE {role} OWNER fixture_owner; "
        f"REVOKE CONNECT ON DATABASE {role} FROM PUBLIC; "
        f"GRANT CONNECT ON DATABASE {role} TO {role};",
    )
    servers = reference.root / "installed/servers"
    values = {}
    for prefix in ("database", "messages-database"):
        for key, value in {
            "owner": role,
            "owner-password": password,
            "admin-user": role,
            "admin-password": password,
        }.items():
            values[f"{prefix}.{key}"] = value
    properties(servers / "openBIS-server/jetty/etc/service.properties", values)
    properties(
        servers / "datastore_server/etc/service.properties",
        {
            "path-info-db.owner": role,
            "path-info-db.password": password,
            "path-info-db.adminUser": role,
            "path-info-db.adminPassword": password,
        },
    )
    receipt = {
        "fixture_only": True,
        "compatibility_certified": False,
        "controller_activation": False,
        "epoch": epoch,
        "role": role,
        "state": "starting",
        "workers": [],
    }
    output = reference.root / f"evidence/generation-{epoch}-java.json"
    write_json(output, receipt)
    if prepare_only:
        return receipt
    return launch_legacy(reference, receipt)


def launch_legacy(reference, receipt):
    epoch = receipt["epoch"]
    output = reference.root / f"evidence/generation-{epoch}-java.json"
    for family in ("as", "dss", "afs"):
        identity = reference.launch_java(family, reference.prefix, epoch)
        receipt["workers"].append(
            {
                "resource": "native-" + family,
                "container_id": identity,
                "kind": "storage",
                "writable_roots": [str(p) for p in reference.runtime_roots()],
                "readonly_files": [str(reference.root / f"start-{family}.sh")],
                "storage": None,
            }
        )
        write_json(output, receipt)
        print(f"Waiting for native {family} generation {epoch}", flush=True)
        reference.wait_ready(family)
    token = reference.login()
    reference.rpc("logout", [token])
    receipt["state"] = "java-ready"
    write_json(output, receipt)
    return receipt
