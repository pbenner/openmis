"""Synthetic native-only observations for the pinned 7.0.0 reference.

Wire DTOs and AFS framing follow the API/client sources shipped in the release.
This module never implements or certifies OpenMIS behavior.
"""

import copy
import hashlib
import json
import secrets
import struct
import uuid
from urllib.parse import quote, urlencode

# Version-pinned native fixture protocol endpoints. Application deployment URLs
# are configured separately; these clients execute inside the isolated network.
AS_API_URL = "http://127.0.0.1:8080/openbis/openbis/rmi-application-server-v3.json"
DSS_API_URL = "http://127.0.0.1:8081/datastore_server/rmi-data-store-server-v3.json"
DSS_DOWNLOAD_ROOT = "http://127.0.0.1:8081/datastore_server/"
AFS_API_URL = "http://127.0.0.1:8085/afs-server/api"


def ensure(condition, message):
    if not condition:
        raise RuntimeError(message)


def observe_reply(response, transport_status):
    """Record native semantic outcomes without treating infrastructure failure as rejection."""
    if transport_status != 0 or not isinstance(response, dict):
        raise RuntimeError("Native observation transport failed")
    if response.get("error"):
        error = response["error"]
        kind = error.get("data", {}).get("exceptionTypeName")
        if kind != "ch.systemsx.cisd.common.exceptions.UserFailureException":
            raise RuntimeError("Unexpected native exception during observation")
        return {"accepted": False, "error": {"type": kind, "message": error.get("message")}}
    if "result" not in response:
        raise RuntimeError("Native observation has no result")
    return {"accepted": True, "result": response["result"]}


def validate_profile(profile, datatypes):
    if profile.get("profile") != "acceptance" or profile.get("release") != "7.0.0":
        raise ValueError("Unsupported native seed profile")
    if set(profile["values"]) != datatypes:
        raise ValueError("Native datatype inventory differs from seed coverage")


def require_complete(profile, results):
    for name in profile["required_cases"]:
        if results.get(name, {}).get("passed") is not True:
            raise ValueError(f"Missing native observation: {name}")


def encode_chunk(owner, source, offset, limit, data):
    def field(value):
        return struct.pack(">i", len(value)) + value

    return (
        struct.pack(">i", 1)
        + field(owner.encode())
        + field(source.encode())
        + struct.pack(">qi", offset, limit)
        + field(data)
    )


def decode_chunk(data):
    position = 0

    def take(size):
        nonlocal position
        if size < 0 or position + size > len(data):
            raise ValueError("Truncated AFS chunk")
        value = data[position : position + size]
        position += size
        return value

    def number(format_):
        return struct.unpack(format_, take(struct.calcsize(format_)))[0]

    if number(">i") != 1:
        raise ValueError("Expected one AFS chunk")

    def field():
        size = number(">i")
        return None if size == -1 else take(size)

    owner, source = field(), field()
    result = {
        "owner": owner.decode() if owner is not None else None,
        "source": source.decode() if source is not None else None,
        "offset": number(">q"),
        "limit": number(">i"),
        "data": field(),
    }
    if position != len(data):
        raise ValueError("Unexpected trailing AFS data")
    return result


def dto(name, **fields):
    return {"@type": "as.dto." + name, **fields}


def request_identities(value):
    """The native fetch-options decoder requires unique per-request @id values."""
    next_id = 0

    def visit(item):
        nonlocal next_id
        if isinstance(item, list):
            return [visit(child) for child in item]
        if not isinstance(item, dict):
            return item
        result = {key: visit(child) for key, child in item.items() if key != "@id"}
        if str(item.get("@type", "")).startswith(("as.dto.", "dss.dto.")):
            next_id += 1
            result["@id"] = next_id
        return result

    return visit(value)


def type_id(code, kind="SAMPLE"):
    return dto("entitytype.id.EntityTypePermId", permId=code, entityKind=kind)


