"""Independent checks of native upload bytes, ownership and index observations."""

import hashlib
import zlib
from datetime import datetime

from native_oracle import ensure
from native_transfer_upload import FILES


def verify_case(case, owner):
    code = case["identity"]["permId"]
    catalog = case["catalog"]
    expected = {
        "dataset": 1,
        "physical": 1,
        "properties": 0,
        "property_history": 0,
        "relationship_history": 1,
        "copy_history": 0,
        "events": 0,
        "messages": 1,
        "pathinfo_datasets": 1,
        "pathinfo_files": 9,
        "physical_codes": 1,
    }
    ensure(
        {k: len(v) for k, v in catalog.items()} == expected,
        "Unexpected native registration effects",
    )
    dataset, physical, history = (
        catalog[k][0] for k in ("dataset", "physical", "relationship_history")
    )
    ensure(
        dataset["code"] == code
        and dataset["data_set_kind"] == "PHYSICAL"
        and dataset["afs_data"] is False
        and dataset["is_derived"] is False,
        "Physical upload flags differ",
    )
    ensure(
        physical["id"] == dataset["id"]
        and physical["size"] == sum(map(len, FILES.values()))
        and physical["status"] == "AVAILABLE"
        and physical["storage_confirmation"] is True
        and physical["h5_folders"] is False
        and physical["h5ar_folders"] is True
        and physical["is_complete"] == "U"
        and physical["speed_hint"] == -50,
        "Physical upload storage metadata differs",
    )
    ensure(
        catalog["physical_codes"][0]["locator"] == "RELATIVE_LOCATION"
        and catalog["physical_codes"][0]["format"] == "PROPRIETARY",
        "Physical storage codes differ",
    )
    for kind, field in (("object", "samp_id"), ("collection", "expe_id")):
        before = case["owners_before"].get(kind)
        ensure(
            dataset[field] == (before[0]["id"] if before else None),
            "Physical owner placement differs",
        )
        if before:
            after = case["owners_after"][kind][0]
            changes = {key for key, value in before[0].items() if after[key] != value}
            ensure(changes == {"modification_timestamp"}, "Unexpected owner modification")
    primary = "object" if "object" in owner else "collection"
    ensure(
        history["main_data_id"] == dataset["id"]
        and history["relation_type"] == "OWNED"
        and history["entity_kind"] == ("SAMPLE" if primary == "object" else "EXPERIMENT")
        and history["entity_perm_id"] == owner[primary]["permId"]
        and history["pers_id_author"] == dataset["pers_id_registerer"],
        "Physical ownership history differs",
    )
    message = catalog["messages"][0]
    ensure(
        message["type"] == "openbis.common.dataSetCreated"
        and message["meta_data"] == {"dataSetCodes": ["java.util.ArrayList", [code]]},
        "Physical creation message differs",
    )
    indexed = catalog["pathinfo_datasets"][0]
    ensure(
        indexed["code"] == code and indexed["location"] == physical["location"],
        "Pathinfo registration differs",
    )
    entries = {entry["path"]: entry for entry in case["filesystem"]}
    rows = {row["relative_path"]: row for row in catalog["pathinfo_files"]}
    ensure(len(rows) == 9 and rows.keys() == entries.keys(), "Indexed inventory differs")
    bytes_by_path = {"original/payload/" + path: data for path, data in FILES.items()}
    ensure(
        {path for path, entry in entries.items() if not entry["directory"]} == bytes_by_path.keys(),
        "Native file paths differ",
    )
    for path, row in rows.items():
        entry = entries[path]
        ensure(
            row["dase_id"] == indexed["id"]
            and row["file_name"] == (path.rsplit("/", 1)[-1] if path else code)
            and row["is_directory"] == entry["directory"],
            "Pathinfo identity differs",
        )
        parent = path.rsplit("/", 1)[0] if "/" in path else ""
        ensure(
            row["parent_id"] == (rows[parent]["id"] if path else None), "Pathinfo parent differs"
        )
        millis = round(datetime.fromisoformat(row["last_modified"]).timestamp() * 1000)
        ensure(
            millis == entry["modified_epoch_ms"], "Pathinfo modification time differs from bytes"
        )
        if entry["directory"]:
            size = sum(
                len(data)
                for name, data in bytes_by_path.items()
                if not path or name.startswith(path + "/")
            )
            ensure(
                row["size_in_bytes"] == size
                and row["checksum"] is None
                and row["checksum_crc32"] is None,
                "Directory index differs",
            )
        else:
            data = bytes_by_path[path]
            crc = zlib.crc32(data)
            if crc >= 2**31:
                crc -= 2**32
            ensure(
                row["size_in_bytes"] == entry["size_bytes"] == len(data)
                and row["checksum"] is None
                and row["checksum_crc32"] == crc
                and entry["sha256"] == hashlib.sha256(data).hexdigest(),
                "File index or bytes differ",
            )
    ensure(
        case["download_paths"] == {path: "original/payload/" + path for path in FILES},
        "Download mapping differs",
    )
    ensure(
        case["downloads"]
        == {
            path: {"size_bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}
            for path, data in FILES.items()
        },
        "Downloaded bytes differ",
    )


def verify(report):
    ensure(
        set(report["cases"]) == {"collection", "space_object", "bound_object"},
        "Missing physical owner case",
    )
    for name, case in report["cases"].items():
        verify_case(case, report["owners"][name])
