"""Preserved, reversible obstructions in the private native handover fixture."""

from copy import deepcopy
from pathlib import Path

from compatibility_writer_probes import sql
from native_fixture import digest, write_json


class Obstruction:
    def __init__(self, session, kind):
        self.session, self.kind = session, kind
        self.original = deepcopy(session.config)
        reference = session.reference
        self.name = f"openmis_pending_{session.epoch}"
        self.path = None
        self.rogue = None
        if kind == "prepared-transaction":
            sql(
                reference,
                session.role,
                f"BEGIN; UPDATE spaces SET description=description WHERE false; PREPARE TRANSACTION '{self.name}';",
                check=True,
            )
        elif kind in ("filesystem-journal", "file-transfer"):
            root = reference.root / "content" / self.name
            root.mkdir(mode=0o700)
            self.path = root / "unresolved"
            self.path.write_bytes(b"pending native fixture work; do not discard")
            session.config["drains"].append(
                {
                    "resource": self.name,
                    "kind": "journal" if kind == "filesystem-journal" else "transfer",
                    "path": str(root),
                    "native_command_queue": False,
                }
            )
        elif kind == "message-queue":
            reference.operator(
                "messages_prod",
                f"WITH pending AS (INSERT INTO messages(id,type,description) VALUES(nextval('messages_id_seq'),'openmis-fixture-pending','{self.name}') RETURNING id) INSERT INTO last_seen_messages(id,consumer_id,last_seen_message_id) SELECT nextval('last_seen_messages_id_seq'),'{self.name}',id-1 FROM pending;",
            )
        elif kind == "unknown-mutator":
            root = reference.root / "content"
            self.rogue = reference.engine(
                [
                    "run",
                    "--detach",
                    "--cgroups",
                    "disabled",
                    "--network",
                    "none",
                    "--volume",
                    f"{root}:{root}",
                    "--entrypoint",
                    "/bin/sleep",
                    reference.runtime["java"]["image"],
                    "infinity",
                ]
            ).stdout.strip()
        elif kind == "sql-fence-failed":
            for db in session.config["physical"]["databases"]:
                label = db["resource"].removeprefix("native-")
                db["connection"].update(
                    role="fixture_reader",
                    url_file=str(reference.root / "private" / (label + "-read.url")),
                )
        elif kind == "filesystem-fence-failed":
            session.config["physical"]["workers"][0]["readonly_files"].append(
                str(Path(session.settings["fencing_probe"]))
            )
        else:
            raise ValueError("Unknown handover obstruction")

    def observe(self):
        reference = self.session.reference
        if self.kind == "prepared-transaction":
            value = reference.rows(
                "postgres",
                f"SELECT gid,owner,database,prepared FROM pg_prepared_xacts WHERE gid='{self.name}'",
            )
        elif self.path:
            value = {
                "path": str(self.path),
                "sha256": digest(self.path),
                "size": self.path.stat().st_size,
            }
        elif self.kind == "message-queue":
            value = {
                "consumer": reference.rows(
                    "messages_prod",
                    f"SELECT * FROM last_seen_messages WHERE consumer_id='{self.name}'",
                ),
                "pending_message": reference.rows(
                    "messages_prod",
                    f"SELECT * FROM messages WHERE description='{self.name}' AND type='openmis-fixture-pending'",
                ),
            }
            if (
                len(value["consumer"]) != 1
                or len(value["pending_message"]) != 1
                or value["consumer"][0]["last_seen_message_id"] >= value["pending_message"][0]["id"]
            ):
                raise ValueError("The native message consumer has no pending test message")
        elif self.rogue:
            value = {
                "id": self.rogue,
                "exists": reference.engine(
                    ["container", "exists", self.rogue], check=False
                ).returncode
                == 0,
            }
        elif self.kind == "sql-fence-failed":
            value = reference.rows(
                "postgres",
                "SELECT rolname,rolsuper,rolcreaterole FROM pg_roles WHERE rolname='fixture_reader'",
            )
        else:
            value = {
                "unmounted_file": self.session.config["physical"]["workers"][0]["readonly_files"][
                    -1
                ],
                "sha256": digest(Path(self.session.settings["fencing_probe"])),
            }
        if not value:
            raise ValueError("The negative handover obstruction is absent")
        return {self.kind: value}

    def cleanup(self):
        reference = self.session.reference
        if self.kind == "prepared-transaction":
            reference.operator("openbis_prod", f"ROLLBACK PREPARED '{self.name}'")
        elif self.path:
            # Only the exact file created by this negative test is removed.
            self.path.unlink()
        elif self.kind == "message-queue":
            reference.operator(
                "messages_prod",
                f"BEGIN; DELETE FROM last_seen_messages WHERE consumer_id='{self.name}'; DELETE FROM messages WHERE description='{self.name}' AND type='openmis-fixture-pending'; COMMIT;",
            )
        elif self.rogue:
            reference.engine(["rm", "--force", self.rogue])
        # A failed fixture configuration is immutable in its durable handover.
        # Restore only its operator inputs, retaining the registered inventory
        # for ordinary faults. A fresh reversal re-enrolls invalid inventories.
        if self.kind == "sql-fence-failed":
            self.session.config["physical"]["databases"] = self.original["physical"]["databases"]


