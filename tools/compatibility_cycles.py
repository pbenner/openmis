"""Fresh physical writer generations for native mutation differential tests.

Retirement uses the production controller. Initial ownership of each separate
control test database is explicit fixture setup, never a qualification receipt.
Only one generation has SQL credentials and filesystem access at a time.
"""

import json
import re
import subprocess
from copy import deepcopy
from pathlib import Path

from compatibility_fixture import private
from compatibility_generation import control_binding, prepare_writer
from compatibility_handover import retire_rust, start_legacy
from native_fixture import digest, write_json


def control_database(reference, manifest_path, epoch, *, label=None):
    metadata = json.loads(manifest_path.read_text())
    if metadata["network"] != "container:" + reference.prefix + "-db":
        raise ValueError("The control fixture must share the selected native network")
    if label is not None and not re.fullmatch(r"[a-z][a-z0-9_]{0,24}", label):
        raise ValueError("Invalid fixture control label")
    database = "native_generation_" + str(epoch) + ("_" + label if label else "")
    reference.engine(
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
            "postgres",
        ],
        input_text=f"CREATE DATABASE {database} OWNER fixture_migrator;",
    )
    metadata["control_database"] = database
    output = (
        reference.root
        / "private"
        / (f"generation-{epoch}" + ("-" + label if label else "") + "-control.json")
    )
    write_json(output, metadata)
    return output


def active_legacy(reference):
    rows = reference.rows(
        "postgres",
        "SELECT rolname FROM pg_roles WHERE rolcanlogin AND rolname ~ '^fixture_(legacy|openmis)_[0-9]+$' ORDER BY rolname",
    )
    if len(rows) != 1 or not re.fullmatch(r"fixture_legacy_[0-9]+", rows[0]["rolname"]):
        raise ValueError("A single active native Java generation is required")
    return int(rows[0]["rolname"].rsplit("_", 1)[1])


def template_for(reference, template, profile, observation, epoch):
    config = deepcopy(json.loads(template.read_text()))
    config.update(
        action="retire", handover_id=None, profile=str(profile), observation=str(observation)
    )
    physical = config["physical"]
    physical["epoch"] = epoch
    for database in physical["databases"]:
        database["connection"]["url_file"] = str(
            (template.parent / database["connection"]["url_file"]).resolve()
        )
    names = {v["resource"] for v in config["drains"]}
    for name in ("pre-commit", "pre-staging", "rpc-incoming", "staging"):
        if "share-" + name not in names:
            config["drains"].append(
                {
                    "resource": "share-" + name,
                    "kind": "transfer",
                    "path": str(reference.root / "content/store/1" / name),
                    "native_command_queue": False,
                }
            )
    return config


class Cycles:
    def __init__(self, reference, settings, executable, profile, observation, evidence):
        if not isinstance(settings, dict) or set(settings) != {
            "control_manifest",
            "retirement_template",
            "fencing_probe",
            "default_datastore",
        }:
            raise ValueError("Explicit cycle control, retirement and probe bindings are required")
        self.reference, self.executable, self.evidence = reference, executable, evidence
        self.settings = settings
        self.profile, self.observation = profile, observation
        for key in ("control_manifest", "retirement_template", "fencing_probe"):
            path = Path(settings[key])
            if not path.is_absolute() or path.is_symlink() or not path.is_file():
                raise ValueError(f"Cycle binding must be an absolute regular file: {key}")
        self.epoch = active_legacy(reference)
        self.transitions = []

    def legacy_configuration(self):
        reference, epoch = self.reference, self.epoch
        config = template_for(
            reference,
            Path(self.settings["retirement_template"]),
            self.profile,
            self.observation,
            epoch,
        )
        physical = config["physical"]
        physical["control"] = self.legacy_control()
        for database in physical["databases"]:
            database["retired_roles"] = [f"fixture_legacy_{epoch}"]
        for item, family in zip(physical["workers"], ("as", "dss", "afs"), strict=True):
            info = json.loads(
                reference.engine(
                    ["inspect", "--format", "{{json .}}", reference.prefix + "-" + family]
                ).stdout
            )
            if info["Config"]["Labels"].get("openmis.epoch") != str(epoch):
                raise ValueError("Native Java worker belongs to a different generation")
            item["container_id"] = info["Id"] if "Id" in info else info["ID"]
        return config

    def legacy_control(self):
        manifest = control_database(
            self.reference, Path(self.settings["control_manifest"]), self.epoch
        )
        binding, control = control_binding(
            self.reference, manifest, self.executable, epoch=self.epoch, family="openbis"
        )
        return dict(control, url_file=str(binding / "control-runtime-host.url"))

    def enter_rust(self):
        epoch = self.epoch
        config = self.legacy_configuration()
        physical = config["physical"]
        report = self.evidence / f"retire-legacy-{epoch}.json"
        physical["report"] = str(report)
        selected = self.evidence / f"retire-legacy-{epoch}-settings.json"
        private(selected, json.dumps(config, indent=2) + "\n")
        subprocess.run(
            [
                str(self.executable),
                "handover",
                "--operator-config",
                str(selected),
                "--target",
                "openbis-7.0.0",
                "--to",
                "openmis",
                "--fixture-only",
            ],
            check=True,
            timeout=180,
        )
        receipt = json.loads(report.read_text())
        if receipt["status"] != "verified_transition":
            raise ValueError("Native generation retirement did not verify")
        self.transitions.append(
            {
                "retired_family": "legacy",
                "epoch": epoch,
                "receipt": str(report),
                "sha256": digest(report),
                "controller_activation": False,
            }
        )
        self.epoch += 1
        return self.prepare_writer()

    def prepare_writer(self):
        manifest = control_database(
            self.reference, Path(self.settings["control_manifest"]), self.epoch
        )
        return prepare_writer(
            self.reference,
            manifest,
            self.executable,
            epoch=self.epoch,
            default_datastore=self.settings["default_datastore"],
        )

    def enter_legacy(self, writer):
        if writer["epoch"] != self.epoch:
            raise ValueError("Cannot retire a different Rust generation")
        # retire_rust adds the four share drains itself to the original template.
        config = deepcopy(json.loads(Path(self.settings["retirement_template"]).read_text()))
        config.update(profile=str(self.profile), observation=str(self.observation))
        base = Path(self.settings["retirement_template"]).parent
        for db in config["physical"]["databases"]:
            db["connection"]["url_file"] = str((base / db["connection"]["url_file"]).resolve())
        template = self.evidence / f"rust-{self.epoch}-template.json"
        private(template, json.dumps(config, indent=2) + "\n")
        retire_rust(
            self.reference, writer, template, self.executable, Path(self.settings["fencing_probe"])
        )
        report = self.reference.root / f"evidence/retire-rust-{self.epoch}.json"
        self.transitions.append(
            {
                "retired_family": "openmis",
                "epoch": self.epoch,
                "receipt": str(report),
                "sha256": digest(report),
                "controller_activation": False,
            }
        )
        self.after_rust_retired(writer)
        self.epoch += 1
        return start_legacy(self.reference, epoch=self.epoch)

    def after_rust_retired(self, writer):
        pass
