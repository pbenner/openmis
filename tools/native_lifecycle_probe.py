"""Observe deletion/restoration in a fresh hierarchy of the native 7.0.0 fixture."""

import argparse
import json
import secrets
from pathlib import Path

from native_fixture import Fixture, load_config, write_json
from native_mutation_probe import CLASSES, PLURALS, TABLES, Probe
from native_oracle import dto, type_id
from native_validation import digest
from native_validation_api import absolute


class LifecycleProbe(Probe):
    def __init__(self, *args):
        super().__init__(*args)
        self.datasets = []
        self.pending = []
        self.deletion_ids = []

    def relations(self):
        return {
            table: self.reference.rows("openbis_prod", f"SELECT * FROM {table} ORDER BY 1,2")
            for table in ("sample_relationships_all", "data_set_relationships_all")
        }

    def capture(self, label):
        state = {}
        for kind, (table, column, properties) in TABLES.items():
            identities = [self.ids[kind]] if kind in self.ids else []
            if kind == "sample":
                identities += self.references + self.components
            if kind == "dataset":
                identities += self.datasets
            if not identities:
                continue
            literals = ",".join("'" + i["permId"].replace("'", "''") + "'" for i in identities)
            rows = self.reference.rows(
                "openbis_prod", f"SELECT * FROM {table} WHERE {column} IN ({literals}) ORDER BY id"
            )
            state[kind] = {"rows": rows}
            if properties and rows:
                foreign = {"experiment": "expe_id", "sample": "samp_id", "dataset": "ds_id"}[kind]
                keys = ",".join(str(int(row["id"])) for row in rows)
                state[kind]["properties"] = self.reference.rows(
                    "openbis_prod",
                    f"SELECT *,json_value::text AS json_text FROM {properties} WHERE {foreign} IN ({keys}) ORDER BY id",
                )
        state["relations"] = self.relations()
        if self.deletion_ids:
            keys = ",".join(str(int(item["techId"])) for item in self.deletion_ids)
            state["deletions"] = self.reference.rows(
                "openbis_prod", f"SELECT * FROM deletions WHERE id IN ({keys}) ORDER BY id"
            )
        self.report["states"][label] = state
        self.save()

    def delete(self, label, kind, identities, reason="OpenMIS lifecycle observation"):
        self.capture(label + "_before")
        try:
            result = self.request(
                "delete" + PLURALS[kind],
                identities,
                dto(f"{kind}.delete.{CLASSES[kind]}DeletionOptions", reason=reason),
            )
        except RuntimeError as error:
            self.report.setdefault("results", {})[label] = {
                "accepted": False,
                "error": self.reference.sanitize(str(error))[:2000],
            }
            result = None
        else:
            self.report.setdefault("results", {})[label] = {"accepted": True, "result": result}
            if result is not None:
                if not isinstance(result, dict) or not isinstance(result.get("techId"), int):
                    raise RuntimeError("Unexpected native deletion identity")
                self.deletion_ids.append(result)
                self.pending.append(result)
        self.capture(label)
        return result

    def restore(self, label, deletion):
        self.capture(label + "_before")
        self.request("revertDeletions", [deletion])
        self.pending = [item for item in self.pending if item["techId"] != deletion["techId"]]
        self.report.setdefault("results", {})[label] = {"accepted": True, "deletion": deletion}
        self.capture(label)

    def roundtrip(self, label, kind, identity, reason="OpenMIS lifecycle observation"):
        deletion = self.delete(label + "_deleted", kind, [identity], reason)
        if deletion is not None:
            self.restore(label + "_restored", deletion)

    def run(self):
        self.report["before"] = self.inventory()
        self.report["relations_before"] = self.relations()
        self.oracle.token = self.reference.login()
        prefix = "OM_LIFECYCLE_" + secrets.token_hex(8).upper()
        namespace = self.seed["namespace"]
        try:
            space = self.create("space", code=prefix)
            project = self.create("project", code="PROJECT", spaceId=space)
            collection = self.create(
                "experiment",
                code="COLLECTION",
                projectId=project,
                typeId=type_id(namespace + "_COLLECTION", "EXPERIMENT"),
            )
            self.references = self.request(
                "createSamples",
                [
                    dto(
                        "sample.create.SampleCreation",
                        code=code,
                        spaceId=space,
                        typeId=type_id(namespace + "_REFERENCE"),
                    )
                    for code in ("REFERENCE", "SEMANTIC_ONLY")
                ],
            )
            self.report["reference_ids"] = self.references
            self.save()
            sample = self.create(
                "sample",
                code="OWNER",
                typeId=type_id(namespace + "_RECORD"),
                spaceId=space,
                projectId=project,
                experimentId=collection,
                properties={
                    namespace + "_VARCHAR": "lifecycle probe",
                    namespace + "_SAMPLE": self.references[0]["permId"],
                    namespace + "_MULTI_SAMPLE": [self.references[1]["permId"]],
                },
                parentIds=[self.references[0]],
            )
            self.components = self.request(
                "createSamples",
                [
                    dto(
                        "sample.create.SampleCreation",
                        code="COMPONENT",
                        spaceId=space,
                        projectId=project,
                        experimentId=collection,
                        containerId=sample,
                        typeId=type_id(namespace + "_REFERENCE"),
                    )
                ],
            )
            self.report["component_ids"] = self.components
            self.save()
            dataset = self.create(
                "dataset",
                code=prefix + "_A",
                dataSetKind="CONTAINER",
                typeId=type_id(namespace + "_DATA", "DATA_SET"),
                sampleId=sample,
                dataStoreId=dto("datastore.id.DataStorePermId", permId=self.datastore),
            )
            self.datasets = self.request(
                "createDataSets",
                [
                    dto(
                        "dataset.create.DataSetCreation",
                        code=prefix + "_" + suffix,
                        dataSetKind="CONTAINER",
                        typeId=type_id(namespace + "_DATA", "DATA_SET"),
                        experimentId=collection,
                        dataStoreId=dto("datastore.id.DataStorePermId", permId=self.datastore),
                        parentIds=[dataset] if suffix == "B" else [],
                        containerIds=[dataset] if suffix == "B" else [],
                    )
                    for suffix in ("B", "C")
                ],
            )
            self.report["extra_dataset_ids"] = self.datasets
            self.save()
            self.capture("ready")
            nested = self.request(
                "createSamples",
                [
                    dto(
                        "sample.create.SampleCreation",
                        code="NESTED_COMPONENT",
                        spaceId=space,
                        projectId=project,
                        experimentId=collection,
                        containerId=self.components[0],
                        typeId=type_id(namespace + "_REFERENCE"),
                    )
                ],
            )[0]
            self.components.append(nested)
            self.report["nested_component_id"] = nested
            self.save()
            nested_batch = self.delete("nested_container_deleted", "sample", [sample])
            if nested_batch is not None:
                self.restore("nested_container_restored", nested_batch)
            nested_cleanup = self.delete("nested_leaf_deleted", "sample", [nested])
            if nested_cleanup is None:
                raise RuntimeError("Native nested fixture leaf could not be removed")
            self.request("confirmDeletions", [nested_cleanup])
            self.pending = [
                item for item in self.pending if item["techId"] != nested_cleanup["techId"]
            ]
            self.components.remove(nested)
            self.save()
            self.roundtrip("missing_reason", "dataset", dataset, None)
            self.roundtrip("empty_reason", "dataset", dataset, "")
            self.roundtrip("referenced_object", "sample", self.references[0])
            semantic = self.delete("semantic_only_target_deleted", "sample", [self.references[1]])
            if semantic is not None:
                try:
                    self.update(
                        "sample",
                        properties={namespace + "_VARCHAR": "edited while reference is trashed"},
                    )
                except RuntimeError as error:
                    outcome = {
                        "accepted": False,
                        "error": self.reference.sanitize(str(error))[:2000],
                    }
                else:
                    outcome = {"accepted": True}
                self.report.setdefault("results", {})["owner_update_with_trashed_reference"] = (
                    outcome
                )
                self.capture("owner_update_with_trashed_reference")
                for label, targets in [
                    ("explicit_unchanged_trashed_reference", [self.references[1]["permId"]]),
                    ("explicit_mixed_trashed_reference", [r["permId"] for r in self.references]),
                ]:
                    try:
                        self.update("sample", properties={namespace + "_MULTI_SAMPLE": targets})
                    except RuntimeError as error:
                        outcome = {
                            "accepted": False,
                            "error": self.reference.sanitize(str(error))[:2000],
                        }
                    else:
                        outcome = {"accepted": True}
                    self.report.setdefault("results", {})[label] = outcome
                    self.capture(label)
                self.restore("semantic_only_target_restored", semantic)
                self.update(
                    "sample",
                    properties={
                        namespace + "_VARCHAR": "lifecycle probe",
                        namespace + "_MULTI_SAMPLE": [self.references[1]["permId"]],
                    },
                )
            self.roundtrip("dataset_with_child_component", "dataset", dataset)
            self.roundtrip("object_with_component_and_dataset", "sample", sample)
            self.roundtrip("collection_with_records", "experiment", collection)
            self.delete("nonempty_project", "project", [project])
            self.delete("nonempty_space", "space", [space])
            self.delete("component_without_container", "dataset", [self.datasets[0]])
            first = self.delete("independent_dataset", "dataset", [self.datasets[1]])
            if first is not None:
                second = self.delete(
                    "collection_with_predeleted_dataset", "experiment", [collection]
                )
                if second is not None:
                    self.restore("collection_preserving_earlier_deletion", second)
                self.restore("independent_dataset_restored", first)
            for action, option in [
                ("lockDataSets", "DataSetLockOptions"),
                ("unlockDataSets", "DataSetUnlockOptions"),
                ("archiveDataSets", "DataSetArchiveOptions"),
                ("unarchiveDataSets", "DataSetUnarchiveOptions"),
            ]:
                try:
                    result = self.request(
                        action,
                        [dataset],
                        dto(
                            "dataset."
                            + {
                                "lockDataSets": "lock",
                                "unlockDataSets": "unlock",
                                "archiveDataSets": "archive",
                                "unarchiveDataSets": "unarchive",
                            }[action]
                            + "."
                            + option
                        ),
                    )
                except RuntimeError as error:
                    outcome = {
                        "accepted": False,
                        "error": self.reference.sanitize(str(error))[:2000],
                    }
                else:
                    outcome = {"accepted": True, "result": result}
                self.report.setdefault("results", {})[action + "_container"] = outcome
                self.capture(action + "_container")
            if self.pending:
                raise RuntimeError("Unrestored native probe deletions remain")
            from native_lifecycle_physical import run as physical_lifecycle

            physical_lifecycle(self, sample, namespace)
            deletion = self.request(
                "deleteDataSets",
                [dataset, *self.datasets],
                dto("dataset.delete.DataSetDeletionOptions", reason="OpenMIS lifecycle cleanup"),
            )
            self.report["joint_dataset_cleanup"] = deletion
            self.save()
            self.request("confirmDeletions", [deletion])
            self.datasets = []
            # Keep the original identifiers in the archived report while the
            # generic cleanup skips datasets already confirmed as a single set.
            self.ids = {kind: identity for kind, identity in self.ids.items() if kind != "dataset"}
            self.cleanup()
            self.report["after"] = self.inventory()
            self.report["relations_after"] = self.relations()
            if (
                self.report["before"] != self.report["after"]
                or self.report["relations_before"] != self.report["relations_after"]
            ):
                raise RuntimeError("Research records or relations outside the probe changed")
            self.report.update(
                probe_records_removed=True,
                existing_records_unchanged=True,
                native_audit_and_allocation_state_advanced=True,
            )
            self.save()
        finally:
            self.request("logout")


