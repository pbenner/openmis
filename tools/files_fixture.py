"""File scenarios use a real storage broker in the physically fenced generation."""

import json
import os
import shutil
import subprocess
import time
from copy import deepcopy
from pathlib import Path

from compatibility_fixture import private
from compatibility_preservation import snapshot
from compatibility_scenarios import connections, load
from files_cycles import FileCycles
from governance_fixture import GovernanceFixture
from native_fixture import digest, write_json


class FilesFixture(GovernanceFixture):
    cycle_type = FileCycles

    def __init__(self, settings, root):
        self.preservation_budget = settings.get(
            "preservation_max_total_file_bytes", settings["max_file_bytes"] * 4
        )
        if type(self.preservation_budget) is not int or not 1 <= self.preservation_budget < 2**63:
            raise ValueError("A positive bounded fixture preservation byte budget is required")
        super().__init__(settings, root)
        self.broker = None
        self.process = None
        self.service_number = 0
        self.storage_settings = None

    def preserve(self):
        return snapshot(
            self.reference,
            load(Path(self.settings["catalog_queries"])),
            role="fixture_reader",
            socket=self.reference.mount + "/socket",
            root=self.reference.root / "content",
            max_total_file_bytes=self.preservation_budget,
        )

    def prepare_review_store(self):
        if not hasattr(self, "review_database"):
            super().prepare_review_store()

    def start_broker(self):
        base = Path(self.writer["settings"]).parent
        original = connections(self.worker_settings, base)
        storage = deepcopy(
            self.storage_settings or load(Path(self.bindings["read_worker_settings"]))["storage"]
        )
        self.ipc = self.root / (
            "broker" if self.storage_settings is None else f"broker-{self.writer['epoch']}"
        )
        if self.ipc.exists():
            self.ipc = self.root / f"{self.ipc.name}-service-{self.service_number}"
        self.ipc.mkdir(mode=0o700)
        if self.storage_settings is None:
            private_storage = (
                self.reference.root / "content" / f"openmis-private-{self.writer['epoch']}"
            )
            private_storage.mkdir(mode=0o700)
            for label in ("state", "staging"):
                path = private_storage / label
                path.mkdir(mode=0o700)
                storage[label + "_root"] = str(path)
        storage.update(
            pathinfo=dict(storage["pathinfo"], url_file=str(base / "pathinfo-read.url")),
            pathinfo_resource="native-pathinfo",
            afs_datastore=self.settings["afs_datastore"],
            max_file_bytes=self.settings["max_file_bytes"],
            transfer_lifetime_seconds=self.settings["transfer_lifetime_seconds"],
        )
        self.storage_settings = deepcopy(storage)
        self.cycles.storage_roots = deepcopy(storage)
        self.broker_core = dict(
            self.core,
            control=original["control"],
            native_read=original["main"],
            records=self.record_settings(original),
            files=storage,
        )
        if self.settings.get("access_administration") is True:
            # Both API and fenced worker load this same explicit fixture mapping.
            # Issued test sessions do not claim LDAP credential authentication.
            self.access_identity = f"openmis_access_{self.writer['epoch']}"
            auth = self.ipc / "access-authentication.toml"
            text = (
                "origin = " + json.dumps(self.settings["browser_origin"]) + "\n"
                "project_authorization = " + str(self.core["project_authorization"]).lower() + "\n"
                'project_authorization_users = ".*"\n'
                '[[providers]]\nid = "controlled-access"\nlabel = "Controlled access sessions"\n'
                'kind = "ldap"\nendpoint = "ldap://127.0.0.1:1389"\n'
                "allow_loopback_plaintext = true\n"
            )
            for name in ("fixture_admin", "fixture_observer", self.access_identity):
                text += (
                    '[[bindings]]\nprovider_id = "controlled-access"\nsubject = '
                    + json.dumps(name)
                    + "\nnative_user_name = "
                    + json.dumps(name)
                    + "\n"
                )
            private(auth, text)
            self.broker_core["access_authentication"] = "/ipc/" + auth.name
            if self.settings.get("sdk_identity_provider") is True:
                self.broker_core["sdk_identity_provider"] = True
        files = {Path(p) for p in self.writer["readonly_files"]}
        files.add(base / "pathinfo-read.url")
        for directory in [self.settings["ui"], *self.settings["catalogs"]]:
            root = Path(directory)
            if not root.is_absolute() or root.is_symlink() or not root.is_dir():
                raise ValueError("Explicit fixture asset directories required")
            for path in root.rglob("*"):
                if path.is_symlink():
                    raise ValueError("Redirected fixture asset rejected")
                if path.is_file():
                    files.add(path)
        roots = [storage[k] for k in ("committed_root", "state_root", "staging_root")]
        if any(not Path(p).is_absolute() or Path(p).is_symlink() for p in roots):
            raise ValueError("Explicit native storage roots required")
        reference = self.reference
        args = [
            "run",
            "--detach",
            "--name",
            f"{reference.prefix}-files-{self.writer['epoch']}",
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
            f"openmis.epoch={self.writer['epoch']}",
            "--label",
            "openmis.role=storage",
        ]
        for path in sorted(files):
            if not path.is_file() or path.is_symlink():
                raise ValueError("Regular private broker inputs required")
            args.extend(["--volume", f"{path}:{path}:ro"])
        # Native publication renames staged trees atomically. One common mount
        # preserves that filesystem capability; separate bind mounts cannot be
        # renamed across, even when their backing device is the same.
        content = self.reference.root / "content"
        args.extend(["--volume", f"{content}:{content}"])
        args.extend(["--volume", f"{self.ipc}:/ipc"])
        if reference.config["namespace_mode"] == "single-id-namespace":
            args.extend(["--user", "0:0"])
        else:
            args.extend(["--userns", "keep-id:uid=65534,gid=65534", "--user", "65534:65534"])
        args.extend(["--entrypoint", "/bin/sleep", reference.runtime["java"]["image"], "infinity"])
        self.broker = reference.engine(args).stdout.strip()
        self.writer["storage_workers"] = [
            {
                "resource": storage["resource"],
                "container_id": self.broker,
                "kind": "storage",
                "writable_roots": [str(content), str(self.ipc)],
                "readonly_files": [str(p) for p in sorted(files)],
                "storage": {
                    "native": storage["committed_root"],
                    "state": storage["state_root"],
                    "staging": storage["staging_root"],
                },
            }
        ]
        write_json(
            self.root / f"storage-worker-{self.writer['epoch']}.json",
            self.writer["storage_workers"][0],
        )
        write_json(self.root / "storage-worker.json", self.writer["storage_workers"][0])

    def start(self):
        if self.broker is None:
            self.start_broker()
        number = self.service_number
        self.service_number += 1
        config = self.ipc / f"serve-{number}.json"
        ready = self.ipc / f"ready-{number}.json"
        work = f"/ipc/service-{number}"
        private(
            config,
            json.dumps(
                {
                    "format": "openmis.governance-worker/1",
                    "fixture_only": True,
                    "core": self.broker_core,
                    "action": {
                        "kind": "serve",
                        "session_lifetime_seconds": self.settings.get(
                            "session_lifetime_seconds", 1800
                        ),
                        **(
                            {"pool_metrics_file": work + "/load-pools.jsonl"}
                            if self.settings.get("load_metrics") is True
                            else {}
                        ),
                        **(
                            {"load_sessions": self.settings["load_sessions"]}
                            if "load_sessions" in self.settings
                            else {}
                        ),
                        **(
                            {"session_users": self.settings["session_users"]}
                            if "session_users" in self.settings
                            else {}
                        ),
                        **(
                            {"background_projection": self.settings["background_projection"]}
                            if "background_projection" in self.settings
                            else {}
                        ),
                        "bind": "127.0.0.1:0",
                        "socket": work + "/http.sock",
                        "origin": self.settings["browser_origin"],
                        "ui": self.settings["ui"],
                        "catalogs": self.settings["catalogs"],
                        "work_root": work,
                        "ready_file": f"/ipc/{ready.name}",
                    },
                }
            )
            + "\n",
        )
        environment = dict(os.environ, **self.reference.config["container_env"])
        with (self.root / f"service-{number}.log").open("xb") as log:
            self.process = subprocess.Popen(
                self.reference.config["container_command"]
                + [
                    "exec",
                    self.broker,
                    self.writer["worker"],
                    "governance-worker",
                    "--settings",
                    f"/ipc/{config.name}",
                ],
                stdin=subprocess.DEVNULL,
                stdout=log,
                stderr=subprocess.STDOUT,
                env=environment,
            )
        deadline = time.monotonic() + 120
        while not ready.exists():
            if self.process.poll() is not None:
                raise ValueError(
                    f"File service failed; inspect {self.root / f'service-{number}.log'}"
                )
            if time.monotonic() >= deadline:
                self.stop()
                raise ValueError("File fixture service startup deadline exceeded")
            time.sleep(0.1)
        self.ready = load(ready)
        self.ready["socket"] = str(self.ipc / f"service-{number}/http.sock")
        if self.ready.get("identity_provider") is not None:
            self.ready["identity_provider"]["socket"] = str(
                self.ipc / f"service-{number}/identity-provider.sock"
            )

    def stage_catalog(self, source):
        """Expose a fixture distribution update inside the existing broker mount.

        The broker's initial catalog files are immutable mounts. Its explicitly
        owned IPC directory is the only place to stage additional fixture inputs
        without changing the registered writer/container inventory.
        """
        source = Path(source)
        if (
            not source.is_absolute()
            or not source.is_relative_to(self.root)
            or not source.is_dir()
            or source.is_symlink()
            or any(p.is_symlink() for p in source.rglob("*"))
        ):
            raise ValueError("An owned regular fixture catalog is required")
        destination = self.ipc / "catalogs" / source.name
        destination.parent.mkdir(mode=0o700, exist_ok=True)
        shutil.copytree(source, destination)
        return "/ipc/catalogs/" + source.name

    def stop(self):
        if self.process is not None:
            if self.process.poll() is None and self.ready is not None:
                self.reference.engine(
                    ["exec", self.broker, "/bin/kill", "-TERM", str(self.ready["pid"])], check=False
                )
            try:
                self.process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                # The container, including every descendant, remains in the
                # fencing inventory even if its CLI process must be stopped.
                self.process.kill()
                self.process.wait(timeout=10)
            self.process = None
        self.ready = None

    def dispatch(self, operation_id, fault=None, *, resume_decided=False):
        if digest(Path(self.writer["worker"])) != self.writer["executable_sha256"]:
            raise ValueError("Generation executable changed")
        kind = self.rows(
            "SELECT kind FROM openmis_control.job WHERE id='"
            + operation_id.replace("'", "''")
            + "'"
        )
        if len(kind) != 1:
            raise ValueError("An exact queued operation is required")
        original = connections(self.worker_settings, Path(self.writer["settings"]).parent)
        settings = {
            "format": "openmis.governance-worker/1",
            "fixture_only": True,
            "core": self.broker_core,
            "action": {
                "kind": "dispatch",
                "participants": original["mutation"]["participants"],
                "main_resource": original["mutation"]["main_resource"],
                "operation_id": operation_id,
                "operation_kind": kind[0]["kind"],
                "fault": fault,
                "resume_decided": resume_decided,
            },
        }
        number = len(list(self.ipc.glob("dispatch-*.json")))
        evidence = self.root / f"dispatch-{self.writer['epoch']}-{number}"
        crash = self.ipc / f"crash-{number}.json"
        if fault is not None and fault.startswith(("files:", "collaboration:")):
            settings["action"]["crash_report"] = "/ipc/" + crash.name
        config = self.ipc / f"dispatch-{number}.json"
        private(config, json.dumps(settings) + "\n")
        result = self.reference.engine(
            [
                "exec",
                self.broker,
                self.writer["worker"],
                "governance-worker",
                "--settings",
                "/ipc/" + config.name,
            ],
            timeout=3600,
            check=False,
        )
        if settings["action"].get("crash_report") is not None:
            live = fault == "collaboration:live_after_decision"
            if (result.returncode == 0 if live else result.returncode != 86) or not crash.is_file():
                evidence.with_suffix(".stderr.log").write_text(result.stderr)
                raise ValueError("Native worker did not terminate at the requested crash point")
            value = load(crash)
            namespace, point = fault.split(":", 1)
            expected_format = (
                "openmis.file-crash/1" if namespace == "files" else "openmis.collaboration-crash/1"
            )
            if (
                value["operation_id"] != operation_id
                or value["requested_point"] != point
                or value.get("format") != expected_format
            ):
                raise ValueError("Native crash evidence identity mismatch")
            value.update(
                worker_terminated=True, dispatch_status="terminated", returncode=result.returncode
            )
            write_json(evidence.with_suffix(".json"), value)
            return value
        if result.returncode:
            evidence.with_suffix(".stderr.log").write_text(result.stderr)
            raise ValueError("File dispatcher failed; inspect its private stderr evidence")
        value = json.loads(result.stdout)
        write_json(evidence.with_suffix(".json"), value)
        return value

    def recovery_core(self, epoch):
        return dict(self.broker_core, epoch=epoch)

    def leave(self):
        super().leave()
        self.broker = None

    def execute_recovery(self, path):
        from files_recovery import execute

        return execute(self, path)

    def maintenance(self, now, *, expire=False, reclaim=False, expect_failure=False):
        number = len(list(self.ipc.glob("maintenance-*.json")))
        config = self.ipc / f"maintenance-{number}.json"
        private(
            config,
            json.dumps(
                {
                    "format": "openmis.governance-worker/1",
                    "fixture_only": True,
                    "core": self.broker_core,
                    "action": {
                        "kind": "file_maintenance",
                        "now": now,
                        "expire": expire,
                        "reclaim": reclaim,
                    },
                }
            )
            + "\n",
        )
        result = self.reference.engine(
            [
                "exec",
                self.broker,
                self.writer["worker"],
                "governance-worker",
                "--settings",
                "/ipc/" + config.name,
            ],
            check=False,
            timeout=180,
        )
        if expect_failure:
            assert result.returncode != 0, "Unfenced staging cleanup unexpectedly succeeded"
            (self.root / f"maintenance-{self.writer['epoch']}-{number}-rejected.log").write_text(
                result.stderr
            )
            return {"rejected": True, "returncode": result.returncode}
        if result.returncode:
            (self.root / f"maintenance-{number}-failed.log").write_text(result.stderr)
            raise ValueError("File fixture maintenance failed")
        value = json.loads(result.stdout)
        write_json(self.root / f"maintenance-{number}.json", value)
        return value