def incoming_denied(session, label):
    role = f"fixture_{'openmis' if session.target == 'openmis' else 'legacy'}_{session.epoch + 1}"
    result = sql(session.reference, role, "UPDATE spaces SET description=description WHERE false;")
    if result.returncode == 0:
        raise ValueError("An incoming credential wrote before handover verification")
    evidence = {
        "role": role,
        "exit_code": result.returncode,
        "error": session.reference.sanitize(result.stderr),
    }
    write_json(session.evidence / (label + ".json"), evidence)
    return evidence


def blocked(session, case, preserve):
    obstruction = Obstruction(session, case.removeprefix("handover-blocked-"))
    before = preserve()
    before["unresolved_participants"] = obstruction.observe()
    write_json(session.evidence / "preservation-before.json", before)
    session.call("unsettled-transfer", "verify", expected=False)
    denied = incoming_denied(session, "incoming-blocked")
    after = preserve()
    after["unresolved_participants"] = obstruction.observe()
    write_json(session.evidence / "preservation-after.json", after)
    state = session.state()
    if (
        state["admission_open"]
        or state["mode"] != "blocked"
        or state["epoch"] != session.epoch
        or state["active_family"] != "openbis"
        or before != after
    ):
        raise ValueError("An unsettled handover transferred ownership or changed pending work")
    report = {
        "before": before,
        "after": after,
        "admission": "blocked",
        "ownership_transferred": False,
        "incoming_write_succeeded": False,
        "incoming_probe": denied,
        "blocker": obstruction.kind,
        "transitions": deepcopy(session.events),
        "controller_receipt": deepcopy(session.record),
    }
    write_json(session.evidence / "measured-blocker.json", report)
    obstruction.cleanup()
    # Invalid inventory faults require a fresh isolated control store for cleanup;
    # the failed store and its evidence remain untouched and blocked.
    if obstruction.kind == "filesystem-fence-failed":
        from compatibility_cycles import control_database
        from compatibility_generation import control_binding

        manifest = control_database(
            session.reference,
            Path(session.settings["control_manifest"]),
            session.epoch,
            label="negative_cleanup",
        )
        binding, control = control_binding(
            session.reference,
            manifest,
            session.executable,
            epoch=session.epoch,
            family="openbis",
            label="negative_cleanup",
        )
        session.config = deepcopy(obstruction.original)
        session.config["physical"]["control"] = dict(
            control, url_file=str(binding / "control-runtime-host.url")
        )
        session.config["compatibility_report_id"] += "-cleanup"
        session.record = None
    session.call("cleanup-after-obstruction", "verify")
    session.probes.assert_excluded(session.config["physical"]["workers"])
    session.cleanup()
    return report


def interrupted(session, case, preserve):
    phase = case.removeprefix("handover-interrupted-")
    actions = {
        "admission-stopped": "request",
        "database-fenced": "retire",
        "storage-fenced": "retire_storage_fixture",
        "before-enable": "verify",
    }
    if phase not in actions:
        raise ValueError("Unknown native handover interruption phase")
    before = preserve()
    session.call("interruption-" + phase, actions[phase], expected=phase != "storage-fenced")
    denied = incoming_denied(session, "incoming-interrupted")
    at_interruption = session.state()
    if at_interruption["admission_open"] or at_interruption["epoch"] != session.epoch:
        raise ValueError("An interrupted handover enabled incoming admission")
    session.call("abort-interrupted", "abort")
    old = deepcopy(session.record)
    session.record = None
    session.config["compatibility_report_id"] += "-reversal"
    session.call("reversal-request", "request", target=session.source)
    fresh = deepcopy(session.record)
    if any(key in fresh["verified_checks"] for key in ("database_fences", "settled", "assessment")):
        raise ValueError("A reversal reused prior retirement evidence")
    session.call("fresh-reversal-fences", "verify", target=session.source)
    session.probes.assert_excluded(session.config["physical"]["workers"])
    owner = session.activate(target=session.source)
    after = preserve()
    if any(
        before[field] != after[field]
        for field in ("schema", "research_content", "files", "history")
    ):
        raise ValueError("The interrupted handover changed native research state")
    report = {
        "before": before,
        "after": after,
        "transitions": session.events,
        "owner_after": owner,
        "at_interruption": {
            "admission": "blocked",
            "incoming_write_succeeded": False,
            "control": at_interruption,
            "incoming_probe": denied,
        },
        "reversal": {
            "reused_old_proof": False,
            "sql_fence": "verified",
            "filesystem_fence": "verified",
            "superseded": old,
            "new_request": fresh,
            "completed": session.record,
        },
        "candidate_fixture": True,
        "production_qualification_gate": "blocked as required",
        "controller_activation": True,
    }
    write_json(session.evidence / "measured-reversal.json", report)
    session.cleanup()
    return report
