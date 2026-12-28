"""Actual coordinator-process crash scenarios in disposable, explicit fixtures.

The Rust worker performs the protocol. This controller records PostgreSQL/filesystem
observations, kills the worker without unwinding, and invokes the real fencing CLI.
Native openBIS databases are observed only; scratch participants live elsewhere.
"""

import argparse
import hashlib
import json
import os
import re
import secrets
import subprocess
import time
from pathlib import Path
from urllib.parse import urlencode, urlsplit

from native_fixture import RELEASE_SHA256, Fixture, load_config

CASES = {
    "before-prepare",
    "after-first-prepare",
    "after-all-prepares",
    "after-decision",
    "after-first-resolution",
    "after-database-resolutions",
    "after-file-publication",
    "after-completion",
    "after-response-loss",
    "cancel-before-decision",
    "cancel-after-decision",
    "partial-publication-readers",
    "database-fence-denied",
    "storage-fence-denied",
    "participant-inaccessible",
    "ambiguous-prepared-resolution",
    "prepared-capacity",
    "idempotency-replicas-and-pruning",
    "stale-live-owner",
    "after-storage-before-image",
    "after-storage-after-image",
}


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def private_json(path, value):
    with path.open("x", encoding="utf-8") as file:
        path.chmod(0o600)
        json.dump(value, file, indent=2)
        file.flush()
        os.fsync(file.fileno())