def run(args):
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
    if args.datastore not in {s["code"] for s in stores}:
        raise ValueError("Configured native datastore is absent")
    libraries = list(
        (
            reference.root / "installed/servers/openBIS-server/jetty/webapps/openbis/WEB-INF/lib"
        ).glob("server-application-server-*.jar")
    )
    if len(libraries) != 1:
        raise ValueError("Native server library is not uniquely identified")
    server_digest = digest(libraries[0])
    inventory = json.loads(reference.config["pack_inventory"].read_text())
    matches = [item for item in inventory if item["target"].endswith("/" + libraries[0].name)]
    if not matches or any(item["sha256"] != server_digest for item in matches):
        raise ValueError("Native server library differs from the release inventory")
    output.mkdir(mode=0o700)
    sources = {}
    for source in [
        Path(__file__),
        Path(__file__).with_name("native_mutation_probe.py"),
        Path(__file__).with_name("native_lifecycle_physical.py"),
    ]:
        archived = output / source.name
        archived.write_bytes(source.read_bytes())
        sources[source.name] = {"artifact": str(archived), "sha256": digest(archived)}
    manifest = {
        "format": "openmis.native-lifecycle-oracle/1",
        "sources": sources,
        "seed_sha256": digest(absolute(args.seed_profile)),
        "server_library_sha256": server_digest,
        "datastore": args.datastore,
        "compatibility_certified": False,
    }
    write_json(output / "manifest.json", manifest)
    LifecycleProbe(reference, seed, output, args.datastore).run()
    manifest.update(complete=True, observation_sha256=digest(output / "observation.json"))
    write_json(output / "manifest.json", manifest)
    print(f"Native lifecycle observed and probes removed; evidence: {output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference-config", "seed-profile", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--fixture-only", action="store_true", required=True)
    parser.add_argument("--datastore", required=True)
    try:
        run(parser.parse_args())
    except (OSError, ValueError, RuntimeError) as error:
        parser.exit(1, f"Native lifecycle probe failed: {error}\n")


if __name__ == "__main__":
    main()
