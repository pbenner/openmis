"""Independent native API readback of activated governance fixture definitions."""

from copy import deepcopy

from compatibility_definition_comparison import definitions
from compatibility_oracle import fetch
from governance_cases import blocked_preview, selector
from governance_http import segment
from native_fixture import write_json
from native_oracle import dto, request_identities, type_id


def all_pages(client, route):
    output = []
    cursor = None
    while True:
        page = client.get(route + "?limit=200" + ("&cursor=" + segment(cursor) if cursor else ""))
        output.extend(page["items"])
        if len(output) > 65_536:
            raise ValueError("Definition readback exceeds the fixture bound")
        cursor = page["page"]["next_cursor"]
        if not page["page"]["has_more"]:
            assert cursor is None
            return output
        assert cursor


def read_openmis(client):
    result = {k: all_pages(client, "/types/" + k) for k in ("objects", "collections", "datasets")}
    result["properties"] = all_pages(client, "/property-definitions")
    result["vocabularies"] = all_pages(client, "/vocabularies")
    result["terms"] = {
        v["code"]: all_pages(client, "/vocabularies/" + segment(v["code"]) + "/terms")
        for v in result["vocabularies"]
    }
    return {"definitions": result}


def read_native(reference):
    token = reference.login()
    result = {"definitions": {}}

    def call(method, ids, options):
        return reference.rpc(method, request_identities([token, ids, options]))

    try:
        for label, kind, name, entity, table in (
            ("objects", "sample", "SampleType", "SAMPLE", "sample_types"),
            ("collections", "experiment", "ExperimentType", "EXPERIMENT", "experiment_types"),
            ("datasets", "dataset", "DataSetType", "DATA_SET", "data_set_types"),
        ):
            options = fetch(
                kind,
                name,
                propertyAssignments=fetch(
                    "property", "PropertyAssignment", propertyType=fetch("property", "PropertyType")
                ),
                validationPlugin=fetch("plugin", "Plugin"),
            )
            result["definitions"][label] = call(
                "get" + name + "s",
                [
                    type_id(v["code"], entity)
                    for v in reference.rows("openbis_prod", f"SELECT code FROM {table} ORDER BY id")
                ],
                options,
            )
        result["definitions"]["properties"] = call(
            "getPropertyTypes",
            [
                dto("property.id.PropertyTypePermId", permId=v["code"])
                for v in reference.rows(
                    "openbis_prod", "SELECT code FROM property_types ORDER BY id"
                )
            ],
            fetch(
                "property",
                "PropertyType",
                vocabulary=fetch("vocabulary", "Vocabulary"),
                sampleType=fetch("sample", "SampleType"),
                semanticAnnotations=fetch("semanticannotation", "SemanticAnnotation"),
            ),
        )
        result["definitions"]["vocabularies"] = call(
            "getVocabularies",
            [
                dto("vocabulary.id.VocabularyPermId", permId=v["code"])
                for v in reference.rows(
                    "openbis_prod", "SELECT code FROM controlled_vocabularies ORDER BY id"
                )
            ],
            fetch("vocabulary", "Vocabulary", terms=fetch("vocabulary", "VocabularyTerm")),
        )
    finally:
        reference.rpc("logout", [token])
    return result


def roundtrip(fixture, client):
    adapter = read_openmis(client)
    write_json(fixture.root / "openmis-definitions.json", adapter)
    fixture.leave()
    native = read_native(fixture.reference)
    write_json(fixture.root / "native-definitions.json", native)
    comparison = definitions(native, adapter)
    assert comparison["native"] == comparison["openmis"], (
        "Independent native definition readback differs"
    )
    return comparison


def apply(fixture, client, preview, *, fault=None):
    status, receipt = client.request(
        "POST",
        "/model-previews/" + segment(preview["id"]) + "/apply",
        {
            "expected_model_revision": preview["current_model_revision"],
            "bundle_revision": preview["bundle_revision"],
        },
        preview["revision"],
    )
    assert status == 202 and receipt["state"] == "queued", (status, receipt)
    dispatch = fixture.dispatch(receipt["id"], fault)
    return client.get("/operations/" + segment(receipt["id"])), dispatch


def independent(fixture, client, entries, releases):
    quality = releases["org.openmis.fixtures.quality"]
    assert quality["availability"] == "available"
    bundle = deepcopy(quality["bundle"])
    bundle["definitions"]["propertyDefinitions"][0]["label"]["default"] = (
        f"Reviewed score for fixture generation {fixture.cycles.epoch}"
    )
    proposal = client.proposal(quality, bundle)
    assert blocked_preview(client, proposal) == 422
    proposal = client.review(proposal, fixture.source(proposal, entries))
    assert proposal["state"] == "approved"
    preview = client.preview(selector(proposal), client.get("/capabilities")["model_revision"])
    assert preview["can_apply"], preview["blockers"]
    receipt, dispatch = apply(fixture, client, preview)
    assert receipt["state"] == "completed" and dispatch["dispatch_status"] == "completed", (
        receipt,
        dispatch,
    )
    comparison = roundtrip(fixture, client)
    for side in ("native", "openmis"):
        assert "QUALITY_SPECIMEN" in comparison[side]["objects"]
        assert "QUALITY_SCORE" in comparison[side]["properties"]
        assert "QUALITY_STAGES" in comparison[side]["vocabularies"]
    return {
        "provider": quality["provider"],
        "provider_specific_server_branch": False,
        "catalog": {"available_before_activation": True},
        "pending_activation": "blocked",
        "approved_activation": receipt["state"],
        "native_readback": comparison["native"],
        "openmis_readback": comparison["openmis"],
        "application": receipt["result"]["value"],
    }
