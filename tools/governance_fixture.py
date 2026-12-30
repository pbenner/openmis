"""Isolated governance services on a physically fenced native writer generation.

Source decisions are external controlled fixture inputs, never real approvals.
Only the existing generation container receives native mutation credentials.
"""

import json
import subprocess
import time
from copy import deepcopy
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

from compatibility_cycles import Cycles
from compatibility_fixture import CycleFixture, private
from compatibility_generation import endpoint
from compatibility_handover import start_legacy, start_storage_probe
from compatibility_preservation import snapshot
from compatibility_scenarios import connections, load
from native_fixture import digest, load_config, write_json


class GovernanceFixture:
    cycle_type = Cycles

    def __init__(self, settings, root):
        self.settings, self.root = settings, root
        self.bindings = load(Path(settings["native_bindings"]))
        self.reference = CycleFixture(load_config(Path(self.bindings["fixture_config"])))
        self.executable = Path(settings["executable"])
        self.server = None
        self.writer = None
        self.ready = None
        self.cycles = self.cycle_type(
            self.reference,
            self.bindings["cycles"],
            self.executable,
            Path(settings["profile"]),
            Path(settings["inspection"]),
            root,
        )

    def preserve(self):
        return snapshot(
            self.reference,
            load(Path(self.settings["catalog_queries"])),
            role="fixture_reader",
            socket=self.reference.mount + "/socket",
            root=self.reference.root / "content",
        )

    def control(self, query, *, database=None):
        """Fixture operator only: provision source truth, inspect independent evidence."""
        metadata = self.control_manifest
        return self.reference.engine(
            [
                "exec",
                "--interactive",
                "--user",
                "999:999",
                metadata["container_name"],
                "psql",
                "-X",
                "-qAt",
                "-v",
                "ON_ERROR_STOP=1",
                "-h",
                metadata["native_mount"] + "/socket",
                "-p",
                str(metadata["port"]),
                "-U",
                "control_admin",
                "-d",
                database or metadata["control_database"],
            ],
            input_text=query,
        ).stdout

    def rows(self, query):
        return json.loads(
            self.control("SELECT coalesce(json_agg(r),'[]'::json) FROM (" + query + ") r;")
        )

    def prepare_review_store(self):
        self.review_database = f"governance_reviews_{self.writer['epoch']}"
        self.control(
            f"CREATE DATABASE {self.review_database} OWNER fixture_migrator;", database="postgres"
        )
        self.control(
            """
            CREATE SCHEMA openmis_governance_fixture AUTHORIZATION fixture_migrator;
            REVOKE ALL ON SCHEMA openmis_governance_fixture FROM PUBLIC;
            CREATE TABLE openmis_governance_fixture.source_reviews (
                authority_id text NOT NULL,evidence_uri text NOT NULL,document text NOT NULL,
                PRIMARY KEY(authority_id,evidence_uri));
            CREATE TABLE openmis_governance_fixture.source_checks (
                authority_id text NOT NULL,candidate_revision text NOT NULL,
                evidence_uri text NOT NULL,outcome text NOT NULL);
            GRANT USAGE ON SCHEMA openmis_governance_fixture TO fixture_runtime;
            GRANT SELECT ON openmis_governance_fixture.source_reviews TO fixture_runtime;
            GRANT INSERT,SELECT ON openmis_governance_fixture.source_checks TO fixture_runtime;
        """,
            database=self.review_database,
        )

    def enter(self):
        self.writer = self.cycles.enter_rust()
        self.worker_settings = load(Path(self.writer["settings"]))
        base = Path(self.writer["settings"]).parent
        self.control_manifest = load(
            self.reference.root / "private" / f"generation-{self.writer['epoch']}-control.json"
        )
        self.prepare_review_store()
        core = {
            "installation": self.reference.prefix,
            "epoch": self.writer["epoch"],
            "control": dict(
                self.worker_settings["control"], url_file=str(base / "control-runtime-host.url")
            ),
            "review_database": self.review_database,
            "native_read": dict(
                self.worker_settings["main"],
                url_file=str(self.reference.root / "private/main-read.url"),
            ),
            "project_authorization": self.worker_settings["mutation"][
                "project_level_authorization"
            ],
            "authorities": self.settings["authorities"],
            "repositories": self.settings["repositories"],
        }
        self.core = core
        if self.settings.get("record_operations") is True:
            core["records"] = self.record_settings(self.worker_settings)
            core["records"]["messages"]["url_file"] = str(
                self.reference.root / "private/messages-read.url"
            )
        self.start()
        return self

    @staticmethod
    def record_settings(worker):
        return deepcopy(
            {
                key: worker["mutation"][key]
                for key in (
                    "main_resource",
                    "messages",
                    "messages_resource",
                    "messages_system_identifier",
                    "default_datastore",
                    "continuous_sample_codes",
                    "datasets_without_collection",
                )
            }
        )

    def start(self):
        number = len(list(self.root.glob("service-*.json")))
        config = self.root / f"service-{number}.json"
        ready = self.root / f"ready-{number}.json"
        settings = {
            "format": "openmis.governance-worker/1",
            "fixture_only": True,
            "core": self.core,
            "action": {
                "kind": "serve",
                "bind": "127.0.0.1:0",
                "origin": self.settings["browser_origin"],
                "ui": self.settings["ui"],
                "catalogs": self.settings["catalogs"],
                "work_root": str(self.root / f"service-work-{number}"),
                "ready_file": str(ready),
            },
        }
        private(config, json.dumps(settings) + "\n")
        with (self.root / f"service-{number}.log").open("xb") as log:
            self.server = subprocess.Popen(
                [str(self.executable), "governance-worker", "--settings", str(config)],
                stdin=subprocess.DEVNULL,
                stdout=log,
                stderr=subprocess.STDOUT,
            )
        deadline = time.monotonic() + 120
        while not ready.exists():
            if self.server.poll() is not None:
                raise ValueError(
                    f"Governance service failed; inspect {self.root / f'service-{number}.log'}"
                )
            if time.monotonic() >= deadline:
                self.stop()
                raise ValueError("Governance service startup deadline exceeded")
            time.sleep(0.1)
        self.ready = load(ready)

    def stop(self):
        if self.server is not None:
            self.server.terminate()
            try:
                self.server.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.server.kill()
                self.server.wait(timeout=10)
            self.server = None

    def dispatch(self, operation_id, fault=None, *, resume_decided=False):
        writer = self.writer
        if digest(Path(writer["worker"])) != writer["executable_sha256"]:
            raise ValueError("Generation executable changed")
        original = connections(self.worker_settings, Path(writer["settings"]).parent)
        core = dict(self.core, control=original["control"], native_read=original["main"])
        if "records" in core:
            kind = self.rows(
                "SELECT kind FROM openmis_control.job WHERE id='"
                + operation_id.replace("'", "''")
                + "'"
            )
            if len(kind) != 1:
                raise ValueError("An exact queued operation is required")
            if kind[0]["kind"] == "apply_model_preview":
                core.pop("records")
            else:
                core["records"] = self.record_settings(original)
        settings = {
            "format": "openmis.governance-worker/1",
            "fixture_only": True,
            "core": core,
            "action": {
                "kind": "dispatch",
                "participants": original["mutation"]["participants"],
                "main_resource": original["mutation"]["main_resource"],
                "operation_id": operation_id,
                "fault": fault,
                "resume_decided": resume_decided,
            },
        }
        self.reference.engine(
            [
                "exec",
                "--interactive",
                writer["id"],
                "/bin/sh",
                "-c",
                "umask 077; cat > /dev/shm/openmis-governance-settings.json",
            ],
            input_text=json.dumps(settings),
        )
        result = self.reference.engine(
            [
                "exec",
                writer["id"],
                writer["worker"],
                "governance-worker",
                "--settings",
                "/dev/shm/openmis-governance-settings.json",
            ]
        )
        value = json.loads(result.stdout)
        suffix = "-resume" if resume_decided else ""
        write_json(self.root / f"dispatch-{operation_id}{suffix}.json", value)
        return value

    def source(self, proposal, releases, **changes):
        """Operator-controlled external source artifact; not reachable from HTTP."""
        identities = {r["id"]: r["content_digest"] for r in releases}
        candidate = {
            "revision": proposal["candidate_revision"],
            "digest": proposal["candidate_digest"],
            "bases": [
                {"id": i, "content_digest": identities[i]}
                for i in sorted(proposal["base_schema_release_ids"])
            ],
        }
        uris = []
        for authority in self.settings["authorities"]:
            policy = authority["policy"]
            if policy["id"] not in proposal["authority_ids"]:
                continue
            uri = policy["repository"] + "/pull/1#pullrequestreview-1"
            record = {
                "format": "openmis.controlled-source-review/1",
                "repository": policy["repository"],
                "repository_id": policy["repository_id"],
                "policy_revision": policy["revision"],
                "candidate": candidate,
                "bundle": deepcopy(proposal["candidate_bundle"]),
                "reviewer": authority["maintainers"][0],
                "maintainer": True,
                "decision": "approved",
                "available": True,
                "revoked": False,
                "expires_at": int(time.time()) + 3600,
            }
            record.update(changes)
            values = [policy["id"], uri, json.dumps(record, separators=(",", ":"))]
            literals = ["'" + v.replace("'", "''") + "'" for v in values]
            self.control(
                "INSERT INTO openmis_governance_fixture.source_reviews VALUES("
                + ",".join(literals)
                + ") ON CONFLICT(authority_id,evidence_uri) "
                "DO UPDATE SET document=excluded.document;",
                database=self.review_database,
            )
            uris.append(uri)
        return uris

    def leave(self):
        self.stop()
        if self.writer is not None:
            pending = self.rows(
                "SELECT id,state FROM openmis_control.operation WHERE state NOT IN ('completed','failed','cancelled')"
            )
            jobs = self.rows(
                "SELECT id,state FROM openmis_control.job WHERE state IN ('queued','running','recovering')"
            )
            if pending or jobs:
                raise ValueError(
                    "Unresolved operations or jobs retain their writer generation; explicit completion or fenced recovery is required"
                )
            self.cycles.enter_legacy(self.writer)
            self.writer = None

    def recover_fenced(
        self, operation_id, *, storage=None, replay=False, reclaim_staging=False, observe=None
    ):
        """Retire the real container and SQL role before resolving an undecided intent."""
        self.stop()
        writer = self.writer
        kinds = self.rows(
            "SELECT kind FROM openmis_control.job WHERE id='"
            + operation_id.replace("'", "''")
            + "'"
        )
        if len(kinds) != 1:
            raise ValueError("An exact recovery job is required")
        template_path = Path(self.bindings["cycles"]["retirement_template"])
        physical = connections(load(template_path)["physical"], template_path.parent)
        attempt = len(list(self.root.glob("crash-fence*.json")))
        fence_path = self.root / f"crash-fence-{attempt}.json"
        physical.update(
            epoch=writer["epoch"],
            control=self.core["control"],
            report=str(fence_path),
        )
        if storage is None:
            storage, _ = start_storage_probe(
                self.reference, writer["epoch"], Path(self.bindings["cycles"]["fencing_probe"])
            )
        physical["workers"] = [
            {
                "resource": f"governance-mutation-{writer['epoch']}",
                "container_id": writer["id"],
                "kind": "mutation",
                "writable_roots": [],
                "readonly_files": writer["readonly_files"],
                "storage": None,
            },
            storage,
            *writer.get("storage_workers", []),
        ]
        roles = self.reference.rows(
            "postgres",
            "SELECT r.rolname FROM pg_auth_members m JOIN pg_roles r ON r.oid=m.roleid JOIN pg_roles member ON member.oid=m.member WHERE member.rolname='fixture_recovery' ORDER BY r.rolname",
        )
        retired = [r["rolname"] for r in roles]
        if f"fixture_openmis_{writer['epoch']}" not in retired:
            raise ValueError("The recovery account does not bind the interrupted generation")
        for database in physical["databases"]:
            database["retired_roles"] = retired
        config = self.root / f"crash-fence-settings-{attempt}.json"
        private(config, json.dumps(physical))
        subprocess.run(
            [str(self.executable), "fence", "--config", str(config)], check=True, timeout=180
        )
        fence = load(fence_path)
        if fence["status"] != "fenced":
            raise ValueError("Physical generation retirement remains incomplete")
        for worker in physical["workers"]:
            if (
                self.reference.engine(
                    ["container", "exists", worker["container_id"]], check=False
                ).returncode
                == 0
            ):
                raise ValueError("A retired recovery container still exists")
        probe_root = self.reference.root / f"content/cycle-fence-{writer['epoch']}"
        (probe_root / "release").write_text("release\n")
        if (probe_root / "held-file").read_bytes() != b"original":
            raise ValueError("Retired storage descendant retained write access")
        self.writer = None
        self.cycles.epoch = fence["recovery_epoch"]
        self.cycles.transitions.append(
            {
                "retired_family": "openmis",
                "epoch": writer["epoch"],
                "receipt": str(fence_path),
                "sha256": digest(fence_path),
                "controller_activation": False,
                "recovery_epoch": fence["recovery_epoch"],
            }
        )
        password = load(self.reference.root / "private/generation-passwords.json")["recovery"]
        reader = urlsplit((self.reference.root / "private/main-read.url").read_text().strip())
        socket = Path(parse_qs(reader.query)["host"][0])
        participants = []
        for database in physical["databases"]:
            path = self.root / (database["resource"] + "-recovery.url")
            private(
                path,
                endpoint(
                    database["recovery_role"],
                    password,
                    database["connection"]["database"],
                    5432,
                    socket=socket,
                )
                + "\n",
            )
            participants.append(
                {
                    "resource": database["resource"],
                    "system_identifier": database["system_identifier"],
                    "connection": {
                        "url_file": str(path),
                        "database": database["connection"]["database"],
                        "role": database["recovery_role"],
                    },
                }
            )
        settings = {
            "format": "openmis.governance-worker/1",
            "fixture_only": True,
            "core": self.recovery_core(fence["recovery_epoch"]),
            "action": {
                "kind": "recover",
                "participants": participants,
                "main_resource": self.worker_settings["mutation"]["main_resource"],
                "operation_id": operation_id,
                "operation_kind": kinds[0]["kind"],
                "cleanup_staging": reclaim_staging,
            },
        }
        path = self.root / "crash-recovery-settings.json"
        private(path, json.dumps(settings))
        process = self.execute_recovery(path)
        (self.root / "crash-recovery.log").write_text(process.stderr)
        process.check_returncode()
        result = json.loads(process.stdout)
        write_json(self.root / "crash-recovery.json", result)
        if result["pending_operations"]:
            raise ValueError("The recovery inventory is not settled")
        if replay:
            before_replay = self.preserve()
            repeated = self.execute_recovery(path)
            (self.root / "crash-recovery-replay.log").write_text(repeated.stderr)
            repeated.check_returncode()
            repeated = json.loads(repeated.stdout)
            after_replay = self.preserve()
            receipt_keys = ("operation_id", "receipt_state", "pending_operations", "recovery_epoch")
            if before_replay != after_replay or any(repeated[k] != result[k] for k in receipt_keys):
                raise ValueError("Recovery replay changed native state or its terminal receipt")
            write_json(self.root / "crash-recovery-replay.json", repeated)
            result["replay"] = {
                "operation_id": repeated["operation_id"],
                "duplicate_effects": 0,
                "native_before": before_replay,
                "native_after": after_replay,
            }
        if observe is not None:
            result["readback"] = observe(fence["recovery_epoch"])
        self.cycles.epoch += 1
        start_legacy(self.reference, epoch=self.cycles.epoch)
        return result

    def recovery_core(self, epoch):
        return dict(self.core, epoch=epoch)

    def execute_recovery(self, path):
        return subprocess.run(
            [str(self.executable), "governance-worker", "--settings", str(path)],
            timeout=180,
            capture_output=True,
            text=True,
        )

    def permission_fault(self, *, restore=False):
        original = connections(self.worker_settings, Path(self.writer["settings"]).parent)
        settings = {
            "format": "openmis.governance-worker/1",
            "fixture_only": True,
            "core": dict(self.core, control=original["control"], native_read=original["main"]),
            "action": {
                "kind": "permission_fault",
                "restore": restore,
                "connection": original["mutation"]["participants"][0]["connection"],
            },
        }
        self.reference.engine(
            [
                "exec",
                "--interactive",
                self.writer["id"],
                "/bin/sh",
                "-c",
                "umask 077; cat > /dev/shm/openmis-permission-fault.json",
            ],
            input_text=json.dumps(settings),
        )
        result = self.reference.engine(
            [
                "exec",
                self.writer["id"],
                self.writer["worker"],
                "governance-worker",
                "--settings",
                "/dev/shm/openmis-permission-fault.json",
            ]
        )
        return json.loads(result.stdout)