def fingerprint(reference):
    result = {}
    for name in ("openbis_prod", "messages_prod", "pathinfo_prod"):
        dump = reference.execute(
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
        # pg_dump generates fresh psql restriction keys; they are not schema state.
        text = "\n".join(
            line
            for line in dump.stdout.splitlines()
            if not line.startswith(("\\restrict ", "\\unrestrict "))
        )
        result[name] = hashlib.sha256(text.encode()).hexdigest()
    return result


class Scenario:
    def __init__(self, args):
        self.args = args
        self.reference = Fixture(load_config(args.config))
        require(
            args.case in CASES,
            "Unknown recovery case; use the registered recovery test suite for all cases",
        )
        require(
            args.report.is_absolute() and not args.report.exists(),
            "Report must be a new absolute path",
        )
        require(
            args.worker.is_absolute() and args.worker.is_file(),
            "Explicit built Rust worker required",
        )
        self.run_id = os.environ.get("OPENMIS_RECOVERY_RUN_ID", "")
        require(
            re.fullmatch(r"recovery-[a-zA-Z0-9-]{1,100}", self.run_id),
            "A unique OPENMIS_RECOVERY_RUN_ID is required",
        )
        selected = Path(os.environ["OPENMIS_RECOVERY_CONTROL_MANIFEST"])
        require(selected.is_absolute(), "Control manifest must be absolute")
        self.metadata = json.loads(selected.read_text())
        m = self.metadata
        require(
            m["network"] == "container:" + self.reference.prefix + "-db"
            and m["port"] != 5432
            and m["image"] == self.reference.runtime["postgresql"]["image"],
            "Select the isolated private control cluster",
        )
        self.root = args.report.parent / "fixture"
        for protected in [
            self.reference.root,
            self.reference.config["pack_root"],
            self.reference.config["release_archive"],
            Path(m["root"]),
        ]:
            protected = protected.resolve()
            require(
                not self.root.resolve().is_relative_to(protected)
                and not protected.is_relative_to(self.root.resolve()),
                "Recovery output overlaps a protected reference or control fixture",
            )
        self.root.mkdir(mode=0o700)
        self.private = self.root / "private"
        self.private.mkdir(mode=0o700)
        self.storage = self.root / "storage"
        self.storage.mkdir(mode=0o700)
        for name in ("native", "state", "staging", "evidence"):
            (self.storage / name).mkdir(mode=0o700)
        (self.storage / "native/existing").write_bytes(b"original")
        self.unique = str(time.time_ns())
        self.database = "crash_control_" + self.unique
        self.old = "crash_old_" + self.unique
        self.principal = self.old
        if args.case == "idempotency-replicas-and-pruning":
            self.principal = self.reference.rows(
                "openbis_prod",
                "SELECT id::text AS id FROM persons WHERE user_id='fixture_observer'",
            )[0]["id"]
        self.recovery = "crash_recovery_" + self.unique
        self.alias = "crash_alias_" + self.unique
        self.installation = "crash-fixture-" + self.unique
        self.password = secrets.token_urlsafe(32)
        env_file = Path(m["control_test_configuration"])
        require(
            env_file.stat().st_mode & 0o077 == 0, "Private control configuration is not private"
        )
        self.env = dict(line.split("=", 1) for line in env_file.read_text().splitlines())
        self.admin_password = (Path(m["root"]) / "private/admin-password").read_text().strip()
        self.reference.secret_values.extend([self.password, self.admin_password])
        self.worker_config = None
        self.id = None
        self.operation_id = None
        self.before_schema = fingerprint(self.reference)

    def sql(self, database, text, *, rows=False):
        command = [
            "exec",
            "--interactive",
            "--user",
            "999:999",
            self.metadata["container_name"],
            "psql",
            "-X",
            "-v",
            "ON_ERROR_STOP=1",
            "-h",
            self.metadata["native_mount"] + "/socket",
            "-p",
            str(self.metadata["port"]),
            "-U",
            "control_admin",
            "-d",
            database,
            "-At",
        ]
        result = self.reference.engine(command, input_text=text)
        return json.loads(result.stdout) if rows else result.stdout

    def url(self, role, database, password, *, host=False):
        query = {"sslmode": "disable"}
        if host:
            query.update(host=self.metadata["host_socket"], port=str(self.metadata["port"]))
        return f"postgresql://{role}:{password}@127.0.0.1:{self.metadata['port']}/{database}?{urlencode(query)}"

    def control(self, prefix, *, host=False):
        parsed = urlsplit(self.env["OPENMIS_" + prefix + "_URL"])
        self.reference.secret_values.append(parsed.password)
        return {
            "url": self.url(parsed.username, self.database, parsed.password, host=host),
            "database": self.database,
            "role": parsed.username,
        }

    def settings(self, *, recovering=False):
        role = self.recovery if recovering else self.old
        return {
            "control": self.control("CONTROL_RUNTIME_TEST"),
            "databases": [
                {
                    "resource": "postgres-" + suffix,
                    "connection": {
                        "url": self.url(role, "participant_" + suffix.lower(), self.password),
                        "database": "participant_" + suffix.lower(),
                        "role": role,
                    },
                    "system_identifier": self.system_id,
                }
                for suffix in ("A", "B")
            ],
            "installation": self.installation,
            "epoch": 2 if recovering else 1,
            "root": "/case",
            "principal": self.principal,
            "record_id": self.old,
            "original_role": self.old,
            "key": "request-" + self.unique,
            "fault": self.args.case if not recovering else None,
            "operation_id": self.operation_id,
            "prepare_budget": self.prepare_budget,
            "native_access_url": None,
            "alias_url": None,
            "job_lease_seconds": (30 if recovering else 2)
            if self.args.case == "stale-live-owner"
            else None,
        }

    def container(self, action, settings, *, detached=False, expected_failure=False):
        path = self.private / (action + "-" + secrets.token_hex(4) + ".json")
        private_json(path, settings)
        name = f"openmis-crash-{self.unique}-{action}-{secrets.token_hex(3)}"
        command = [
            "run",
            "--detach",
            "--name",
            name,
            "--cgroups",
            "disabled",
            "--network",
            self.metadata["network"],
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
            "openmis.installation=" + self.installation,
            "--label",
            f"openmis.epoch={settings['epoch']}",
            "--label",
            "openmis.role=storage",
            "--volume",
            f"{self.storage}:/case",
            "--volume",
            f"{path}:/worker.json:ro",
            "--volume",
            f"{self.args.worker}:/worker:ro",
        ]
        if self.reference.config["namespace_mode"] == "single-id-namespace":
            command += ["--user", "0:0"]
        else:
            command += ["--userns", "keep-id:uid=65534,gid=65534", "--user", "65534:65534"]
        command += [
            "--entrypoint",
            "/worker",
            self.reference.runtime["java"]["image"],
            "recovery-worker",
            "--config",
            "/worker.json",
            "--action",
            action,
        ]
        result = self.reference.engine(command, timeout=30)
        identifier = result.stdout.strip()
        if detached:
            self.worker_config = path
            return identifier
        waited = self.reference.engine(["wait", identifier], timeout=35)
        logs = self.reference.engine(["logs", identifier], check=False)
        (self.root / (name + ".log")).write_text(logs.stdout + logs.stderr)
        require(
            (waited.stdout.strip() != "0") if expected_failure else (waited.stdout.strip() == "0"),
            f"Fixture {action} returned an unexpected outcome; inspect retained {name}.log",
        )
        self.reference.engine(["rm", identifier], timeout=15)
        return identifier

    def prepare(self):
        identity = self.sql(
            "postgres",
            "SELECT json_build_object('system_identifier',system_identifier::text,'server_major',current_setting('server_version_num')::int/10000,'prepare_budget',current_setting('max_prepared_transactions')::int,'prepared',(SELECT count(*) FROM pg_prepared_xacts)) FROM pg_control_system();",
            rows=True,
        )
        require(
            identity["server_major"] == 18
            and identity["prepared"] <= identity["prepare_budget"] - 2,
            "Fixture needs PostgreSQL 18 and two free prepared-transaction slots",
        )
        self.system_id = identity["system_identifier"]
        self.prepare_budget = identity["prepare_budget"]
        self.sql(
            "postgres",
            f"CREATE DATABASE {self.database} OWNER fixture_migrator; CREATE ROLE {self.old} LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD '{self.password}'; CREATE ROLE {self.recovery} LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD '{self.password}'; GRANT {self.old} TO {self.recovery} WITH INHERIT FALSE, SET TRUE, ADMIN FALSE;",
        )
        if self.args.case == "stale-live-owner":
            self.sql(
                "postgres",
                f"CREATE ROLE {self.alias} LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD '{self.password}'; GRANT {self.old} TO {self.alias} WITH INHERIT FALSE, SET TRUE, ADMIN FALSE; GRANT {self.alias} TO {self.recovery} WITH INHERIT FALSE, SET TRUE, ADMIN FALSE;",
            )
            (self.storage / "held-file").write_bytes(b"original")
        for database in ("participant_a", "participant_b"):
            self.sql(
                database,
                f"GRANT SELECT, INSERT, UPDATE ON public.fixture_counter TO {self.old}; GRANT EXECUTE ON FUNCTION pg_catalog.pg_control_system() TO {self.old}; INSERT INTO public.fixture_counter(id,amount) VALUES('{self.old}',0);",
            )
            if self.args.case == "stale-live-owner":
                self.sql(
                    database,
                    f"INSERT INTO public.fixture_counter(id,amount) VALUES('{self.old}-probe',0);",
                )
        config = self.settings()
        config["control"] = self.control("CONTROL_MIGRATION_TEST")
        self.container("initialize", config)
        self.container("register", self.settings())
        self.sql(
            self.database,
            "UPDATE openmis_control.installation SET mode='enabled',active_family='openmis',epoch=1 WHERE singleton;",
        )

    def observation(self):
        values = [
            self.sql(
                "participant_" + suffix,
                f"SELECT to_json(amount) FROM public.fixture_counter WHERE id='{self.old}';",
                rows=True,
            )
            for suffix in ("a", "b")
        ]
        operation = self.sql(
            self.database,
            f"SELECT coalesce((SELECT row_to_json(x) FROM (SELECT id,state,decision,allocated_ids,result_pruned,result_body IS NOT NULL AS response_present FROM openmis_control.operation WHERE principal='{self.principal}' AND operation_id='update_entity') x),'{{}}'::json);",
            rows=True,
        )
        prepared = self.sql(
            "postgres",
            f"SELECT coalesce(json_agg(gid ORDER BY gid),'[]'::json) FROM pg_prepared_xacts WHERE owner='{self.old}';",
            rows=True,
        )
        barriers = self.sql(
            self.database,
            "SELECT coalesce(json_agg(resource ORDER BY resource),'[]'::json) FROM openmis_control.publication_barrier;",
            rows=True,
        )
        declared = self.sql(
            self.database,
            "SELECT coalesce(json_agg(json_build_object('resource',resource,'transaction_id',transaction_id) ORDER BY resource),'[]'::json) FROM openmis_control.participant;",
            rows=True,
        )
        epoch = self.sql(
            self.database, "SELECT to_json(epoch) FROM openmis_control.installation;", rows=True
        )
        try:
            raw = (self.storage / "native/existing").read_bytes()
        except FileNotFoundError:
            raw = None
        require(raw in (None, b"original", b"replacement"), "Unexpected committed file bytes")
        events = self.events()
        return {
            "database_values": values,
            "file_version": raw.decode() if raw is not None else "unpublished",
            "state": operation.get("state"),
            "decision": operation.get("decision"),
            "prepared_transactions": prepared,
            "unresolved_prepared": prepared,
            "pending_publications": barriers,
            "barrier": "held" if barriers else "released",
            "epoch": epoch,
            "success_acknowledged": any(e["kind"] == "success-acknowledged" for e in events),
            "business_execution_count": sum(e["kind"] == "business-execution" for e in events),
            "operation": operation,
            "declared_participants": declared,
        }

    def events(self):
        path = self.storage / "evidence/events.jsonl"
        return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []

    def event(self, kind):
        with (self.storage / "evidence/events.jsonl").open("a") as file:
            file.write(json.dumps({"kind": kind, "source": "fixture-controller"}) + "\n")
            file.flush()
            os.fsync(file.fileno())

    def pause(self):
        self.id = self.container("mutate", self.settings(), detached=True)
        marker = self.storage / "evidence/fault.json"
        deadline = time.monotonic() + 30
        while not marker.exists():
            require(
                time.monotonic() < deadline,
                "Worker did not reach its fault point; inspect retained container",
            )
            state = json.loads(
                self.reference.engine(["inspect", "--format", "{{json .State}}", self.id]).stdout
            )
            if not state["Running"]:
                logs = self.reference.engine(["logs", self.id], check=False)
                (self.root / "worker-failure.log").write_text(logs.stdout + logs.stderr)
                raise RuntimeError("Worker exited before fault; see worker-failure.log")
            time.sleep(0.02)
        fault = json.loads(marker.read_text())
        self.operation_id = fault["operation_id"]
        return fault

    def fence(self):
        def connection_file(name, value):
            path = self.private / (name + ".url")
            with path.open("x") as file:
                path.chmod(0o600)
                file.write(value["url"])
            return {"url_file": str(path), "database": value["database"], "role": value["role"]}

        control = connection_file("fence-control", self.control("CONTROL_RUNTIME_TEST", host=True))
        databases = []
        for suffix in ("A", "B"):
            database = "participant_" + suffix.lower()
            connection = connection_file(
                "fence-" + suffix,
                {
                    "url": self.url("control_admin", database, self.admin_password, host=True),
                    "database": database,
                    "role": "control_admin",
                },
            )
            if self.args.case == "database-fence-denied":
                Path(connection["url_file"]).write_text(
                    self.url(self.old, database, self.password, host=True)
                )
                connection["role"] = self.old
            elif self.args.case == "participant-inaccessible":
                # This private socket/port is deliberately absent; the real driver
                # must reject unavailable evidence without advancing the epoch.
                Path(connection["url_file"]).write_text(
                    self.url("control_admin", database, self.admin_password, host=True).replace(
                        "port=" + str(self.metadata["port"]), "port=1"
                    )
                )
            databases.append(
                {
                    "resource": "postgres-" + suffix,
                    "connection": connection,
                    "system_identifier": self.system_id,
                    "retired_roles": [self.old, self.alias]
                    if self.args.case == "stale-live-owner"
                    else [self.old],
                    "recovery_role": self.recovery,
                }
            )
        config = {
            "installation": self.installation,
            "epoch": 1,
            "control": control,
            "databases": databases,
            "workers": [
                {
                    "resource": "storage-main",
                    "container_id": self.id,
                    "kind": "storage",
                    "writable_roots": [str(self.storage)],
                    "readonly_files": [str(self.args.worker), str(self.worker_config)],
                    "storage": {
                        name: str(self.storage / path)
                        for name, path in [
                            ("native", "native"),
                            ("state", "state"),
                            ("staging", "staging"),
                        ]
                    },
                }
            ],
            "engine": self.reference.config["container_command"],
            "engine_environment": self.reference.config["container_env"],
            "timeout_seconds": 15,
            "report": str(self.root / "fence-result.json"),
        }
        if self.args.case == "storage-fence-denied":
            # An omitted executable mount makes the driver's exact isolation
            # inventory unverifiable; no synthetic process proof is supplied.
            config["workers"][0]["readonly_files"] = [str(self.worker_config)]
        path = self.private / "fence.json"
        private_json(path, config)
        with (self.root / "fence.log").open("w") as log:
            result = subprocess.run(
                [self.args.worker, "fence", "--config", path],
                stdout=log,
                stderr=subprocess.STDOUT,
                timeout=60,
            )
        report = json.loads((self.root / "fence-result.json").read_text())
        if self.args.case in {
            "database-fence-denied",
            "storage-fence-denied",
            "participant-inaccessible",
        }:
            require(
                result.returncode != 0 and report["status"] == "incomplete",
                "Incomplete physical fencing was incorrectly accepted",
            )
            self.event("fence-incomplete")
            return report
        require(result.returncode == 0, "Physical fence failed; see retained fence.log")
        require(
            report["status"] == "fenced" and report["recovery_epoch"] == 2,
            "Fence did not advance ownership",
        )
        absent = self.reference.engine(["inspect", self.id], check=False)
        require(absent.returncode != 0, "Old immutable container remains accessible")
        with (self.storage / "evidence/events.jsonl").open("a") as file:
            for event in report["events"]:
                file.write(json.dumps(event) + "\n")
            file.flush()
            os.fsync(file.fileno())
        return report

    def run(self):
        self.prepare()
        if self.args.case == "prepared-capacity":
            return self.capacity()
        reader = None
        if self.args.case == "partial-publication-readers":
            self.container("bind", self.settings())
            config = self.settings()
            config["control"] = self.control("CONTROL_RUNTIME_TEST", host=True)
            config["root"] = str(self.storage)
            # The reader uses only the control connection and read-only file capability.
            for database in config["databases"]:
                database["connection"]["url"] = "unused-reader-connection"
            path = self.private / "reader.json"
            private_json(path, config)
            with (self.root / "reader.log").open("w") as log:
                reader = subprocess.Popen(
                    [self.args.worker, "recovery-worker", "--config", path, "--action", "readers"],
                    stdout=log,
                    stderr=subprocess.STDOUT,
                )
            self.wait_marker("reader-ready.json", reader)
        before = self.observation()
        fault = self.pause()
        replay_case = self.args.case == "idempotency-replicas-and-pruning"
        if replay_case:
            self.container("replay-audit", self.settings())
        cancellation = None
        if self.args.case.startswith("cancel-"):
            self.container("cancel", self.settings())
            cancellation = json.loads((self.storage / "evidence/cancellation.json").read_text())[
                "outcome"
            ]
        at_fault = self.observation()
        stale = None
        old_worker = None
        if self.args.case == "stale-live-owner":
            stale, old_worker = self.stale_before()
        if reader:
            (self.storage / "evidence/start-readers").touch(exist_ok=False)
            self.wait_marker("readers-during.json", reader)
        if stale is None:
            self.reference.engine(["kill", "--signal", "KILL", self.id])
            exit_code = self.reference.engine(["wait", self.id], timeout=15).stdout.strip()
            require(exit_code == "137", "Worker was not terminated by SIGKILL")
            fault["worker_terminated"] = True
            fault["exit_code"] = int(exit_code)
            self.event("worker-killed")
        ambiguous = self.args.case == "ambiguous-prepared-resolution"
        if ambiguous:
            gid = self.sql(
                "postgres",
                f"SELECT to_json(gid) FROM pg_prepared_xacts WHERE owner='{self.old}' AND database='participant_a';",
                rows=True,
            )
            require(
                re.fullmatch(r"[a-zA-Z0-9:_-]+", gid), "Unexpected fixture transaction identity"
            )
            self.sql("participant_a", f"ROLLBACK PREPARED '{gid}';")
            fault["injected_incident"] = "external-rollback-after-commit"
            self.event("external-rollback-injected")
        before_resolution = self.observation()
        fence = self.fence()
        stale_probes = None
        preserved = None
        if stale:
            stale_probes, preserved = self.stale_after(stale, at_fault)
            fault["worker_terminated"] = True
        if fence["status"] == "fenced":
            self.container("recover", self.settings(recovering=True), expected_failure=ambiguous)
            if ambiguous:
                require(
                    json.loads((self.storage / "evidence/recovery-failure.json").read_text())[
                        "error"
                    ]
                    == "Coordinator: UnknownOutcome",
                    "Contradictory native evidence did not remain unresolved",
                )
        if reader:
            (self.storage / "evidence/finish-readers").touch(exist_ok=False)
            require(reader.wait(timeout=15) == 0, "Pinned reader failed; inspect reader.log")
        if fence["status"] == "fenced" and not ambiguous:
            self.container("replay", self.settings(recovering=True))
            if replay_case:
                (self.storage / "evidence/replay.json").rename(
                    self.storage / "evidence/replay-first.json"
                )
                self.container("replay", self.settings(recovering=True))
                (self.storage / "evidence/replay.json").rename(
                    self.storage / "evidence/replay-second.json"
                )
                self.sql(
                    self.database,
                    f"UPDATE openmis_control.operation SET completed_at=clock_timestamp()-interval '8 days' WHERE id='{self.operation_id}';",
                )
                self.container("prune-replay", self.settings(recovering=True))
                access = self.settings(recovering=True)
                access["native_access_url"] = self.env["OPENMIS_LEGACY_REJECTION_TEST_URL"]
                self.container("access-audit", access)
        else:
            self.container("probe-admission", self.settings(recovering=ambiguous))
        after = self.observation()
        if fence["status"] == "incomplete" or ambiguous:
            after["automatic_rollback"] = (
                after["prepared_transactions"] != before_resolution["prepared_transactions"]
            )
            after["new_mutation_admission"] = json.loads(
                (self.storage / "evidence/admission.json").read_text()
            )["outcome"]
        decisions = self.sql(
            self.database,
            f"SELECT coalesce(json_agg(json_build_object('outcome',outcome,'epoch',fencing_epoch)),'[]'::json) FROM openmis_control.decision WHERE operation_id='{self.operation_id}';",
            rows=True,
        )
        after_schema = fingerprint(self.reference)
        require(
            self.before_schema == after_schema, "Native schema changed during isolated recovery"
        )
        events = [{"sequence": index + 1, **event} for index, event in enumerate(self.events())]
        report = {
            "format": "openmis.recovery-evidence/1",
            "run_id": self.run_id,
            "case": self.args.case,
            "reference_release": "7.0.0",
            "release_bundle_sha256": RELEASE_SHA256,
            "fixture_only": True,
            "native_schema_unchanged": True,
            "schema_fingerprints": {"before": self.before_schema, "after": after_schema},
            "participants": [
                {
                    "id": "postgres-" + s,
                    "kind": "postgresql",
                    "server_major": 18,
                    "system_identifier": self.system_id,
                }
                for s in ("A", "B")
            ]
            + [{"id": "storage-main", "kind": "posix", "root": str(self.storage)}],
            "operation_id": self.operation_id,
            "allocated_ids": after["operation"].get("allocated_ids"),
            "before": before,
            "at_fault": at_fault,
            "after": after,
            "fault": fault,
            "decisions": decisions,
            "events": events,
            "recovery": {
                "former_owner_fenced": fence["status"] == "fenced",
                "business_resubmissions": after["business_execution_count"]
                - at_fault["business_execution_count"],
            },
            "fencing": {
                "ownership_transferred": after["epoch"] != at_fault["epoch"],
                "status": fence["status"],
            },
            "replays": [json.loads((self.storage / "evidence/replay.json").read_text())]
            if (self.storage / "evidence/replay.json").exists()
            else [],
            "cancellation": cancellation,
        }
        if reader:
            report["reads_during_publication"] = json.loads(
                (self.storage / "evidence/readers-during.json").read_text()
            )
            report["download"] = json.loads(
                (self.storage / "evidence/reader-finished.json").read_text()
            )
        if replay_case:
            audit = json.loads((self.storage / "evidence/replay-audit.json").read_text())
            report.update(
                {key: value for key, value in audit.items() if key != "other_operation_id"}
            )
            report.update(json.loads((self.storage / "evidence/access-audit.json").read_text()))
            report["replays"] = [
                json.loads((self.storage / "evidence" / name).read_text())
                for name in ("replay-first.json", "replay-second.json", "replay.json")
            ]
            report["after_pruning"] = {
                "operation_id": after["operation"].get("id"),
                "result": "pruned"
                if after["operation"].get("result_pruned")
                and not after["operation"].get("response_present")
                else "retained",
                "business_execution_count": after["business_execution_count"],
                "tombstone_present": after["operation"].get("id") == self.operation_id,
            }
        if stale:
            report["old_worker"] = old_worker
            report["stale_owner_probes"] = stale_probes
            report["fencing"]["prepared_preserved_until_decision_resolution"] = preserved
            report["recovery_executor"] = {
                "resolved_original_owner_prepared": bool(at_fault["prepared_transactions"])
                and not after["prepared_transactions"]
                and after["database_values"] == [1, 1]
            }
            report["after"]["stale_owner_effects"] = sum(
                probe["persistent_effects"] for probe in stale_probes
            )
        private_json(self.args.report, report)
        print(f"Measured recovery evidence written for {self.args.case}.")

    def wait_marker(self, name, child):
        deadline = time.monotonic() + 20
        while not (self.storage / "evidence" / name).is_file():
            require(
                child.poll() is None and time.monotonic() < deadline,
                "Reader did not reach its checkpoint; inspect reader.log",
            )
            time.sleep(0.02)

    def stale_before(self):
        deadline = time.monotonic() + 10
        while not self.sql(
            self.database,
            "SELECT to_json(bool_and(lease_until<clock_timestamp())) FROM openmis_control.job;",
            rows=True,
        ):
            require(time.monotonic() < deadline, "Fixture job lease did not expire")
            time.sleep(0.02)
        state = json.loads(
            self.reference.engine(["inspect", "--format", "{{json .State}}", self.id]).stdout
        )
        require(state["Running"], "Old owner exited before lease expiry")
        self.container("lease-probe", self.settings())
        config = self.settings()
        config["control"] = self.control("CONTROL_RUNTIME_TEST", host=True)
        config["root"] = str(self.storage)
        for db in config["databases"]:
            db["connection"]["url"] = self.url(
                self.old, db["connection"]["database"], self.password, host=True
            )
        config["alias_url"] = self.url(self.alias, "participant_a", self.password, host=True)
        path = self.private / "stale-probes.json"
        private_json(path, config)
        gids = self.sql(
            "postgres",
            f"SELECT coalesce(json_agg(gid),'[]'::json) FROM pg_prepared_xacts WHERE owner='{self.old}' AND database='participant_a';",
            rows=True,
        )
        private_json(self.storage / "evidence/prepared-probes.json", gids)
        with (self.root / "stale-probes.log").open("w") as log:
            child = subprocess.Popen(
                [self.args.worker, "recovery-worker", "--config", path, "--action", "stale-probes"],
                stdout=log,
                stderr=subprocess.STDOUT,
            )
        self.wait_marker("stale-ready.json", child)
        return child, {
            "alive_after_lease_expiry": state["Running"],
            "owned_prepared_before_fence": bool(gids),
        }

    def stale_after(self, child, at_fault):
        (self.storage / "evidence/probe-stale").touch(exist_ok=False)
        require(
            child.wait(timeout=15) == 0,
            "Stale database probe retained access; inspect stale-probes.log",
        )
        probes = json.loads((self.storage / "evidence/stale-probes.json").read_text())
        for action, args in [
            (
                "storage-finalize",
                [
                    "exec",
                    self.id,
                    "/worker",
                    "recovery-worker",
                    "--config",
                    "/worker.json",
                    "--action",
                    "mutate",
                ],
            ),
            ("long-publication-resume", ["start", self.id]),
        ]:
            result = self.reference.engine(args, check=False)
            require(result.returncode != 0, "Retired immutable worker could resume")
            probes.append({"action": action, "outcome": "denied", "mechanism": "removed-container"})
        (self.storage / "evidence/release-stale").touch(exist_ok=False)
        held = (self.storage / "held-file").read_bytes()
        require(held == b"original", "Old open descriptor wrote after retirement")
        probes.append(
            {
                "action": "open-descriptor-write",
                "outcome": "denied",
                "mechanism": "private-process-namespace-terminated",
            }
        )
        amounts = [
            self.sql(
                "participant_" + s,
                f"SELECT to_json(amount) FROM public.fixture_counter WHERE id='{self.old}-probe';",
                rows=True,
            )
            for s in ("a", "b")
        ]
        observed = self.observation()
        effects = (
            sum(abs(v) for v in amounts)
            + int(held != b"original")
            + int(observed["database_values"] != at_fault["database_values"])
            + int(observed["file_version"] != at_fault["file_version"])
        )
        for probe in probes:
            probe["persistent_effects"] = effects
        preserved = observed["prepared_transactions"] == at_fault["prepared_transactions"]
        require(preserved and effects == 0, "Stale writer probes changed participants")
        return probes, preserved

    def capacity(self):
        before = self.observation()
        prepared = self.sql(
            "postgres", "SELECT to_json(count(*)) FROM pg_prepared_xacts;", rows=True
        )
        settings = self.settings()
        settings["prepare_budget"] = prepared + 1
        self.container("capacity", settings)
        after = self.observation()
        measured = json.loads((self.storage / "evidence/capacity.json").read_text())
        schema = fingerprint(self.reference)
        require(schema == self.before_schema, "Native schema changed during capacity rejection")
        effects = sum(
            abs(a - b)
            for a, b in zip(after["database_values"], before["database_values"], strict=True)
        ) + int(after["file_version"] != before["file_version"])
        report = {
            "format": "openmis.recovery-evidence/1",
            "run_id": self.run_id,
            "case": self.args.case,
            "reference_release": "7.0.0",
            "release_bundle_sha256": RELEASE_SHA256,
            "fixture_only": True,
            "native_schema_unchanged": schema == self.before_schema,
            "schema_fingerprints": {"before": self.before_schema, "after": schema},
            "participants": [
                {
                    "id": "postgres-" + s,
                    "kind": "postgresql",
                    "server_major": 18,
                    "system_identifier": self.system_id,
                }
                for s in ("A", "B")
            ]
            + [{"id": "storage-main", "kind": "posix", "root": str(self.storage)}],
            "before": before,
            "after": after,
            "capacity": {
                "limit": measured["limit"],
                "peak_prepared": max(
                    len(before["prepared_transactions"]), len(after["prepared_transactions"])
                ),
                "rejected_status": measured["status"],
                "rejected_operation_effects": effects,
                "fallback_independent_commits": sum(after["database_values"]),
                "global_prepared_before": prepared,
                "boundary": measured["boundary"],
            },
        }
        require(
            after["business_execution_count"] == 0 and not after["operation"],
            "Rejected admission ran business work",
        )
        private_json(self.args.report, report)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["run"])
    parser.add_argument("--config", type=Path, required=True)
    parser.add_argument("--case", required=True)
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("--worker", type=Path, required=True)
    args = parser.parse_args()
    try:
        Scenario(args).run()
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError, KeyError) as error:
        parser.exit(1, f"Recovery fixture failed: {error}\n")


if __name__ == "__main__":
    main()
