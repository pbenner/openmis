"""Read actual AS/DSS/AFS content through their native APIs for differential evidence."""

import hashlib
from urllib.parse import quote

from compatibility_comparison import Graph
from native_oracle import DSS_DOWNLOAD_ROOT, NativeOracle, decode_chunk, dto, encode_chunk


def capture_files(reference, token, datasets, *, client_directory="private"):
    oracle = NativeOracle(reference, {"namespace": "read-only"}, client_directory=client_directory)
    oracle.token = token
    afs_ids = {
        row["code"]
        for row in reference.rows("openbis_prod", "SELECT code FROM data_all WHERE afs_data")
    }
    graph = Graph(datasets)
    output = {}
    total_bytes = 0
    for identity, raw in datasets.items():
        value = graph.object(raw)
        if value["kind"] in ("LINK", "CONTAINER"):
            output[identity] = {
                "availability": "external" if value["kind"] == "LINK" else "container",
                "items": [],
            }
            continue
        physical = graph.object(value["physicalData"])
        if physical["status"] != "AVAILABLE":
            output[identity] = {
                "availability": "archived" if physical["status"] == "ARCHIVED" else "unavailable",
                "items": [],
            }
            continue
        if identity in afs_ids:
            _, listing = oracle.afs("list", {"owner": identity, "source": "/", "recursively": True})
            entries = []
            for line in listing.decode().splitlines():
                fields = line.split("\t")
                if len(fields) != 6 or fields[0] != identity or fields[3] not in ("true", "false"):
                    raise ValueError("Unexpected native AFS listing")
                directory = fields[3] == "true"
                entries.append(
                    {
                        "path": fields[1].removeprefix("/"),
                        "directory": directory,
                        "size": 0 if directory else int(fields[4]),
                    }
                )
            raw_listing = listing.decode()
        else:
            criteria = dto(
                "dataset.search.DataSetSearchCriteria",
                operator="AND",
                criteria=[
                    dto(
                        "common.search.CodeSearchCriteria",
                        fieldName="code",
                        fieldType="ATTRIBUTE",
                        fieldValue=dto("common.search.StringEqualToValue", value=identity),
                    )
                ],
            )
            reply = oracle.request(
                "searchFiles",
                [
                    token,
                    {
                        "@type": "dss.dto.datasetfile.search.DataSetFileSearchCriteria",
                        "operator": "AND",
                        "criteria": [criteria],
                    },
                    {"@type": "dss.dto.datasetfile.fetchoptions.DataSetFileFetchOptions"},
                ],
                dss=True,
            )
            files_graph = Graph(reply)
            entries = [
                {"path": v["path"], "directory": v["directory"], "size": v["fileLength"]}
                for r in reply["objects"]
                for v in [files_graph.object(r)]
            ]
            raw_listing = reply
        for entry in entries:
            if entry["directory"]:
                continue
            total_bytes += entry["size"]
            if total_bytes > 1_048_576:
                raise ValueError("Native file observation exceeds byte budget")
            if identity in afs_ids:
                _, encoded = oracle.afs(
                    "read", {}, encode_chunk(identity, "/" + entry["path"], 0, entry["size"], b"")
                )
                chunk = decode_chunk(encoded)
                if (
                    chunk["owner"] != identity
                    or chunk["source"] != "/" + entry["path"]
                    or chunk["offset"] != 0
                ):
                    raise ValueError("Native AFS returned a different file chunk")
                data = chunk["data"]
            else:
                url = (
                    DSS_DOWNLOAD_ROOT
                    + quote(identity, safe="")
                    + "/"
                    + quote(entry["path"], safe="")
                )
                status, data = oracle.http("GET", url, {"sessionID": token})
                if status != 200:
                    raise ValueError("Native DSS download failed")
            if len(data) != entry["size"]:
                raise ValueError("Native download length differs from its listing")
            entry.update(bytes=list(data), sha256=hashlib.sha256(data).hexdigest())
        output[identity] = {
            "availability": "available",
            "items": entries,
            "raw_listing": raw_listing,
            "root_listing": "implicit" if identity in afs_ids else "explicit",
        }
    return output


def compare_files(native, adapter):
    expected, actual = {}, {}
    if set(native) != set(adapter):
        raise ValueError("Native and OpenMIS file dataset identities differ")
    for identity, value in native.items():
        expected[identity] = {
            "availability": value["availability"],
            "items": {v["path"]: v for v in value["items"]},
        }
        entries = []
        for entry in adapter[identity]["items"]:
            if (
                value.get("root_listing") == "implicit"
                and entry["path"] == ""
                and entry["directory"]
            ):
                continue  # Native AFS lists children; the bounded Rust inventory includes its root.
            entries.append(
                {
                    k: entry[k]
                    for k in ("path", "directory", "size", "bytes", "sha256")
                    if k in entry
                }
            )
        actual[identity] = {
            "availability": adapter[identity]["availability"],
            "items": {v["path"]: v for v in entries},
        }
    return {
        "native": expected,
        "openmis": actual,
        "native_origin": "native-api",
        "openmis_origin": "rust-adapter",
    }
