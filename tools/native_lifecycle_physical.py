"""Physical lifecycle observations using an actual private DSS upload."""

import hashlib
import ipaddress
import json
import time
import uuid
from urllib.parse import quote, urljoin, urlsplit

from native_oracle import dto, type_id


def datastore_base(reference, code):
    code = "'" + code.replace("'", "''") + "'"
    rows = reference.rows("openbis_prod", f"SELECT remote_url FROM data_stores WHERE code={code}")
    if len(rows) != 1:
        raise ValueError("The fixture datastore must have one registered endpoint")
    address = rows[0]["remote_url"]
    endpoint = urlsplit(address)
    if (
        endpoint.scheme not in {"http", "https"}
        or not endpoint.hostname
        or endpoint.username is not None
        or endpoint.password is not None
        or endpoint.query
        or endpoint.fragment
        or endpoint.path not in {"", "/"}
        or not ipaddress.ip_address(endpoint.hostname).is_loopback
    ):
        raise ValueError("The datastore must use an unambiguous private fixture endpoint")
    # Accessing port also rejects malformed or out-of-range registrations.
    _ = endpoint.port
    return urljoin(address.rstrip("/") + "/", "datastore_server/")


def physical_row(probe, identity):
    code = "'" + identity["permId"].replace("'", "''") + "'"
    rows = probe.reference.rows(
        "openbis_prod",
        f"SELECT e.* FROM external_data e JOIN data_all d ON d.id=e.id WHERE d.code={code}",
    )
    if len(rows) != 1:
        raise RuntimeError("The uploaded physical dataset is not uniquely identified")
    return rows[0]


def observe(probe, label, action, identity, option, **fields):
    before = physical_row(probe, identity)
    try:
        probe.request(action, [identity], dto(option, **fields))
    except RuntimeError as error:
        outcome = {"accepted": False, "error": probe.reference.sanitize(str(error))[:2000]}
    else:
        outcome = {"accepted": True}
    states = []
    deadline = time.monotonic() + 30
    while True:
        state = physical_row(probe, identity)
        if not states or state != states[-1]:
            states.append(state)
        if not state["status"].endswith("_PENDING"):
            break
        if time.monotonic() >= deadline:
            raise RuntimeError("Physical lifecycle did not settle within the probe deadline")
        time.sleep(0.25)
    outcome.update(before=before, states=states)
    probe.report.setdefault("physical_lifecycle", {})[label] = outcome
    probe.capture(label)


def run(probe, owner, namespace):
    base = datastore_base(probe.reference, probe.datastore)
    upload_id = str(uuid.uuid4())
    data = b"OpenMIS private native lifecycle fixture\n"
    status, response = probe.oracle.http(
        "POST",
        base + "session_workspace_file_upload",
        {
            "filename": upload_id + "/lifecycle.bin",
            "id": "1",
            "startByte": 0,
            "endByte": len(data),
            "emptyFolder": "False",
            "sessionID": probe.oracle.token,
        },
        data,
    )
    if status != 200 or int(json.loads(response)["size"]) != len(data):
        raise RuntimeError("The private lifecycle upload was not confirmed")
    identity = probe.oracle.request(
        "createUploadedDataSet",
        [
            probe.oracle.token,
            {
                "@type": "dss.dto.dataset.create.UploadedDataSetCreation",
                "typeId": type_id(namespace + "_DATA", "DATA_SET"),
                "sampleId": owner,
                "uploadId": upload_id,
                "properties": {},
            },
        ],
        dss=True,
    )
    if not identity or not identity.get("permId"):
        raise RuntimeError("DSS did not return the registered probe identity")
    probe.datasets.append(identity)
    probe.report["physical_dataset"] = identity
    probe.report["uploaded_sha256"] = hashlib.sha256(data).hexdigest()
    probe.save()
    probe.capture("physical_registered")
    for label, action, option in [
        ("physical_locked", "lockDataSets", "dataset.lock.DataSetLockOptions"),
        ("physical_lock_again", "lockDataSets", "dataset.lock.DataSetLockOptions"),
        ("physical_unlocked", "unlockDataSets", "dataset.unlock.DataSetUnlockOptions"),
        ("physical_archive", "archiveDataSets", "dataset.archive.DataSetArchiveOptions"),
        ("physical_unarchive", "unarchiveDataSets", "dataset.unarchive.DataSetUnarchiveOptions"),
    ]:
        observe(probe, label, action, identity, option)
        if label == "physical_locked":
            probe.roundtrip("physical_delete_locked", "dataset", identity)
        elif label == "physical_unlocked":
            probe.roundtrip("physical_delete_available", "dataset", identity)
    metadata = probe.request(
        "getDataSets",
        [identity],
        dto(
            "dataset.fetchoptions.DataSetFetchOptions",
            physicalData=dto("dataset.fetchoptions.PhysicalDataFetchOptions"),
        ),
    )[identity["permId"]]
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
                        fieldValue=dto(
                            "common.search.StringEqualToValue", value=identity["permId"]
                        ),
                    )
                ],
            )
        ],
    }
    files = probe.oracle.request(
        "searchFiles",
        [
            probe.oracle.token,
            criteria,
            {
                "@type": "dss.dto.datasetfile.fetchoptions.DataSetFileFetchOptions",
            },
        ],
        dss=True,
    )["objects"]
    regular = [item for item in files if not item["directory"]]
    if len(regular) != 1:
        raise RuntimeError("The physical lifecycle probe has an unexpected file inventory")
    location = metadata["physicalData"]["location"].split("/")[-1]
    url = base + quote(location, safe="") + "/" + quote(regular[0]["path"], safe="")
    status, downloaded = probe.oracle.http("GET", url, {"sessionID": probe.oracle.token})
    if status != 200 or downloaded != data:
        raise RuntimeError("Physical lifecycle did not preserve the uploaded bytes")
    probe.report["physical_lifecycle_bytes_preserved"] = True
    probe.save()
