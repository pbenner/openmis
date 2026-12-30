"""Measure the shipped BAM date-range rule in an explicitly selected patched fixture.

Creates only synthetic native API entities; keeps them and every observation as
evidence. This oracle never imports OpenMIS validation or predicts rule outcomes.
"""

import argparse
import ast
import hashlib
import json
import uuid
import zipfile
from pathlib import Path

from compatibility_fixture import CycleFixture, properties
from compatibility_reference import verify_installed_reference
from native_fixture import digest, load_config, write_json
from native_oracle import NativeOracle, dto, type_id


def prepare_fixture(reference):
    preparation = json.loads((reference.root / "preparation.json").read_text())
    if (
        preparation.get("database_copy") != "physical-basebackup"
        or preparation.get("installation") != reference.prefix
    ):
        raise ValueError("Plugin editor setup is limited to the explicit physical-copy fixture")
    labels = json.loads(
        reference.engine(
            ["inspect", "--format", "{{json .Config.Labels}}", reference.prefix + "-as"]
        ).stdout
    )
    epoch = int(labels["openmis.epoch"])
    if labels["openmis.installation"] != reference.prefix:
        raise ValueError("Fixture application identity mismatch")
    roles = reference.rows(
        "postgres",
        "SELECT rolname FROM pg_roles WHERE rolcanlogin AND (rolname='fixture_owner' OR rolname ~ '^fixture_(legacy|openmis)_[0-9]+$')",
    )
    if roles != [{"rolname": f"fixture_legacy_{epoch}"}]:
        raise ValueError("Only the sole current native writer may run this fixture probe")
    config = reference.root / "installed/servers/openBIS-server/jetty/etc/service.properties"
    properties(config, {"code-plugins.allowed-editing-users": "fixture_admin"})
    reference.engine(["stop", "--time", "30", reference.prefix + "-as"])
    reference.engine(["rm", reference.prefix + "-as"])
    reference.launch_java("as", reference.prefix, epoch)
    reference.wait_ready("as")


