"""Capture independent native API reads for the US1 differential fixture."""

import argparse
from pathlib import Path

from compatibility_file_oracle import capture_files
from native_fixture import Fixture, digest, load_config, write_json
from native_oracle import dto, request_identities, type_id


def fetch(kind, name, **fields):
    return dto(f"{kind}.fetchoptions.{name}FetchOptions", **fields)


def purged_sample_history(reference):
    # Schema 213 retains these closed intervals after native confirmDeletions.
    # ExperimentRelationshipHistoryTranslator cannot resolve/authorize the absent
    # sample, so an ordinary instance administrator does not receive them in V3.
    # An API lookup returning nothing is NOT proof: check the physical all-rows
    # table (including soft-deleted samples) and retain exact independent SQL rows.
    rows = reference.rows(
        "openbis_prod",
        """
        SELECT 'history1:experiment_relationships_history:'||h.id AS id,
               e.perm_id AS owner_id,h.entity_perm_id AS related_id,
               h.relation_type AS relation,h.pers_id_author::text AS actor_id,
               to_char(h.valid_from_timestamp AT TIME ZONE 'UTC',
                       'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS valid_from,
               to_char(h.valid_until_timestamp AT TIME ZONE 'UTC',
                       'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS valid_until
        FROM experiment_relationships_history h
        JOIN experiments_all e ON e.id=h.main_expe_id
        WHERE h.entity_kind='SAMPLE' AND h.valid_until_timestamp IS NOT NULL
          AND NOT EXISTS (SELECT 1 FROM samples_all s WHERE s.perm_id=h.entity_perm_id)
        ORDER BY h.id LIMIT 65537
    """,
    )
    if len(rows) > 65536:
        raise ValueError("Purged history evidence exceeds the row budget")
    return rows