class NativeOracle:
    def __init__(self, fixture, profile, *, client_directory="private"):
        if not client_directory or any(
            c not in "abcdefghijklmnopqrstuvwxyz_-" for c in client_directory
        ):
            raise ValueError("Select one client scratch directory component")
        self.fixture = fixture
        self.profile = profile
        self.root = fixture.root
        self.prefix = profile["namespace"]
        self.results = {}
        self.token = None
        self.ids = {}
        self.client_root = fixture.root / client_directory
        self.client_mount = fixture.mount + "/" + client_directory

    def write_client(self, name, text):
        path = self.client_root / name
        path.write_text(text)
        path.chmod(0o600)

    def http(self, method, url, params=None, body=None, content_type="application/octet-stream"):
        if params:
            url += "?" + urlencode(
                {k: str(v).lower() if isinstance(v, bool) else v for k, v in params.items()}
            )
        options = [
            f"url = {json.dumps(url)}",
            f"request = {json.dumps(method)}",
            f"output = {json.dumps(self.client_mount + '/oracle-response.bin')}",
            'write-out = "%{http_code}"',
            "max-time = 60",
            "silent",
            "show-error",
        ]
        if body is not None:
            path = self.client_root / "oracle-body.bin"
            path.write_bytes(body)
            path.chmod(0o600)
            options.append(
                f"data-binary = {json.dumps('@' + self.client_mount + '/oracle-body.bin')}"
            )
            options.append(f'header = "Content-Type: {content_type}"')
        self.write_client("oracle-curl.conf", "\n".join(options) + "\n")
        result = self.fixture.execute(
            "as", ["curl", "--config", self.client_mount + "/oracle-curl.conf"]
        )
        return int(result.stdout), (self.client_root / "oracle-response.bin").read_bytes()

    def request(self, method, params, *, dss=False, expected_error=None, observe=False):
        endpoint = DSS_API_URL if dss else AS_API_URL
        payload = json.dumps(
            {"jsonrpc": "2.0", "id": 1, "method": method, "params": request_identities(params)}
        ).encode()
        self.write_client("oracle-request.json", payload.decode())
        result = self.fixture.execute(
            "as",
            [
                "curl",
                "--max-time",
                "60",
                "--fail-with-body",
                "--silent",
                "--show-error",
                "-H",
                "Content-Type: application/json",
                "--data-binary",
                f"@{self.client_mount}/oracle-request.json",
                endpoint,
            ],
            check=False,
        )
        try:
            response = json.loads(result.stdout)
        except ValueError as error:
            raise RuntimeError(
                f"Native {method} returned no JSON-RPC response (transport exit {result.returncode})"
            ) from error
        if observe:
            if expected_error is not None:
                raise ValueError("Select observation or an expected error, not both")
            return self.fixture.sanitize(observe_reply(response, result.returncode))
        if expected_error is not None:
            error = response.get("error")
            ensure(error is not None, f"Native {method} unexpectedly succeeded")
            message = json.dumps(error)
            ensure(
                any(term.lower() in message.lower() for term in expected_error),
                f"Native {method} failed for an unexpected reason",
            )
            return {"method": method, "rejected": True, "error": error}
        if response.get("error"):
            detail = self.fixture.secret_values
            message = str(response["error"])
            for value in detail:
                message = message.replace(value, "[REDACTED]")
            raise RuntimeError(f"Native {method} failed: {message[:2000]}")
        return response.get("result")

    def create(self, method, values):
        return self.request(method, [self.token, values])

    def checkpoint(self, case, evidence):
        self.results[case] = {"passed": True, **evidence}
        self.progress("running")

    def progress(self, state, error=None):
        report = {
            "profile": self.profile["profile"],
            "state": state,
            "cases": self.results,
            "identifiers": self.ids,
            "compatibility_certified": False,
        }
        if error is not None:
            report["error"] = error
        (self.root / "evidence/seed-progress.json").write_text(
            json.dumps(self.fixture.sanitize(report), indent=2) + "\n"
        )

    def setup_metadata(self):
        p = self.prefix
        terms = [
            dto("vocabulary.create.VocabularyTermCreation", code=code, label=code, official=True)
            for code in ("ONE", "TWO")
        ]
        self.create(
            "createVocabularies",
            [dto("vocabulary.create.VocabularyCreation", code=p, terms=terms, chosenFromList=True)],
        )
        self.create(
            "createSampleTypes",
            [dto("sample.create.SampleTypeCreation", code=p + "_REFERENCE", listable=True)],
        )
        properties = []
        for datatype in self.profile["values"]:
            fields = {
                "code": p + "_" + datatype,
                "label": datatype,
                "description": "Native reference fixture",
                "dataType": datatype,
            }
            if datatype == "CONTROLLEDVOCABULARY":
                fields["vocabularyId"] = dto("vocabulary.id.VocabularyPermId", permId=p)
            if datatype == "SAMPLE":
                fields["sampleTypeId"] = type_id(p + "_REFERENCE")
            properties.append(dto("property.create.PropertyTypeCreation", **fields))
        for suffix, datatype in (
            ("MULTI_SAMPLE", "SAMPLE"),
            ("MULTI_VOCAB", "CONTROLLEDVOCABULARY"),
            ("UNIQUE", "VARCHAR"),
        ):
            fields = {
                "code": p + "_" + suffix,
                "label": suffix,
                "description": suffix,
                "dataType": datatype,
                "multiValue": suffix.startswith("MULTI"),
            }
            if datatype == "SAMPLE":
                fields["sampleTypeId"] = type_id(p + "_REFERENCE")
            if datatype == "CONTROLLEDVOCABULARY":
                fields["vocabularyId"] = dto("vocabulary.id.VocabularyPermId", permId=p)
            properties.append(dto("property.create.PropertyTypeCreation", **fields))
        self.create("createPropertyTypes", properties)
        assignments = [
            dto(
                "property.create.PropertyAssignmentCreation",
                propertyTypeId=dto("property.id.PropertyTypePermId", permId=value["code"]),
                ordinal=i + 1,
                section="Native values",
                unique=value["code"].endswith("_UNIQUE"),
            )
            for i, value in enumerate(properties)
        ]
        self.create(
            "createSampleTypes",
            [
                dto(
                    "sample.create.SampleTypeCreation",
                    code=p + "_RECORD",
                    listable=True,
                    autoGeneratedCode=True,
                    generatedCodePrefix="OM",
                    propertyAssignments=assignments,
                    metaData={"fixture": "7000"},
                )
            ],
        )
        self.create(
            "createExperimentTypes",
            [dto("experiment.create.ExperimentTypeCreation", code=p + "_COLLECTION")],
        )
        self.create(
            "createDataSetTypes", [dto("dataset.create.DataSetTypeCreation", code=p + "_DATA")]
        )
        self.create(
            "createSemanticAnnotations",
            [
                dto(
                    "semanticannotation.create.SemanticAnnotationCreation",
                    propertyTypeId=dto("property.id.PropertyTypePermId", permId=p + "_REAL"),
                    predicateOntologyId="fixture",
                    predicateOntologyVersion="1",
                    predicateAccessionId="measured",
                    descriptorOntologyId="fixture",
                    descriptorOntologyVersion="1",
                    descriptorAccessionId="quantity",
                )
            ],
        )
        self.checkpoint(
            "metadata",
            {
                "datatypes": list(self.profile["values"]),
                "property_count": len(properties),
                "multi_value": ["SAMPLE", "CONTROLLEDVOCABULARY"],
                "unique_assignment": True,
                "semantic_annotation": True,
            },
        )

    def setup_records(self):
        p = self.prefix
        self.create(
            "createSpaces",
            [dto("space.create.SpaceCreation", code=code) for code in (p, p + "_OTHER")],
        )
        space = dto("space.id.SpacePermId", permId=p)
        project = self.create(
            "createProjects", [dto("project.create.ProjectCreation", code="PROJECT", spaceId=space)]
        )[0]
        experiment = self.create(
            "createExperiments",
            [
                dto(
                    "experiment.create.ExperimentCreation",
                    code="COLLECTION",
                    projectId=project,
                    typeId=type_id(p + "_COLLECTION", "EXPERIMENT"),
                    metaData={"fixture": "7000"},
                )
            ],
        )[0]
        refs = self.create(
            "createSamples",
            [
                dto(
                    "sample.create.SampleCreation",
                    code=code,
                    typeId=type_id(p + "_REFERENCE"),
                    spaceId=space,
                )
                for code in ("REF_ONE", "REF_TWO")
            ],
        )
        values = {
            p + "_" + key: copy.deepcopy(value) for key, value in self.profile["values"].items()
        }
        values[p + "_SAMPLE"] = refs[0]["permId"]
        values.update(
            {
                p + "_MULTI_SAMPLE": [ref["permId"] for ref in refs],
                p + "_MULTI_VOCAB": ["ONE", "TWO"],
                p + "_UNIQUE": "native-unique-7000",
            }
        )
        record = self.create(
            "createSamples",
            [
                dto(
                    "sample.create.SampleCreation",
                    typeId=type_id(p + "_RECORD"),
                    autoGeneratedCode=True,
                    spaceId=space,
                    projectId=project,
                    experimentId=experiment,
                    properties=values,
                    parentIds=[refs[0]],
                    metaData={"fixture": "7000", "nested": '{"key":[1,null]}'},
                )
            ],
        )[0]
        placements = self.create(
            "createSamples",
            [
                dto(
                    "sample.create.SampleCreation", code="SHARED", typeId=type_id(p + "_REFERENCE")
                ),
                dto(
                    "sample.create.SampleCreation",
                    code="PROJECT_RECORD",
                    typeId=type_id(p + "_REFERENCE"),
                    spaceId=space,
                    projectId=project,
                ),
                dto(
                    "sample.create.SampleCreation",
                    code="CONTAINER",
                    typeId=type_id(p + "_REFERENCE"),
                    spaceId=space,
                ),
            ],
        )
        component = self.create(
            "createSamples",
            [
                dto(
                    "sample.create.SampleCreation",
                    code="COMPONENT",
                    typeId=type_id(p + "_REFERENCE"),
                    spaceId=space,
                    containerId=placements[2],
                )
            ],
        )[0]
        self.ids.update(
            space=space,
            project=project,
            experiment=experiment,
            references=refs,
            record=record,
            placements=placements,
            component=component,
        )
        fetched = self.fetch_samples([record])[record["permId"]]
        ensure(fetched["code"].startswith("OM"), "Native generated code was not observed")
        ensure(
            set(values) <= set(fetched["properties"]), "Native property observations are incomplete"
        )
        for key, expected in values.items():
            actual = fetched["properties"][key]
            if isinstance(expected, bool):
                expected = str(expected).lower()
            elif isinstance(expected, (int, float)):
                expected = str(expected)
            ensure(actual == expected, f"Native property value changed: {key}")
        duplicate = dto(
            "sample.create.SampleCreation",
            typeId=type_id(p + "_RECORD"),
            autoGeneratedCode=True,
            spaceId=space,
            projectId=project,
            experimentId=experiment,
            properties={p + "_UNIQUE": "native-unique-7000"},
        )
        unique = self.request(
            "createSamples", [self.token, [duplicate]], expected_error=("unique", "already exists")
        )
        self.checkpoint("values", {"record": fetched, "unique_rejection": unique})
        self.checkpoint(
            "placements", {"shared_space_project_collection": [*placements, *refs, record]}
        )
        self.checkpoint(
            "relations",
            {
                "parent": refs[0],
                "child": record,
                "container": placements[2],
                "component": component,
                "property_references": refs,
            },
        )

    def fetch_samples(self, identifiers):
        options = dto(
            "sample.fetchoptions.SampleFetchOptions",
            properties=dto("property.fetchoptions.PropertyFetchOptions"),
            history=dto("history.fetchoptions.HistoryEntryFetchOptions"),
            type=dto("sample.fetchoptions.SampleTypeFetchOptions"),
        )
        return self.request("getSamples", [self.token, identifiers, options])

    def lifecycle(self):
        p = self.prefix
        record = self.ids["record"]
        self.create(
            "updateSamples",
            [
                dto(
                    "sample.update.SampleUpdate",
                    sampleId=record,
                    properties={p + "_VARCHAR": "Updated native value", p + "_XML": None},
                )
            ],
        )
        fetched = self.fetch_samples([record])[record["permId"]]
        ensure(
            fetched["properties"][p + "_VARCHAR"] == "Updated native value",
            "Native update was not retained",
        )
        ensure(fetched.get("history"), "Native history was not returned")
        self.checkpoint("history", {"record_after_update": fetched})
        sample = self.create(
            "createSamples",
            [
                dto(
                    "sample.create.SampleCreation",
                    code="RESTORABLE",
                    typeId=type_id(p + "_RECORD"),
                    spaceId=self.ids["space"],
                    properties={p + "_VARCHAR": "Before freeze"},
                )
            ],
        )[0]
        deletion = self.request(
            "deleteSamples",
            [
                self.token,
                [sample],
                dto("sample.delete.SampleDeletionOptions", reason="Native fixture lifecycle"),
            ],
        )
        ensure(not self.fetch_samples([sample]), "Deleted sample remained visible")
        self.request("revertDeletions", [self.token, [deletion]])
        ensure(sample["permId"] in self.fetch_samples([sample]), "Native restoration failed")
        self.ids["restored"] = sample
        self.checkpoint(
            "deletion_restore", {"sample": sample, "deletion": deletion, "restored": True}
        )
        self.create(
            "updateSamples", [dto("sample.update.SampleUpdate", sampleId=sample, freeze=True)]
        )
        rejected = self.request(
            "updateSamples",
            [
                self.token,
                [
                    dto(
                        "sample.update.SampleUpdate",
                        sampleId=sample,
                        properties={p + "_VARCHAR": "Forbidden change"},
                    )
                ],
            ],
            expected_error=("frozen", "freeze"),
        )
        protected = self.request(
            "deleteDataSetTypes",
            [
                self.token,
                [type_id("FILES", "DATA_SET")],
                dto(
                    "dataset.delete.DataSetTypeDeletionOptions",
                    reason="Native protected-type observation",
                ),
            ],
            expected_error=("internal", "managed"),
        )
        self.checkpoint(
            "protected_types",
            {
                "frozen_record": sample,
                "freeze_rejection": rejected,
                "internal_type": "FILES",
                "internal_type_rejection": protected,
            },
        )

    def afs(self, method, parameters, body=None, *, expected_status=None):
        verb = (
            "GET"
            if method in ("list", "isSessionValid", "hash")
            else "DELETE"
            if method == "delete"
            else "POST"
        )
        params = {"sessionToken": self.token, "method": method, **parameters}
        content_type = "application/octet-stream"
        if body is None and verb != "GET":
            body = urlencode(
                {
                    key: str(value).lower() if isinstance(value, bool) else value
                    for key, value in params.items()
                }
            ).encode()
            content_type = "application/x-www-form-urlencoded"
        status, response = self.http(
            verb,
            AFS_API_URL,
            params,
            body,
            content_type,
        )
        if expected_status is not None:
            ensure(status in expected_status, f"Unexpected AFS {method} status {status}")
        else:
            ensure(status == 200, f"AFS {method} failed with status {status}")
            if method in {"write", "create", "snapshot", "copy", "move", "truncate", "delete"}:
                ensure(response.strip() == b"true", f"AFS {method} did not confirm success")
        return status, response

    def files(self):
        owner = self.ids["record"]["permId"]
        data = b"OpenMIS native fixture\x00\xff\n"
        source = "/reference ü.bin"
        _, response = self.afs("write", {}, encode_chunk(owner, source, 0, len(data), data))
        ensure(response.strip() == b"true", "AFS write did not succeed")
        _, response = self.afs("read", {}, encode_chunk(owner, source, 0, len(data), b""))
        ensure(decode_chunk(response)["data"] == data, "AFS bytes changed")
        self.afs("snapshot", {"owner": owner, "source": source})
        self.afs(
            "copy",
            {"sourceOwner": owner, "source": source, "targetOwner": owner, "target": "/copy.bin"},
        )
        self.afs(
            "move",
            {
                "sourceOwner": owner,
                "source": "/copy.bin",
                "targetOwner": owner,
                "target": "/moved.bin",
            },
        )
        self.afs("truncate", {"owner": owner, "source": "/moved.bin", "size": 7})
        self.afs("delete", {"owner": owner, "source": "/moved.bin", "trash": True})
        _, listing = self.afs("list", {"owner": owner, "source": "/", "recursively": True})
        ensure(
            b".afs.snapshots" in listing and b".afs.trash" in listing,
            "AFS snapshot/trash observations are missing",
        )
        self.checkpoint(
            "afs_files",
            {
                "owner": owner,
                "source": source,
                "sha256": hashlib.sha256(data).hexdigest(),
                "listing": listing.decode(),
            },
        )
        status, missing = self.afs(
            "read",
            {},
            encode_chunk(owner, "/missing.bin", 0, 10, b""),
            expected_status=(400, 404, 500),
        )
        ensure(
            b"NoSuchFile" in missing or b"not exist" in missing,
            "Missing-file response did not identify an unavailable file",
        )
        self.checkpoint("unavailable_files", {"afs_missing_status": status})
        upload_id = str(uuid.uuid4())
        status, response = self.http(
            "POST",
            "http://127.0.0.1:8081/datastore_server/session_workspace_file_upload",
            {
                "filename": upload_id + "/native.bin",
                "id": "1",
                "startByte": 0,
                "endByte": len(data),
                "emptyFolder": "False",
                "sessionID": self.token,
            },
            data,
        )
        ensure(
            status == 200 and int(json.loads(response)["size"]) == len(data),
            "DSS upload was not confirmed",
        )
        creation = {
            "@type": "dss.dto.dataset.create.UploadedDataSetCreation",
            "typeId": type_id(self.prefix + "_DATA", "DATA_SET"),
            "sampleId": self.ids["record"],
            "uploadId": upload_id,
            "properties": {},
        }
        dataset = self.request("createUploadedDataSet", [self.token, creation], dss=True)
        ensure(dataset and dataset.get("permId"), "DSS registration did not return an ID")
        self.ids["dataset"] = dataset
        code = dataset["permId"]
        metadata = self.request(
            "getDataSets",
            [
                self.token,
                [dataset],
                dto(
                    "dataset.fetchoptions.DataSetFetchOptions",
                    physicalData=dto("dataset.fetchoptions.PhysicalDataFetchOptions"),
                ),
            ],
        )[code]
        criteria = {
            "@type": "dss.dto.datasetfile.search.DataSetFileSearchCriteria",
            "operator": "AND",
            "criteria": [
                dto(
                    "dataset.search.DataSetSearchCriteria",
                    operator="AND",
                    criteria=[
                        dto(
                            "common.search.CodeSearchCriteria",
                            fieldName="code",
                            fieldType="ATTRIBUTE",
                            fieldValue=dto("common.search.StringEqualToValue", value=code),
                        )
                    ],
                )
            ],
        }
        files = self.request(
            "searchFiles",
            [
                self.token,
                criteria,
                {"@type": "dss.dto.datasetfile.fetchoptions.DataSetFileFetchOptions"},
            ],
            dss=True,
        )["objects"]
        regular = [item for item in files if not item["directory"]]
        ensure(len(regular) == 1, "DSS registered an unexpected file inventory")
        path = regular[0]["path"]
        location = metadata["physicalData"]["location"].split("/")[-1]
        url = DSS_DOWNLOAD_ROOT + location + "/" + quote(path, safe="")
        status, downloaded = self.http("GET", url, {"sessionID": self.token})
        ensure(status == 200 and downloaded == data, "DSS download differs from uploaded bytes")
        denied_status, denied = self.afs(
            "write", {}, encode_chunk(code, "/" + path, 0, 5, b"wrong"), expected_status=(400, 403)
        )
        ensure(
            b"Write" in denied and b"rights" in denied, "DSS write failed for an unexpected reason"
        )
        status, after = self.http("GET", url, {"sessionID": self.token})
        ensure(status == 200 and after == data, "DSS bytes changed after denied AFS write")
        self.checkpoint(
            "dss_files",
            {
                "dataset": dataset,
                "physical_data": metadata["physicalData"],
                "files": files,
                "uploaded_sha256": hashlib.sha256(data).hexdigest(),
                "download_equal": True,
                "afs_write_denied_status": denied_status,
                "immutable_bytes_unchanged": True,
            },
        )
        dms = self.create(
            "createExternalDataManagementSystems",
            [
                dto(
                    "externaldms.create.ExternalDmsCreation",
                    code=self.prefix,
                    label="Unavailable external reference",
                    address="https://example.invalid/reference/",
                    addressType="URL",
                )
            ],
        )[0]
        linked, container = self.create(
            "createDataSets",
            [
                dto(
                    "dataset.create.DataSetCreation",
                    typeId=type_id(self.prefix + "_DATA", "DATA_SET"),
                    dataSetKind="LINK",
                    sampleId=self.ids["record"],
                    dataStoreId=dto("datastore.id.DataStorePermId", permId="DSS1"),
                    linkedData=dto(
                        "dataset.create.LinkedDataCreation",
                        contentCopies=[
                            dto(
                                "dataset.create.ContentCopyCreation",
                                externalDmsId=dms,
                                externalId="unavailable.bin",
                            )
                        ],
                    ),
                    autoGeneratedCode=True,
                ),
                dto(
                    "dataset.create.DataSetCreation",
                    typeId=type_id(self.prefix + "_DATA", "DATA_SET"),
                    dataSetKind="CONTAINER",
                    sampleId=self.ids["record"],
                    dataStoreId=dto("datastore.id.DataStorePermId", permId="DSS1"),
                    componentIds=[dataset],
                    autoGeneratedCode=True,
                ),
            ],
        )
        self.ids.update(linked_dataset=linked, container_dataset=container, external_dms=dms)
        observed = self.request(
            "getDataSets",
            [
                self.token,
                [dataset, linked, container],
                dto(
                    "dataset.fetchoptions.DataSetFetchOptions",
                    components=dto("dataset.fetchoptions.DataSetFetchOptions"),
                    linkedData=dto("dataset.fetchoptions.LinkedDataFetchOptions"),
                ),
            ],
        )
        ensure(
            {item["kind"] for item in observed.values()} == set(self.profile["dataset_kinds"]),
            "Native dataset kinds are incompletely seeded",
        )
        self.results["dss_files"]["dataset_kinds"] = observed
        self.results["unavailable_files"]["unavailable_external_reference"] = linked
        self.progress("running")

    def authorization(self):
        user = "fixture_observer"
        password = secrets.token_urlsafe(32)
        self.fixture.secret_values.append(password)
        self.fixture.write_private(user + "-password", password)
        script = f'{self.fixture.mount}/installed/servers/openBIS-server/jetty/bin/passwd.sh add {user} -p "$(cat {self.fixture.mount}/private/{user}-password)" -e observer@example.invalid'
        self.fixture.execute("as", ["/bin/bash", "-c", script])
        self.create("createPersons", [dto("person.create.PersonCreation", userId=user)])
        group = self.create(
            "createAuthorizationGroups",
            [
                dto(
                    "authorizationgroup.create.AuthorizationGroupCreation",
                    code=self.prefix,
                    userIds=[dto("person.id.PersonPermId", permId=user)],
                )
            ],
        )[0]
        self.create(
            "createRoleAssignments",
            [
                dto(
                    "roleassignment.create.RoleAssignmentCreation",
                    authorizationGroupId=group,
                    role="OBSERVER",
                    spaceId=self.ids["space"],
                )
            ],
        )
        observer = self.request("login", [user, password])
        ensure(observer, "Native observer login failed")
        self.fixture.secret_values.append(observer)
        visible = self.request(
            "getSamples",
            [observer, [self.ids["record"]], dto("sample.fetchoptions.SampleFetchOptions")],
        )
        ensure(
            self.ids["record"]["permId"] in visible, "Native observer cannot read permitted sample"
        )
        outside = self.create(
            "createSamples",
            [
                dto(
                    "sample.create.SampleCreation",
                    code="OUTSIDE",
                    typeId=type_id(self.prefix + "_REFERENCE"),
                    spaceId=dto("space.id.SpacePermId", permId=self.prefix + "_OTHER"),
                )
            ],
        )[0]
        hidden = self.request(
            "getSamples", [observer, [outside], dto("sample.fetchoptions.SampleFetchOptions")]
        )
        ensure(not hidden, "Native observer read a sample outside its grant")
        rejection = self.request(
            "createSamples",
            [
                observer,
                [
                    dto(
                        "sample.create.SampleCreation",
                        typeId=type_id(self.prefix + "_REFERENCE"),
                        code="DENIED",
                        spaceId=self.ids["space"],
                    )
                ],
            ],
            expected_error=("authorization", "permission", "role", "access"),
        )
        self.request("logout", [observer])
        self.checkpoint(
            "authorization",
            {
                "observer": user,
                "group": group,
                "permitted_read": True,
                "outside_scope_hidden": True,
                "denied_write": rejection,
            },
        )

    def unchanged(self):
        query = "SELECT id,perm_id,code,modification_timestamp FROM samples_all ORDER BY id"
        before = self.fixture.rows("openbis_prod", query)
        first = self.fetch_samples([self.ids["record"]])
        second = self.fetch_samples([self.ids["record"]])
        after = self.fixture.rows("openbis_prod", query)
        ensure(before == after and first == second, "Native observation changed research data")
        self.checkpoint(
            "unchanged_observations",
            {"before": before, "after": after, "repeated_api_read_equal": True},
        )

    def run(self, profile_name):
        ensure(profile_name == self.profile["profile"], "Unknown native seed profile")
        baseline = json.loads((self.root / "evidence/oracle.json").read_text())
        validate_profile(self.profile, {row["code"] for row in baseline["data_types"]})
        if (self.root / "evidence/seed-progress.json").exists():
            raise ValueError(
                "Native seed was already attempted; preserve it and prepare a fresh fixture"
            )
        self.token = self.fixture.login()
        try:
            self.progress("running")
            self.setup_metadata()
            self.setup_records()
            self.lifecycle()
            self.authorization()
            self.files()
            self.unchanged()
            require_complete(self.profile, self.results)
            self.progress("complete")
        except Exception as error:
            message = str(error)
            for value in self.fixture.secret_values:
                message = message.replace(value, "[REDACTED]")
            self.progress("failed", message)
            raise
        finally:
            self.request("logout", [self.token])
        self.fixture.inspect()
        print(
            "Native seed observations completed; OpenMIS compatibility remains uncertified",
            flush=True,
        )