def run(args):
    for key, path in vars(args).items():
        if key == "prepare_fixture":
            continue
        if not isinstance(path, Path) or not path.is_absolute():
            raise ValueError("Every oracle path must be absolute")
    if args.output.exists():
        raise ValueError("Use a fresh output directory to retain evidence")
    reference = CycleFixture(load_config(args.reference_config))
    profile = json.loads(args.profile.read_text())
    patch = json.loads(args.patch_manifest.read_text())
    before = verify_installed_reference(reference, profile, patch)
    if args.prepare_fixture:
        prepare_fixture(reference)
        before = verify_installed_reference(reference, profile, patch)
    source = (
        reference.root
        / "installed/servers/core-plugins/eln-lims/src/as/master-data/scripts/date_range_validation.py"
    )
    script = source.read_text()
    if not script or len(script) > 65536:
        raise ValueError("Missing or oversized shipped rule")
    packs = json.loads(reference.config["pack_inventory"].read_text())
    plugin_pack = [
        item for item in packs if item["target"].endswith("/openBIS-server/core-plugins.zip")
    ]
    if len(plugin_pack) != 1:
        raise ValueError("Missing unique original core-plugins archive")
    packed = reference.config["pack_root"] / plugin_pack[0]["blob"]
    if digest(packed) != plugin_pack[0]["sha256"]:
        raise ValueError("Original core-plugins archive digest mismatch")
    member = "core-plugins/eln-lims/src/as/master-data/scripts/date_range_validation.py"
    with zipfile.ZipFile(packed) as archive:
        packed_source = archive.read(member)
    if packed_source != source.read_bytes():
        raise ValueError("Installed rule differs from the original release archive")
    cases = json.loads(args.cases.read_text())
    if not isinstance(cases, list) or not 1 <= len(cases) <= 128:
        raise ValueError("Select a bounded nonempty case array")
    if len({c["id"] for c in cases}) != len(cases):
        raise ValueError("Duplicate case identity")
    namespace = "OM_BAM_" + uuid.uuid4().hex[:12].upper()
    oracle = NativeOracle(reference, {"namespace": namespace}, client_directory="client")
    args.output.mkdir(mode=0o700, parents=True)
    report = {
        "format": "openmis.bam-native-behavior/1",
        "state": "running",
        "fixture_only": True,
        "namespace": namespace,
        "rule_name": "DEFAULT_EXPERIMENT.date_range_validation",
        "source_path": str(source.relative_to(reference.root)),
        "source_sha256": digest(source),
        "cases_sha256": digest(args.cases),
        "oracle_sha256": digest(Path(__file__)),
        "source_archive": {
            "target": plugin_pack[0]["target"],
            "sha256": digest(packed),
            "member": member,
            "member_sha256": hashlib.sha256(packed_source).hexdigest(),
        },
        "native_before": before,
        "observations": [],
        "compatibility_certified": False,
    }
    write_json(args.output / "observations.json", report)
    (args.output / Path(__file__).name).write_bytes(Path(__file__).read_bytes())
    oracle.token = reference.login()
    try:
        plugin_query = "SELECT name,script_type,entity_kind,plugin_type,is_available,encode(sha256(convert_to(script,'UTF8')),'hex') AS source_sha256 FROM scripts WHERE name='DEFAULT_EXPERIMENT.date_range_validation'"
        stored = reference.rows("openbis_prod", plugin_query)
        if not stored:
            oracle.create(
                "createPlugins",
                [
                    dto(
                        "plugin.create.PluginCreation",
                        description="Pinned shipped BAM date range rule",
                        entityKind="EXPERIMENT",
                        pluginType="ENTITY_VALIDATION",
                        script=script,
                        available=True,
                    )
                    | {"name": report["rule_name"]}
                ],
            )
            stored = reference.rows("openbis_prod", plugin_query)
        if len(stored) != 1 or stored[0]["source_sha256"] != report["source_sha256"]:
            raise ValueError("Stored native rule differs from the shipped source")
        report["stored_rule"] = stored[0]
        existing = reference.rows(
            "openbis_prod",
            "SELECT p.code,d.code AS datatype FROM property_types p JOIN data_types d ON d.id=p.daty_id WHERE p.code IN ('START_DATE','END_DATE')",
        )
        if any(row["datatype"] != "TIMESTAMP" for row in existing):
            raise ValueError("Existing date properties conflict with the pinned BAM definitions")
        known = {row["code"] for row in existing}
        properties = [
            dto(
                "property.create.PropertyTypeCreation",
                code=code,
                label=code,
                description="Synthetic BAM behavior observation",
                dataType="TIMESTAMP",
            )
            for code in ("START_DATE", "END_DATE")
            if code not in known
        ]
        if properties:
            oracle.create("createPropertyTypes", properties)
        oracle.create("createSpaces", [dto("space.create.SpaceCreation", code=namespace)])
        project = oracle.create(
            "createProjects",
            [
                dto(
                    "project.create.ProjectCreation",
                    code="PROBES",
                    spaceId=dto("space.id.SpacePermId", permId=namespace),
                )
            ],
        )[0]
        assignments = [
            dto(
                "property.create.PropertyAssignmentCreation",
                propertyTypeId=dto("property.id.PropertyTypePermId", permId=code),
                ordinal=i + 1,
            )
            for i, code in enumerate(("START_DATE", "END_DATE"))
        ]
        oracle.create(
            "createExperimentTypes",
            [
                dto(
                    "experiment.create.ExperimentTypeCreation",
                    code=namespace,
                    propertyAssignments=assignments,
                )
            ],
        )
        report["checked_type"] = namespace + "_CHECKED"
        oracle.create(
            "createExperimentTypes",
            [
                dto(
                    "experiment.create.ExperimentTypeCreation",
                    code=report["checked_type"],
                    propertyAssignments=assignments,
                    validationPluginId=dto("plugin.id.PluginPermId", permId=report["rule_name"]),
                )
            ],
        )
        for i, case in enumerate(cases):
            properties = {
                code: case[key]
                for key, code in [("start", "START_DATE"), ("end", "END_DATE")]
                if case[key] is not None
            }
            entity = oracle.create(
                "createExperiments",
                [
                    dto(
                        "experiment.create.ExperimentCreation",
                        code=f"CASE{i:03}",
                        typeId=type_id(namespace, "EXPERIMENT"),
                        projectId=project,
                        properties=properties,
                    )
                ],
            )[0]
            # Separate diagnostic execution observes the native adaptor's rendered
            # values; the shipped rule below is evaluated byte-for-byte unchanged.
            diagnostic = 'def validate(entity, isNew):\n    return repr([None if entity.property(k) is None else entity.property(k).renderedValue() for k in ["START_DATE", "END_DATE"]])\n'

            def evaluate(body, is_new, entity=entity):
                fields = (
                    {"pluginScript": body}
                    if body is not None
                    else {"pluginId": dto("plugin.id.PluginPermId", permId=report["rule_name"])}
                )
                return oracle.request(
                    "evaluatePlugin",
                    [
                        oracle.token,
                        dto(
                            "plugin.evaluate.EntityValidationPluginEvaluationOptions",
                            objectId=entity,
                            isNew=is_new,
                            **fields,
                        ),
                    ],
                )

            rendered = ast.literal_eval(evaluate(diagnostic, False)["error"])
            for is_new in (True, False):
                result = evaluate(None, is_new)
                report["observations"].append(
                    {
                        "id": case["id"],
                        "is_new": is_new,
                        "input": {"start": case["start"], "end": case["end"]},
                        "rendered": {"start": rendered[0], "end": rendered[1]},
                        "native_error": result["error"],
                        "requested_validations": result["requestedValidations"],
                    }
                )
                write_json(args.output / "observations.json", report)
        report["native_after"] = verify_installed_reference(reference, profile, patch)
        report["state"] = "observed"
        write_json(args.output / "observations.json", report)
    except Exception as error:
        report["state"] = "failed"
        report["failure_kind"] = type(error).__name__
        write_json(args.output / "observations.json", report)
        raise
    finally:
        reference.rpc("logout", [oracle.token])
    print(f"Observed {len(report['observations'])} native rule cases; no Rust equivalence claimed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference-config", "profile", "patch-manifest", "cases", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument(
        "--prepare-fixture",
        action="store_true",
        help="Allow fixture_admin plugin evaluation and restart only the isolated AS worker",
    )
    args = parser.parse_args()
    try:
        run(args)
    except (ValueError, RuntimeError, OSError) as error:
        parser.exit(1, f"Native BAM observation failed: {error}\n")


if __name__ == "__main__":
    main()
