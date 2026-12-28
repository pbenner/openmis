"""Measure creation/update defaults in an isolated pinned native installation.

Every changed research record belongs to a fresh probe hierarchy. Intermediate
identities are saved before the next request, including before native cleanup.
"""

import argparse
import json
import secrets
from pathlib import Path

from native_fixture import Fixture, load_config, write_json
from native_oracle import NativeOracle, dto, type_id
from native_validation import digest
from native_validation_api import absolute

TABLES = {
    "space": ("spaces", "code", None),
    "project": ("projects", "perm_id", None),
    "experiment": ("experiments_all", "perm_id", "experiment_properties"),
    "sample": ("samples_all", "perm_id", "sample_properties"),
    "dataset": ("data_all", "code", "data_set_properties"),
}
PLURALS = {
    "space": "Spaces",
    "project": "Projects",
    "experiment": "Experiments",
    "sample": "Samples",
    "dataset": "DataSets",
}
CLASSES = {
    "space": "Space",
    "project": "Project",
    "experiment": "Experiment",
    "sample": "Sample",
    "dataset": "DataSet",
}


class Probe:
    def __init__(self, reference, seed, output, datastore, movements=False):
        self.reference, self.seed, self.output = reference, seed, output
        self.datastore = datastore
        self.oracle = NativeOracle(reference, seed)
        self.ids = {}
        self.references = []
        self.destinations = {}
        self.components = []
        self.movements = movements
        self.report = {"states": {}, "identifiers": self.ids, "compatibility_certified": False}

    def save(self):
        write_json(self.output / "observation.json", self.reference.sanitize(self.report))

    def request(self, method, *args):
        return self.oracle.request(method, [self.oracle.token, *args])

    def inventory(self):
        return {
            kind: self.reference.rows(
                "openbis_prod", f"SELECT to_jsonb(t) AS row FROM {table} t ORDER BY id"
            )
            for kind, (table, _, _) in TABLES.items()
        }

    def capture(self, label):
        state = {}
        for kind, identity in self.ids.items():
            table, column, properties = TABLES[kind]
            # Values here are native-returned IDs, still SQL quoted explicitly.
            literal = "'" + identity["permId"].replace("'", "''") + "'"
            rows = self.reference.rows(
                "openbis_prod", f"SELECT * FROM {table} WHERE {column}={literal}"
            )
            if len(rows) != 1:
                raise RuntimeError("Unexpected native probe identity inventory")
            state[kind] = {"row": rows[0]}
            if properties:
                foreign = {"experiment": "expe_id", "sample": "samp_id", "dataset": "ds_id"}[kind]
                key = int(rows[0]["id"])
                state[kind]["properties"] = self.reference.rows(
                    "openbis_prod",
                    f"SELECT *,json_value::text AS json_text FROM {properties} WHERE {foreign}={key} ORDER BY id",
                )
        self.report["states"][label] = state
        if self.components:
            literals = ",".join(
                "'" + item["permId"].replace("'", "''") + "'" for item in self.components
            )
            self.report.setdefault("component_states", {})[label] = self.reference.rows(
                "openbis_prod",
                f"SELECT * FROM samples_all WHERE perm_id IN ({literals}) ORDER BY id",
            )
        if self.destinations:
            destination = {}
            for kind, identity in self.destinations.items():
                table, column, _ = TABLES[kind]
                literal = "'" + identity["permId"].replace("'", "''") + "'"
                destination[kind] = self.reference.rows(
                    "openbis_prod", f"SELECT * FROM {table} WHERE {column}={literal}"
                )
            self.report.setdefault("destination_states", {})[label] = destination
        if self.references:
            literals = ",".join(
                "'" + item["permId"].replace("'", "''") + "'" for item in self.references
            )
            self.report.setdefault("reference_states", {})[label] = self.reference.rows(
                "openbis_prod",
                f"SELECT * FROM samples_all WHERE perm_id IN ({literals}) ORDER BY id",
            )
        self.save()

    def create(self, kind, **fields):
        result = self.request(
            "create" + PLURALS[kind], [dto(f"{kind}.create.{CLASSES[kind]}Creation", **fields)]
        )
        if not isinstance(result, list) or len(result) != 1 or "permId" not in result[0]:
            raise RuntimeError("Unexpected native creation result")
        self.ids[kind] = result[0]
        self.save()
        self.capture("created_" + kind)
        return result[0]

    def update(self, kind, **fields):
        id_field = {"dataset": "dataSetId"}.get(kind, kind + "Id")
        self.request(
            "update" + PLURALS[kind],
            [dto(f"{kind}.update.{CLASSES[kind]}Update", **{id_field: self.ids[kind]}, **fields)],
        )
        self.save()

    def run(self):
        self.report["before"] = self.inventory()
        self.oracle.token = self.reference.login()
        prefix = "OM_MUTATION_" + secrets.token_hex(8).upper()
        namespace = self.seed["namespace"]
        try:
            space = self.create("space", code=prefix.lower(), description="probe space")
            project = self.create(
                "project", code="project.lower", spaceId=space, description="probe project"
            )
            experiment = self.create(
                "experiment",
                code="collection.lower",
                projectId=project,
                typeId=type_id(namespace + "_COLLECTION", "EXPERIMENT"),
                metaData={"probe": "created"},
            )
            self.references = self.request(
                "createSamples",
                [
                    dto(
                        "sample.create.SampleCreation",
                        code=code,
                        typeId=type_id(namespace + "_REFERENCE"),
                        spaceId=space,
                    )
                    for code in ("REF_A", "REF_B")
                ],
            )
            if (
                not isinstance(self.references, list)
                or len(self.references) != 2
                or any("permId" not in item for item in self.references)
            ):
                raise RuntimeError("Unexpected native reference probe identities")
            self.report["reference_ids"] = self.references
            self.save()
            sample = self.create(
                "sample",
                code="sample.lower",
                typeId=type_id(namespace + "_RECORD"),
                spaceId=space,
                projectId=project,
                experimentId=experiment,
                properties={
                    **{
                        namespace + "_" + key: value
                        for key, value in self.seed["values"].items()
                        if key != "SAMPLE"
                    },
                    namespace + "_VARCHAR": "created",
                    namespace + "_INTEGER": "9007199254740993",
                    namespace + "_MULTI_VOCAB": ["ONE", "TWO"],
                    namespace + "_SAMPLE": self.references[0]["permId"],
                    namespace + "_MULTI_SAMPLE": [item["permId"] for item in self.references],
                },
                metaData={"probe": "created"},
            )
            self.create(
                "dataset",
                code=prefix.lower() + "_container",
                dataSetKind="CONTAINER",
                typeId=type_id(namespace + "_DATA", "DATA_SET"),
                sampleId=sample,
                dataStoreId=dto("datastore.id.DataStorePermId", permId=self.datastore),
                metaData={"probe": "created"},
            )
            self.capture("created")

            def field(value):
                return dto("common.update.FieldUpdateValue", isModified=True, value=value)

            def metadata(value):
                return dto(
                    "common.update.ListUpdateMapValues",
                    actions=[dto("common.update.ListUpdateActionSet", items=[value])],
                )

            self.update("space", description=field("updated space"))
            self.update("project", description=field("updated project"))
            self.update("sample", properties={namespace + "_VARCHAR": "updated"})
            self.update("experiment", metaData=metadata({"probe": "updated"}))
            self.update("dataset", metaData=metadata({"probe": "updated"}))
            self.capture("updated")
            self.update("space", description=field("updated space"))
            self.update("project", description=field("updated project"))
            self.update("sample", properties={namespace + "_VARCHAR": "updated"})
            self.update("experiment", metaData=metadata({"probe": "updated"}))
            self.update("dataset", metaData=metadata({"probe": "updated"}))
            self.capture("unchanged_update")
            self.value_changes()
            self.update("sample", metaData=metadata({"probe": "updated"}))
            self.capture("sample_metadata_changed")
            self.update("sample", metaData=metadata({"probe": "updated"}))
            self.capture("sample_metadata_equal")
            self.update("sample", metaData=metadata({}))
            self.capture("sample_metadata_empty")
            for label, value in [
                ("json_changed", '{"large":9007199254740993,"nested":[null,true]}'),
                ("json_equal", '{"large":9007199254740993,"nested":[null,true]}'),
                ("json_reformatted", '{ "nested" : [null, true], "large" : 9007199254740993 }'),
            ]:
                self.update("sample", properties={namespace + "_JSON": value})
                self.capture(label)
            self.update("space", description=field(None))
            self.update("project", description=field(None))
            self.update("sample", properties={namespace + "_VARCHAR": None})
            self.update("experiment", metaData=metadata({}))
            self.update("dataset", metaData=metadata({}))
            self.capture("unset")
            self.update("sample", properties={namespace + "_VARCHAR": "actor seed"})
            self.capture("restored_value")
            self.other_actor()
            if self.movements:
                from native_mutation_placement import run as placement_probe

                placement_probe(self)
            self.cleanup()
            self.report["after"] = self.inventory()
            if self.report["before"] != self.report["after"]:
                raise RuntimeError("Existing native record inventory changed during the probe")
            self.report.update(
                probe_records_removed=True,
                existing_records_unchanged=True,
                native_audit_and_allocation_state_advanced=True,
            )
            self.save()
        finally:
            self.request("logout")

    def value_changes(self):
        prefix = self.seed["namespace"] + "_"
        values = {
            prefix + "ARRAY_INTEGER": [None, -2, 9007199254740993],
            prefix + "ARRAY_STRING": [None, "", "ü"],
            prefix + "ARRAY_TIMESTAMP": [None, self.seed["timestamp"]],
            prefix + "MULTI_VOCAB": ["TWO", "ONE"],
            prefix + "SAMPLE": self.references[1]["permId"],
            prefix + "MULTI_SAMPLE": [item["permId"] for item in reversed(self.references)],
        }
        self.update("sample", properties=values)
        self.capture("changed_arrays")
        self.update("sample", properties=values)
        self.capture("equal_arrays")
        self.update(
            "sample",
            properties={
                prefix + "MULTI_VOCAB": ["TWO"],
                prefix + "MULTI_SAMPLE": [self.references[1]["permId"]],
            },
        )
        self.capture("reduced_multi")
        self.update(
            "sample",
            properties={
                prefix + "MULTI_VOCAB": ["ONE", "TWO"],
                prefix + "MULTI_SAMPLE": [item["permId"] for item in self.references],
            },
        )
        self.capture("expanded_multi")

    def other_actor(self):
        # This temporary scope is removed with the probe space. The existing
        # observer keeps every original native grant and existing record.
        self.request(
            "createRoleAssignments",
            [
                dto(
                    "roleassignment.create.RoleAssignmentCreation",
                    role="POWER_USER",
                    userId=dto("person.id.PersonPermId", permId="fixture_observer"),
                    spaceId=self.ids["space"],
                )
            ],
        )
        password = (self.reference.root / "private/fixture_observer-password").read_text().strip()
        self.reference.secret_values.append(password)
        token = self.oracle.request("login", ["fixture_observer", password])
        if not isinstance(token, str) or not token:
            raise RuntimeError("Native scoped-actor login did not succeed")
        self.reference.secret_values.append(token)
        administrator = self.oracle.token
        self.oracle.token = token
        try:
            self.update(
                "project",
                description=dto(
                    "common.update.FieldUpdateValue", isModified=True, value="actor project"
                ),
            )
            self.update("sample", properties={self.seed["namespace"] + "_VARCHAR": "actor value"})
            self.capture("other_actor")
        finally:
            try:
                self.request("logout")
            finally:
                self.oracle.token = administrator

    def cleanup(self):
        for component in reversed(self.components):
            deletion = self.request(
                "deleteSamples",
                [component],
                dto("sample.delete.SampleDeletionOptions", reason="OpenMIS component probe"),
            )
            self.report.setdefault("component_deletions", []).append(deletion)
            self.save()
            self.request("confirmDeletions", [deletion])
        for kind in ("dataset", "sample", "experiment", "project", "space"):
            if kind not in self.ids:
                continue
            result = self.request(
                "delete" + PLURALS[kind],
                [self.ids[kind]],
                dto(
                    f"{kind}.delete.{CLASSES[kind]}DeletionOptions",
                    reason="OpenMIS isolated mutation probe",
                ),
            )
            self.report.setdefault("deletions", {})[kind] = result
            self.save()
            if kind in ("dataset", "sample", "experiment"):
                self.request("confirmDeletions", [result])
            if kind == "sample" and self.references:
                deletion = self.request(
                    "deleteSamples",
                    self.references,
                    dto(
                        "sample.delete.SampleDeletionOptions",
                        reason="OpenMIS isolated mutation references",
                    ),
                )
                self.report["deletions"]["references"] = deletion
                self.save()
                self.request("confirmDeletions", [deletion])
        for kind in ("experiment", "project", "space"):
            if kind not in self.destinations:
                continue
            result = self.request(
                "delete" + PLURALS[kind],
                [self.destinations[kind]],
                dto(
                    f"{kind}.delete.{CLASSES[kind]}DeletionOptions",
                    reason="OpenMIS placement probe",
                ),
            )
            self.report.setdefault("destination_deletions", {})[kind] = result
            self.save()
            if kind == "experiment":
                self.request("confirmDeletions", [result])


