"""Independent Java/DSS observations after guided-registration writer retirement."""

from compatibility_oracle import fetch
from files_crash import sha
from governance_http import segment
from native_lifecycle_physical import datastore_base
from native_oracle import NativeOracle, dto
from native_transfer_catalog import catalog


def native(fixture, results, original):
    oracle = NativeOracle(fixture.reference, {"namespace": "OM_FILES"}, client_directory="client")
    oracle.token = fixture.reference.login()
    readback = {}
    try:
        for label, result in results.items():
            code = result["entity_id"]
            records = oracle.request(
                "getDataSets",
                [
                    oracle.token,
                    [dto("dataset.id.DataSetPermId", permId=code)],
                    fetch("dataset", "DataSet", properties=fetch("property", "Property")),
                ],
            )
            assert len(records) == 1
            properties = next(iter(records.values()))["properties"]
            assert properties == {"FILES_SCORE": "9007199254740993", "FILES_STAGE": "RECEIVED"}
            observed = catalog(fixture.reference, code)
            assert len(observed["dataset"]) == len(observed["physical"]) == 1
            files = [r for r in observed["pathinfo_files"] if not r["is_directory"]]
            assert len(files) == 1
            store = observed["physical_codes"][0]["store"]
            status, body = oracle.http(
                "GET",
                datastore_base(fixture.reference, store)
                + segment(code)
                + "/"
                + segment(files[0]["relative_path"]),
                {"sessionID": oracle.token},
            )
            assert status == 200 and body == original
            readback[label] = {
                "entity_id": code,
                "native_properties": properties,
                "size_bytes": len(body),
                "sha256": sha(body),
                "process_fields_in_native_properties": False,
            }
    finally:
        fixture.reference.rpc("logout", [oracle.token])
    return readback
