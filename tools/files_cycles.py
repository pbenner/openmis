"""One control database across real handovers; no metadata copying or row resets.

Initial ownership is controlled fixture setup. Subsequent activations use the
controller's explicitly unqualified physical-copy candidate mode.
"""

import json
import subprocess
from pathlib import Path

from compatibility_cycles import Cycles
from compatibility_fixture import private
from compatibility_generation import configure_writer
from native_fixture import digest, write_json


class FileCycles(Cycles):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.shared_control_manifest = None
        self.control_bindings = None
        self.storage_roots = None

    def legacy_control(self):
        if self.shared_control_manifest is None:
            return super().legacy_control()
        metadata = json.loads(self.shared_control_manifest.read_text())
        return {
            "url_file": str(self.control_bindings / "control-runtime-host.url"),
            "database": metadata["control_database"],
            "role": metadata["runtime_role"],
        }

    def legacy_configuration(self):
        config = super().legacy_configuration()
        if self.storage_roots is not None:
            # Java AFS has the native content mount; the controller also verifies
            # the already registered private staging/state root identities.
            afs = config["physical"]["workers"][-1]
            afs.update(
                resource=self.storage_roots["resource"],
                storage={
                    key: self.storage_roots[value]
                    for key, value in (
                        ("native", "committed_root"),
                        ("state", "state_root"),
                        ("staging", "staging_root"),
                    )
                },
            )
        return config

    def activate(self, config_path, receipt_path, target, epoch):
        receipt = json.loads(receipt_path.read_text())
        if receipt["status"] != "verified_transition":
            raise ValueError("Physical retirement must verify before candidate activation")
        config = json.loads(config_path.read_text())
        output = self.evidence / f"activate-{target}-{epoch}.json"
        config.update(
            action="activate_candidate_fixture",
            handover_id=receipt["handover"]["id"],
            fixture_preparation=str(self.reference.root / "preparation.json"),
        )
        config["physical"]["report"] = str(output)
        path = self.evidence / f"activate-{target}-{epoch}-settings.json"
        private(path, json.dumps(config) + "\n")
        command = [
            str(self.executable),
            "handover",
            "--operator-config",
            str(path),
            "--target",
            "openbis-7.0.0",
            "--to",
            target,
            "--fixture-only",
        ]
        if self.reference.config["namespace_mode"] == "single-id-namespace":
            # Retained before-image receipts include exact POSIX owners. Audit
            # them in the same configured UID/GID namespace as the file broker;
            # host-mapped numeric IDs are not comparable to container IDs.
            self.reference.engine(["unshare", *command], timeout=180)
        else:
            subprocess.run(command, check=True, timeout=180)
        proof = json.loads(output.read_text())
        if proof["status"] != "verified_transition" or proof["handover"]["new_epoch"] != epoch:
            raise ValueError("Candidate activation did not establish the requested generation")
        self.transitions[-1].update(
            controller_activation=True,
            candidate_fixture=True,
            activation_receipt=str(output),
            activation_sha256=digest(output),
        )

    def after_rust_retired(self, writer):
        self.activate(
            self.reference.root / f"private/retire-rust-{writer['epoch']}.json",
            self.reference.root / f"evidence/retire-rust-{writer['epoch']}.json",
            "legacy",
            writer["epoch"] + 1,
        )

    def prepare_writer(self):
        if self.shared_control_manifest is None:
            writer = super().prepare_writer()
            self.shared_control_manifest = (
                self.reference.root / "private" / f"generation-{self.epoch}-control.json"
            )
            self.control_bindings = Path(writer["settings"]).parent
            return writer
        self.activate(
            self.evidence / f"retire-legacy-{self.epoch - 1}-settings.json",
            self.evidence / f"retire-legacy-{self.epoch - 1}.json",
            "openmis",
            self.epoch,
        )
        metadata = json.loads(self.shared_control_manifest.read_text())
        write_json(
            self.reference.root / "private" / f"generation-{self.epoch}-control.json", metadata
        )
        bindings = self.reference.root / "private" / f"generation-{self.epoch}"
        bindings.mkdir(mode=0o700)
        for name in ("runtime", "migration"):
            for suffix in ("", "-host"):
                source = self.control_bindings / f"control-{name}{suffix}.url"
                private(bindings / source.name, source.read_text())
        control = {
            "url_file": "control-runtime.url",
            "database": metadata["control_database"],
            "role": metadata["runtime_role"],
        }
        writer = configure_writer(
            self.reference,
            self.executable,
            bindings,
            control,
            epoch=self.epoch,
            default_datastore=self.settings["default_datastore"],
        )
        self.control_bindings = bindings
        return writer
