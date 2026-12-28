"""Observe semantic and provenance relations in an isolated native 7.0.0 fixture."""

import argparse
import json
import secrets
from pathlib import Path

from native_fixture import Fixture, load_config, write_json
from native_mutation_probe import Probe
from native_oracle import dto, type_id
from native_validation import digest
from native_validation_api import absolute


def action(name, identities):
    return dto(
        "common.update.IdListUpdateValue",
        actions=[dto("common.update.ListUpdateAction" + name, items=identities)],
    )


class RelationProbe(Probe):
    def __init__(self, *args):
        super().__init__(*args)
        self.datasets = []

    def relation_inventory(self):
        return {
            table: self.reference.rows("openbis_prod", f"SELECT * FROM {table} ORDER BY 1,2")
            for table in ("sample_relationships_all", "data_set_relationships_all")
        }

    def capture(self, label):
        super().capture(label)
        self.report.setdefault("relations", {})[label] = self.relation_inventory()
        if self.datasets:
            literals = ",".join("'" + d["permId"].replace("'", "''") + "'" for d in self.datasets)
            self.report.setdefault("extra_datasets", {})[label] = self.reference.rows(
                "openbis_prod", f"SELECT * FROM data_all WHERE code IN ({literals}) ORDER BY id"
            )
        self.save()

    def observed_update(self, label, kind, identity, **fields):
        singular, plural, key = (
            ("Sample", "Samples", "sampleId")
            if kind == "sample"
            else ("DataSet", "DataSets", "dataSetId")
        )
        try:
            self.request(
                "update" + plural,
                [dto(f"{kind}.update.{singular}Update", **{key: identity}, **fields)],
            )
        except RuntimeError as error:
            outcome = {"accepted": False, "error": self.reference.sanitize(str(error))[:2000]}
        else:
            outcome = {"accepted": True}
        self.report.setdefault("results", {})[label] = outcome
        self.capture(label)

    def run(self):
        self.report["before"] = self.inventory()
        self.report["relations_before"] = self.relation_inventory()
        self.oracle.token = self.reference.login()
        prefix = "OM_RELATION_" + secrets.token_hex(8).upper()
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
                        typeId=type_id(namespace + "_REFERENCE"),
                        spaceId=space,
                    )
                    for code in ("B", "C", "D")
                ],
            )
            if (
                not isinstance(self.references, list)
                or len(self.references) != 3
                or any("permId" not in r for r in self.references)
            ):
                raise RuntimeError("Unexpected native reference identities")
            self.report["reference_ids"] = self.references
            self.save()
            sample = self.create(
                "sample",
                code="A",
                typeId=type_id(namespace + "_RECORD"),
                spaceId=space,
                projectId=project,
                experimentId=collection,
                properties={
                    namespace + "_VARCHAR": "relation probe",
                    namespace + "_SAMPLE": self.references[0]["permId"],
                    namespace + "_MULTI_SAMPLE": [r["permId"] for r in self.references[:2]],
                },
            )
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
                        code=prefix + "_" + code,
                        dataSetKind="CONTAINER",
                        typeId=type_id(namespace + "_DATA", "DATA_SET"),
                        experimentId=collection,
                        dataStoreId=dto("datastore.id.DataStorePermId", permId=self.datastore),
                    )
                    for code in ("B", "C")
                ],
            )
            if (
                not isinstance(self.datasets, list)
                or len(self.datasets) != 2
                or any("permId" not in r for r in self.datasets)
            ):
                raise RuntimeError("Unexpected native dataset identities")
            self.report["extra_dataset_ids"] = self.datasets
            self.save()
            self.capture("before_relations")
            for kind, a, b, c in [
                ("sample", sample, *self.references[:2]),
                ("dataset", dataset, *self.datasets),
            ]:
                for label, identity, field, operation, targets in [
                    ("add_parent", a, "parentIds", "Add", [b]),
                    ("duplicate_parent", a, "parentIds", "Add", [b]),
                    ("add_child", a, "childIds", "Add", [c]),
                    ("cycle", c, "childIds", "Add", [b]),
                    ("self", a, "parentIds", "Add", [a]),
                    ("remove_parent", a, "parentIds", "Remove", [b]),
                    ("remove_absent", a, "parentIds", "Remove", [b]),
                    ("readd_parent", a, "parentIds", "Add", [b]),
                ]:
                    self.observed_update(
                        kind + "_" + label, kind, identity, **{field: action(operation, targets)}
                    )
            self.observed_update(
                "semantic_add",
                "sample",
                sample,
                properties={namespace + "_MULTI_SAMPLE": [r["permId"] for r in self.references]},
            )
            self.observed_update(
                "semantic_remove",
                "sample",
                sample,
                properties={
                    namespace + "_MULTI_SAMPLE": [r["permId"] for r in self.references[1:]],
                    namespace + "_SAMPLE": None,
                },
            )
            # Clear provenance first so cleanup does not depend on deletion
            # cascading rules, which are observed separately in lifecycle work.
            for kind, identities, cls, plural, key in [
                ("sample", [sample, *self.references], "Sample", "Samples", "sampleId"),
                ("dataset", [dataset, *self.datasets], "DataSet", "DataSets", "dataSetId"),
            ]:
                self.request(
                    "update" + plural,
                    [
                        dto(
                            f"{kind}.update.{cls}Update",
                            **{key: identity},
                            parentIds=action("Set", []),
                            childIds=action("Set", []),
                        )
                        for identity in identities
                    ],
                )
            deletion = self.request(
                "deleteDataSets",
                self.datasets,
                dto("dataset.delete.DataSetDeletionOptions", reason="OpenMIS relation probe"),
            )
            self.report["extra_dataset_deletion"] = deletion
            self.save()
            self.request("confirmDeletions", [deletion])
            self.cleanup()
            self.report["after"] = self.inventory()
            self.report["relations_after"] = self.relation_inventory()
            if (
                self.report["before"] != self.report["after"]
                or self.report["relations_before"] != self.report["relations_after"]
            ):
                raise RuntimeError("Native research records or relations changed outside the probe")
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
    for source in [Path(__file__), Path(__file__).with_name("native_mutation_probe.py")]:
        archived = output / source.name
        archived.write_bytes(source.read_bytes())
        sources[source.name] = {"artifact": str(archived), "sha256": digest(archived)}
    manifest = {
        "format": "openmis.native-relation-oracle/1",
        "sources": sources,
        "seed_sha256": digest(absolute(args.seed_profile)),
        "server_library_sha256": server_digest,
        "datastore": args.datastore,
        "compatibility_certified": False,
    }
    write_json(output / "manifest.json", manifest)
    RelationProbe(reference, seed, output, args.datastore).run()
    manifest.update(complete=True, observation_sha256=digest(output / "observation.json"))
    write_json(output / "manifest.json", manifest)
    print(f"Native relations observed and probes removed; evidence: {output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference-config", "seed-profile", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--fixture-only", action="store_true", required=True)
    parser.add_argument("--datastore", required=True)
    try:
        run(parser.parse_args())
    except (OSError, ValueError, RuntimeError) as error:
        parser.exit(1, f"Native relation probe failed: {error}\n")


if __name__ == "__main__":
    main()
