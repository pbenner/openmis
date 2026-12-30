"""Independent Java V3 readback after the Rust generation is physically retired."""

from compatibility_comparison import Graph, canonical_scalar
from compatibility_oracle import fetch
from native_oracle import dto, request_identities


def expected(record):
    return {
        "id": record["id"],
        "code": record["code"],
        "type": record["type_code"],
        "properties": {k: canonical_scalar(v) for k, v in record["properties"].items()},
    }


def read(reference, ids):
    token = reference.login()
    try:
        raw = reference.rpc(
            "getSamples",
            request_identities(
                [
                    token,
                    [dto("sample.id.SamplePermId", permId=i) for i in ids],
                    fetch(
                        "sample",
                        "Sample",
                        properties=fetch("property", "Property"),
                        type=fetch("sample", "SampleType"),
                        parents=fetch("sample", "Sample"),
                        children=fetch("sample", "Sample"),
                        space=fetch("space", "Space"),
                        project=fetch("project", "Project"),
                        experiment=fetch("experiment", "Experiment"),
                    ),
                ]
            ),
        )
        graph = Graph(raw)
        result = {}
        for item in raw.values():
            v = graph.object(item)
            if v is None:
                continue
            identity = graph.identity(v)
            result[identity] = {
                "id": identity,
                "code": v["code"],
                "type": graph.object(v["type"])["code"],
                "properties": v["properties"],
                "parents": sorted(graph.identity(p) for p in v["parents"]),
                "children": sorted(graph.identity(p) for p in v["children"]),
            }
        assert set(result) == set(ids)
        return result
    finally:
        reference.rpc("logout", [token])
