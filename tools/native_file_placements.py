"""Native-only AFS registration on collection owners and collection-bound objects."""

import re

from native_file_catalog import observe, observe_owner
from native_oracle import dto, encode_chunk, ensure, type_id


def collection_row(reference, identity):
    if not re.fullmatch(r"[0-9]+-[0-9]+", identity):
        raise ValueError("Expected a synthetic native collection identity")
    return reference.rows(
        "openbis_prod", f"SELECT * FROM experiments_all WHERE perm_id='{identity}' ORDER BY id"
    )


def run(oracle, namespace):
    project = oracle.create(
        "createProjects",
        [
            dto(
                "project.create.ProjectCreation",
                code="FILES",
                spaceId=dto("space.id.SpacePermId", permId=namespace),
            )
        ],
    )[0]
    oracle.create(
        "createExperimentTypes", [dto("experiment.create.ExperimentTypeCreation", code=namespace)]
    )
    collection = oracle.create(
        "createExperiments",
        [
            dto(
                "experiment.create.ExperimentCreation",
                code="FILES",
                typeId=type_id(namespace, "EXPERIMENT"),
                projectId=project,
            )
        ],
    )[0]
    sample = oracle.create(
        "createSamples",
        [
            dto(
                "sample.create.SampleCreation",
                code="BOUND",
                typeId=type_id(namespace),
                spaceId=dto("space.id.SpacePermId", permId=namespace),
                experimentId=collection,
            )
        ],
    )[0]
    collection_id, sample_id = collection["permId"], sample["permId"]

    def rows():
        return {
            "collection": collection_row(oracle.fixture, collection_id),
            "object": observe_owner(oracle.fixture, sample_id),
        }

    result = {"collection": collection_id, "object": sample_id, "cases": {}}
    for label, identity in (("object", sample_id), ("collection", collection_id)):
        case = {"before": rows()}
        oracle.afs("write", {}, encode_chunk(identity, "/first", 0, 4, b"data"))
        case["registered"] = rows()
        case["catalog"] = observe(oracle.fixture, identity)
        oracle.afs("write", {}, encode_chunk(identity, "/first", 0, 4, b"edit"))
        case["edited"] = rows()
        case["edited_catalog"] = observe(oracle.fixture, identity)
        result["cases"][label] = case
    return result


def verify(report):
    observed = report["owner_placements"]
    ensure(set(observed["cases"]) == {"object", "collection"}, "Missing AFS owner placement case")
    for label, case in observed["cases"].items():
        data = case["catalog"]["dataset"][0]
        collection = case["before"]["collection"][0]
        sample = case["before"]["object"][0]
        ensure(
            data["code"] == observed[label] and data["afs_data"] is True,
            "AFS owner registration differs",
        )
        ensure(data["expe_id"] == collection["id"], "AFS collection placement differs")
        ensure(
            data["samp_id"] == (sample["id"] if label == "object" else None),
            "AFS sample placement differs",
        )
        for kind, before in case["before"].items():
            after = case["registered"][kind][0]
            changed = {key for key, value in after.items() if before[0].get(key) != value}
            expected = (
                {"modification_timestamp"} if kind == "collection" or label == "object" else set()
            )
            ensure(changed == expected, "Unexpected AFS owner placement modification")
        ensure(case["registered"] == case["edited"], "Later AFS edits changed owner placement rows")
        ensure(
            case["catalog"] == case["edited_catalog"],
            "Later AFS edits changed placed dataset history",
        )