def capture(reference, output, *, client_directory="private"):
    if not output.is_absolute() or output.exists():
        raise ValueError("Select a fresh absolute native observation directory")
    output.mkdir(mode=0o700)
    for name in (Path(__file__).name, "compatibility_file_oracle.py", "native_oracle.py"):
        source = Path(__file__).with_name(name)
        (output / name).write_bytes(source.read_bytes())
    token = reference.login()
    observations = {
        "origin": "native-api",
        "compatibility_certified": False,
        "records": {},
        "definitions": {},
    }

    def request(method, identities, options):
        return reference.rpc(method, request_identities([token, identities, options]))

    def save():
        write_json(output / "observation.json", reference.sanitize(observations))

    person = fetch("person", "Person")
    history = fetch("history", "HistoryEntry", author=person)
    project = fetch("project", "Project", space=fetch("space", "Space"))
    collection = fetch("experiment", "Experiment", project=project)
    sample = fetch(
        "sample", "Sample", space=fetch("space", "Space"), project=project, experiment=collection
    )
    try:
        observations["person_ids"] = reference.rows(
            "openbis_prod", "SELECT id,user_id FROM persons ORDER BY id"
        )
        definitions = [
            (
                "spaces",
                "space",
                "Space",
                "spaces",
                "code",
                fetch("space", "Space", registrator=person),
            ),
            (
                "projects",
                "project",
                "Project",
                "projects",
                "perm_id",
                fetch(
                    "project",
                    "Project",
                    space=fetch("space", "Space"),
                    registrator=person,
                    modifier=person,
                    history=history,
                ),
            ),
            (
                "collections",
                "experiment",
                "Experiment",
                "experiments_all",
                "perm_id",
                fetch(
                    "experiment",
                    "Experiment",
                    project=project,
                    type=fetch("experiment", "ExperimentType"),
                    properties=fetch("property", "Property"),
                    registrator=person,
                    modifier=person,
                    history=history,
                ),
            ),
            (
                "objects",
                "sample",
                "Sample",
                "samples_all",
                "perm_id",
                fetch(
                    "sample",
                    "Sample",
                    space=fetch("space", "Space"),
                    project=project,
                    experiment=collection,
                    container=sample,
                    components=sample,
                    parents=sample,
                    children=sample,
                    type=fetch("sample", "SampleType"),
                    properties=fetch("property", "Property"),
                    registrator=person,
                    modifier=person,
                    history=history,
                ),
            ),
            (
                "datasets",
                "dataset",
                "DataSet",
                "data_all",
                "code",
                fetch(
                    "dataset",
                    "DataSet",
                    sample=sample,
                    experiment=collection,
                    parents=fetch("dataset", "DataSet"),
                    children=fetch("dataset", "DataSet"),
                    containers=fetch("dataset", "DataSet"),
                    components=fetch("dataset", "DataSet"),
                    type=fetch("dataset", "DataSetType"),
                    properties=fetch("property", "Property"),
                    registrator=person,
                    modifier=person,
                    history=history,
                    dataStore=fetch("datastore", "DataStore"),
                    physicalData=fetch("dataset", "PhysicalData"),
                    linkedData=fetch("dataset", "LinkedData"),
                ),
            ),
        ]
        for label, kind, name, table, column, options in definitions:
            rows = reference.rows("openbis_prod", f"SELECT {column} AS id FROM {table} ORDER BY id")
            identities = [dto(f"{kind}.id.{name}PermId", permId=row["id"]) for row in rows]
            observations["records"][label] = request("get" + name + "s", identities, options)
            save()
        for label, kind, name, table, entity in [
            ("objects", "sample", "SampleType", "sample_types", "SAMPLE"),
            ("collections", "experiment", "ExperimentType", "experiment_types", "EXPERIMENT"),
            ("datasets", "dataset", "DataSetType", "data_set_types", "DATA_SET"),
        ]:
            rows = reference.rows("openbis_prod", f"SELECT code FROM {table} ORDER BY id")
            options = fetch(
                kind,
                name,
                propertyAssignments=fetch(
                    "property", "PropertyAssignment", propertyType=fetch("property", "PropertyType")
                ),
                validationPlugin=fetch("plugin", "Plugin"),
            )
            observations["definitions"][label] = request(
                "get" + name + "s", [type_id(row["code"], entity) for row in rows], options
            )
            save()
        rows = reference.rows("openbis_prod", "SELECT code FROM property_types ORDER BY id")
        options = fetch(
            "property",
            "PropertyType",
            vocabulary=fetch("vocabulary", "Vocabulary"),
            sampleType=fetch("sample", "SampleType"),
            semanticAnnotations=fetch("semanticannotation", "SemanticAnnotation"),
        )
        observations["definitions"]["properties"] = request(
            "getPropertyTypes",
            [dto("property.id.PropertyTypePermId", permId=r["code"]) for r in rows],
            options,
        )
        rows = reference.rows(
            "openbis_prod", "SELECT code FROM controlled_vocabularies ORDER BY id"
        )
        observations["definitions"]["vocabularies"] = request(
            "getVocabularies",
            [dto("vocabulary.id.VocabularyPermId", permId=r["code"]) for r in rows],
            fetch("vocabulary", "Vocabulary", terms=fetch("vocabulary", "VocabularyTerm")),
        )
        observations["files"] = capture_files(
            reference, token, observations["records"]["datasets"], client_directory=client_directory
        )
        observations["purged_sample_history"] = purged_sample_history(reference)
        save()
    finally:
        reference.rpc("logout", [token])
    write_json(
        output / "manifest.json",
        {
            "complete": True,
            "origin": "native-api",
            "observation_sha256": digest(output / "observation.json"),
            "source_sha256": digest(Path(__file__)),
            "compatibility_certified": False,
        },
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference-config", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    capture(Fixture(load_config(args.reference_config)), args.output)
    print("Independent native API observation captured; no compatibility certification produced.")


if __name__ == "__main__":
    main()
