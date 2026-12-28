"""Measured physical handovers of the actual patched Java/Rust fixture writers."""

import json
import subprocess
from copy import deepcopy
from pathlib import Path

from compatibility_cycles import Cycles, template_for
from compatibility_fixture import private
from compatibility_generation import configure_writer
from compatibility_handover import launch_legacy, start_legacy
from compatibility_writer_probes import Probes, sql
from native_fixture import digest, write_json


class Session:
    def __init__(self, reference, settings, executable, profile, observation, evidence, target):
        self.reference, self.settings, self.executable, self.evidence = (
            reference,
            settings,
            executable,
            evidence,
        )
        self.target, self.events, self.record, self.incoming = target, [], None, None
        self.cycles = Cycles(reference, settings, executable, profile, observation, evidence)
        self.source = "legacy" if target == "openmis" else "openmis"
        if self.source == "legacy":
            self.config = self.cycles.legacy_configuration()
        else:
            writer = self.cycles.enter_rust()
            self.config = template_for(
                reference,
                Path(settings["retirement_template"]),
                profile,
                observation,
                writer["epoch"],
            )
            config = json.loads(Path(writer["settings"]).read_text())
            self.config["physical"]["control"] = dict(
                config["control"],
                url_file=str(Path(writer["settings"]).parent / "control-runtime-host.url"),
            )
            for database in self.config["physical"]["databases"]:
                database["retired_roles"] = [f"fixture_openmis_{writer['epoch']}"]
            self.config["physical"]["workers"] = [
                {
                    "resource": "rust-mutation",
                    "container_id": writer["id"],
                    "kind": "mutation",
                    "writable_roots": [],
                    "readonly_files": writer["readonly_files"],
                    "storage": None,
                }
            ]
        self.epoch = self.config["physical"]["epoch"]
        self.role = f"fixture_{'legacy' if self.source == 'legacy' else 'openmis'}_{self.epoch}"
        self.probes = Probes(
            reference, self.epoch, self.role, Path(settings["fencing_probe"]), evidence
        )
        self.config["physical"]["workers"].extend(self.probes.workers)
        self.config["fixture_preparation"] = str(reference.root / "preparation.json")
        self.config["compatibility_report_id"] = f"native-handover-{self.epoch}"
        self.check_initial_writer = sql(
            reference,
            self.role,
            "UPDATE spaces SET description=description WHERE false;",
            check=True,
        ).returncode
        self.event("initial")

    def state(self):
        metadata = json.loads(Path(self.settings["control_manifest"]).read_text())
        database = self.config["physical"]["control"]["database"]
        result = self.reference.engine(
            [
                "exec",
                "--interactive",
                "--user",
                "999:999",
                metadata["container_name"],
                "psql",
                "-X",
                "-At",
                "-v",
                "ON_ERROR_STOP=1",
                "-h",
                metadata["native_mount"] + "/socket",
                "-p",
                str(metadata["port"]),
                "-U",
                "control_admin",
                "-d",
                database,
            ],
            input_text="BEGIN READ ONLY; SELECT row_to_json(i) FROM (SELECT active_family,epoch,mode,admission_open FROM openmis_control.installation WHERE singleton) i; COMMIT;",
        )
        return next(json.loads(line) for line in result.stdout.splitlines() if line.startswith("{"))

    def families(self):
        roles = self.reference.rows(
            "postgres",
            "SELECT rolname FROM pg_roles WHERE rolcanlogin AND rolname ~ '^fixture_(legacy|openmis)_[0-9]+$' ORDER BY rolname",
        )
        return sorted({"openmis" if "_openmis_" in r["rolname"] else "legacy" for r in roles})

    def event(self, state):
        families = self.families()
        if len(families) > 1:
            raise ValueError("Two native application writer families became active")
        event = {
            "sequence": len(self.events) + 1,
            "state": state,
            "writable_families": families,
            "control": self.state(),
        }
        self.events.append(event)
        write_json(self.evidence / "transitions.json", self.events)
        return event

    def call(self, label, action, *, expected=True, target=None):
        selected = deepcopy(self.config)
        selected["action"] = action
        selected["handover_id"] = self.record["id"] if self.record else None
        selected["physical"]["report"] = str(self.evidence / (label + ".json"))
        path = self.evidence / (label + "-settings.json")
        private(path, json.dumps(selected, indent=2) + "\n")
        result = subprocess.run(
            [
                str(self.executable),
                "handover",
                "--operator-config",
                str(path),
                "--target",
                "openbis-7.0.0",
                "--to",
                target or self.target,
                "--fixture-only",
            ],
            capture_output=True,
            text=True,
            timeout=180,
        )
        (self.evidence / (label + ".log")).write_text(result.stdout + result.stderr)
        report = json.loads(Path(selected["physical"]["report"]).read_text())
        if report["handover"]:
            self.record = report["handover"]
        if (result.returncode == 0) != expected:
            raise ValueError(
                f"Unexpected native handover outcome: {label}; inspect its operator report"
            )
        if expected and report["status"] != "verified_transition":
            raise ValueError("A successful handover process lacked a verified transition")
        self.event(label)
        return report

    def activate(self, *, target=None):
        target = target or self.target
        candidate = not json.loads(Path(self.config["profile"]).read_text())["acceptance"]
        if candidate:
            # The production path must reject a candidate without receipts.
            self.call("production-qualification-gate", "activate", expected=False, target=target)
            if not any(
                "acceptance-evidence" in reason for reason in self.record["blocking_reasons"]
            ):
                raise ValueError(
                    "The candidate was blocked for reasons other than missing acceptance"
                )
            self.call("candidate-fixture-transition", "activate_candidate_fixture", target=target)
        else:
            # A separate post-suite run may use the actual aggregated US1 receipts.
            # It must pass the ordinary activation path, without the fixture gate.
            self.call("qualified-core-transition", "activate", target=target)
        checks = self.record["verified_checks"]
        if checks["assessment"]["state"] != (
            "unqualified_candidate_fixture" if candidate else "compatible"
        ) or checks["assessment"]["certified_capabilities"] != (
            [] if candidate else ["native.records"]
        ):
            raise ValueError("The transition issued an incorrect qualification scope")
        if (
            not checks.get("settled")
            or not checks.get("retired_workers")
            or len(checks.get("database_fences", {})) != 3
        ):
            raise ValueError("The incoming generation lacks complete physical retirement proofs")
        epoch = self.record["new_epoch"]
        if epoch != self.epoch + 1:
            raise ValueError("The handover reused a writer generation")
        if target == "legacy":
            self.incoming = start_legacy(self.reference, epoch=epoch, prepare_only=True)
        else:
            binding = self.reference.root / f"private/generation-{epoch}"
            binding.mkdir(mode=0o700)
            previous = Path(self.config["physical"]["control"]["url_file"]).parent
            for name in ("control-runtime.url", "control-runtime-host.url"):
                private(binding / name, (previous / name).read_text())
            control = dict(self.config["physical"]["control"], url_file="control-runtime.url")
            self.incoming = configure_writer(
                self.reference,
                self.executable,
                binding,
                control,
                epoch=epoch,
                default_datastore=self.settings["default_datastore"],
            )
        role = f"fixture_{'legacy' if target == 'legacy' else 'openmis'}_{epoch}"
        sql(
            self.reference,
            role,
            "UPDATE spaces SET description=description WHERE false;",
            check=True,
        )
        state = self.state()
        if (
            state["epoch"] != epoch
            or state["active_family"] != ("openbis" if target == "legacy" else "openmis")
            or self.families() != [target]
        ):
            raise ValueError("The incoming role and actual control owner disagree")
        event = self.event("enabled")
        event.update(
            {
                field: "verified"
                for field in (
                    "sql_fence",
                    "filesystem_fence",
                    "queues_settled",
                    "journals_settled",
                    "prepared_settled",
                )
            }
        )
        event.update(fenced_generation=self.epoch, incoming_generation=epoch)
        write_json(self.evidence / "transitions.json", self.events)
        return target

    def cleanup(self):
        if self.incoming is None:
            # Only called after the negative case's operator has removed its own
            # test obstruction and freshly verified the original generation.
            start_legacy(self.reference, epoch=self.epoch + 1)
        elif "workers" in self.incoming:
            launch_legacy(self.reference, self.incoming)
        else:
            self.cycles.epoch = self.incoming["epoch"]
            self.cycles.enter_legacy(self.incoming)