def run(args, probe_type=Probe, extra_sources=()):
    reference = Fixture(load_config(absolute(args.reference_config)))
    seed = json.loads(absolute(args.seed_profile).read_text())
    output = absolute(args.output)
    if (
        not args.fixture_only
        or seed.get("release") != "7.0.0"
        or seed.get("profile") != "acceptance"
    ):
        raise ValueError("An isolated native acceptance fixture is required")
    if (
        output.exists()
        or output.is_relative_to(reference.root)
        or reference.root.is_relative_to(output)
    ):
        raise ValueError("A fresh nonoverlapping output root is required")
    stores = reference.rows("openbis_prod", "SELECT code FROM data_stores ORDER BY id")
    if args.datastore not in {store["code"] for store in stores}:
        raise ValueError("Configured probe datastore is absent from the native fixture")
    output.mkdir(mode=0o700)
    libraries = list(
        (
            reference.root / "installed/servers/openBIS-server/jetty/webapps/openbis/WEB-INF/lib"
        ).glob("server-application-server-*.jar")
    )
    if len(libraries) != 1:
        raise ValueError("Pinned native server library is not uniquely identified")
    server_digest = digest(libraries[0])
    inventory = json.loads(reference.config["pack_inventory"].read_text())
    matches = [item for item in inventory if item["target"].endswith("/" + libraries[0].name)]
    if not matches or any(item["sha256"] != server_digest for item in matches):
        raise ValueError("Native server library differs from the release inventory")
    manifest = {
        "format": "openmis.native-mutation-oracle/1",
        "source_sha256": digest(Path(__file__)),
        "seed_sha256": digest(absolute(args.seed_profile)),
        "server_library_sha256": server_digest,
        "datastore": args.datastore,
        "movement_probe": args.movements,
        "compatibility_certified": False,
    }
    source = Path(__file__)
    (output / source.name).write_bytes(source.read_bytes())
    manifest["runner_artifact"] = str(output / source.name)
    manifest["extra_sources"] = []
    for helper in extra_sources:
        (output / helper.name).write_bytes(helper.read_bytes())
        manifest["extra_sources"].append(
            {"artifact": str(output / helper.name), "sha256": digest(helper)}
        )
    if args.movements:
        helper = source.with_name("native_mutation_placement.py")
        (output / helper.name).write_bytes(helper.read_bytes())
        manifest["placement_helper"] = {
            "artifact": str(output / helper.name),
            "sha256": digest(helper),
        }
    write_json(output / "manifest.json", manifest)
    probe_type(reference, seed, output, args.datastore, args.movements).run()
    manifest.update(observation_sha256=digest(output / "observation.json"), complete=True)
    write_json(output / "manifest.json", manifest)
    print(f"Native mutation defaults observed and probes removed; evidence: {output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference-config", "seed-profile", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--fixture-only", action="store_true", required=True)
    parser.add_argument("--datastore", required=True)
    parser.add_argument("--movements", action="store_true")
    try:
        run(parser.parse_args())
    except (OSError, ValueError, RuntimeError) as error:
        parser.exit(1, f"Native mutation probe failed: {error}\n")


if __name__ == "__main__":
    main()
