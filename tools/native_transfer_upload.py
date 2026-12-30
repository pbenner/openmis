"""Native DSS registration and byte checks for a small synthetic manifest."""

import hashlib
import json
import time
import uuid
from urllib.parse import quote

from native_lifecycle_physical import datastore_base
from native_oracle import dto, ensure, type_id
from native_transfer_catalog import catalog, filesystem, owner_rows

FILES = {
    "root.bin": b"OpenMIS private physical upload\x00\xff\n",
    "nested ü/empty.bin": b"",
    "nested ü/value.bin": b"nested\x00bytes\xff",
    "sample:1/measurement": b"colon path\n",
}


def owners(oracle, namespace):
    oracle.create("createSpaces", [dto("space.create.SpaceCreation", code=namespace)])
    oracle.create("createSampleTypes", [dto("sample.create.SampleTypeCreation", code=namespace)])
    oracle.create(
        "createExperimentTypes", [dto("experiment.create.ExperimentTypeCreation", code=namespace)]
    )
    oracle.create("createDataSetTypes", [dto("dataset.create.DataSetTypeCreation", code=namespace)])
    project = oracle.create(
        "createProjects",
        [
            dto(
                "project.create.ProjectCreation",
                code="UPLOAD",
                spaceId=dto("space.id.SpacePermId", permId=namespace),
            )
        ],
    )[0]
    collection = oracle.create(
        "createExperiments",
        [
            dto(
                "experiment.create.ExperimentCreation",
                code="UPLOAD",
                typeId=type_id(namespace, "EXPERIMENT"),
                projectId=project,
            )
        ],
    )[0]
    result = {"collection": {"collection": collection}}
    for label, fields in (
        ("space_object", {"spaceId": dto("space.id.SpacePermId", permId=namespace)}),
        (
            "bound_object",
            {"spaceId": dto("space.id.SpacePermId", permId=namespace), "experimentId": collection},
        ),
    ):
        sample = oracle.create(
            "createSamples",
            [
                dto(
                    "sample.create.SampleCreation",
                    code=label.upper(),
                    typeId=type_id(namespace),
                    **fields,
                )
            ],
        )[0]
        result[label] = {"object": sample}
        if label == "bound_object":
            result[label]["collection"] = collection
    return result


def upload(oracle, namespace, owner, datastore):
    base = datastore_base(oracle.fixture, datastore)
    upload_id = str(uuid.uuid4())
    for index, (path, data) in enumerate(FILES.items()):
        status, response = oracle.http(
            "POST",
            base + "session_workspace_file_upload",
            {
                "filename": upload_id + "/payload/" + path,
                "id": str(index),
                "startByte": 0,
                "endByte": len(data),
                "emptyFolder": "False",
                "sessionID": oracle.token,
            },
            data,
        )
        ensure(
            status == 200 and int(json.loads(response)["size"]) == len(data),
            "DSS upload was not confirmed",
        )
    result = {"owners_before": owner_rows(oracle.fixture, owner)}
    fields = (
        {"sampleId": owner["object"]}
        if "object" in owner
        else {"experimentId": owner["collection"]}
    )
    identity = oracle.request(
        "createUploadedDataSet",
        [
            oracle.token,
            {
                "@type": "dss.dto.dataset.create.UploadedDataSetCreation",
                "typeId": type_id(namespace, "DATA_SET"),
                "uploadId": upload_id,
                "properties": {},
                **fields,
            },
        ],
        dss=True,
    )
    ensure(identity and identity.get("permId"), "DSS did not return a registered dataset")
    code = identity["permId"]
    result.update(identity=identity, owners_after=owner_rows(oracle.fixture, owner))
    deadline = time.monotonic() + 30
    while True:
        state = catalog(oracle.fixture, code)
        if len([r for r in state["pathinfo_files"] if not r["is_directory"]]) == len(FILES):
            break
        ensure(time.monotonic() < deadline, "Native upload indexing did not finish in time")
        time.sleep(0.25)
    result["catalog"] = state
    result["filesystem"] = filesystem(oracle.fixture, state["physical"][0])
    result["downloads"] = {}
    result["download_paths"] = {}
    for path, data in FILES.items():
        native_paths = [
            entry["path"]
            for entry in result["filesystem"]
            if not entry["directory"] and entry["path"].endswith("/" + path)
        ]
        ensure(len(native_paths) == 1, "Native upload did not preserve the logical path")
        native_path = native_paths[0]
        result["download_paths"][path] = native_path
        status, body = oracle.http(
            "GET",
            base + quote(code, safe="") + "/" + quote(native_path, safe=""),
            {"sessionID": oracle.token},
        )
        ensure(status == 200 and body == data, "DSS download differs from original bytes")
        result["downloads"][path] = {
            "size_bytes": len(body),
            "sha256": hashlib.sha256(body).hexdigest(),
        }
    # Native indexing and size reporting complete asynchronously. Retain the
    # first observation, then require a complete final registration projection.
    result["registration_catalog"] = state
    deadline = time.monotonic() + 120
    while True:
        state = catalog(oracle.fixture, code)
        if state["physical"][0]["size"] == sum(map(len, FILES.values())):
            break
        ensure(time.monotonic() < deadline, "Native upload size did not settle in time")
        time.sleep(0.25)
    result["catalog"] = state
    return result