def run(case, target, reference, settings, executable, profile, observation, evidence, preserve):
    session = Session(reference, settings, executable, profile, observation, evidence, target)
    from compatibility_handover_faults import blocked, interrupted

    if case.startswith("handover-blocked-"):
        return blocked(session, case, preserve)
    if case.startswith("handover-interrupted-"):
        return interrupted(session, case, preserve)
    if case != "handover-writer-exclusion":
        raise ValueError("Unsupported handover case")
    before = preserve()
    session.call("admission-stopped", "request")
    session.call("outgoing-retired", "verify")
    probes, sessions_after = session.probes.assert_excluded(session.config["physical"]["workers"])
    original_profile = session.config["profile"]
    mismatched = json.loads(Path(original_profile).read_text())
    candidate = not mismatched["acceptance"]
    if candidate:
        # Even the unqualified fixture path must reject a different artifact.
        mismatched["artifacts"]["server_sha256"] = "0" * 64
        mismatched["required_services"]["as"] = "0" * 64
        mismatch_path = evidence / "wrong-artifact-profile.json"
        write_json(mismatch_path, mismatched)
        session.config["profile"] = str(mismatch_path)
        session.call("candidate-artifact-gate", "activate_candidate_fixture", expected=False)
        if not any(
            "artifact" in reason or "service" in reason
            for reason in session.record["blocking_reasons"]
        ):
            raise ValueError(
                "The fixture activation gate failed without artifact mismatch evidence"
            )
        session.config["profile"] = original_profile
    owner = session.activate()
    after = preserve()
    if any(
        before[field] != after[field]
        for field in ("schema", "research_content", "files", "history")
    ):
        raise ValueError("The physical handover changed native research state")
    report = {
        "before": before,
        "after": after,
        "owner_after": owner,
        "transitions": session.events,
        "retired_processes": session.config["physical"]["workers"],
        "residual_sessions_before": session.probes.sessions,
        "residual_sessions_after": sessions_after,
        "probes": probes,
        "derived_search": "invalidated"
        if session.record["verified_checks"].get("derived_search_invalidated")
        else "unverified",
        "candidate_fixture": candidate,
        "production_qualification_gate": "blocked as required"
        if candidate
        else "passed with aggregated US1 receipts",
        "controller_receipt": session.record,
        "controller_activation": True,
        "scope": "Actual physical retirement and ownership transition of a disposable fixture. Candidate transitions issue no qualification; qualified transitions use separately aggregated US1 receipts.",
    }
    write_json(evidence / "measured-handover.json", report)
    session.cleanup()
    report["measured_handover_sha256"] = digest(evidence / "measured-handover.json")
    return report
