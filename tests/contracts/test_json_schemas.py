"""Independent JSON Schema oracle for the shared Rust wire corpus.

Cases with schema_valid explicitly separate prose-level wire invariants (such as
homogeneous arrays and JSON text parsing) from JSON Schema's structural guarantees.
No remote schema retrieval is configured.
"""

import copy
import json
from pathlib import Path

import pytest
from jsonschema import Draft202012Validator, FormatChecker
from referencing import Registry, Resource

ROOT = Path(__file__).resolve().parents[2]
CONTRACTS = ROOT / "specs/001-openmis-foundation/contracts"
API = json.loads((CONTRACTS / "openapi.json").read_text())
BUNDLE = json.loads((CONTRACTS / "model-bundle.schema.json").read_text())
CASES = json.loads(Path(__file__).with_name("wire-cases.json").read_text())
BASE = "https://openmis.invalid/contracts/"
REGISTRY = Registry().with_resources(
    [
        (
            BASE + "openapi.json",
            Resource.from_contents(
                {"$schema": "https://json-schema.org/draft/2020-12/schema", **API}
            ),
        ),
        (BASE + "model-bundle.schema.json", Resource.from_contents(BUNDLE)),
        (BUNDLE["$id"], Resource.from_contents(BUNDLE)),
    ]
)


def validator(reference):
    return Draft202012Validator(
        {"$ref": BASE + reference}, registry=REGISTRY, format_checker=FormatChecker()
    )


@pytest.mark.parametrize("case", CASES, ids=lambda case: case["name"])
def test_wire_corpus_against_schema(case):
    errors = list(validator(case["schema"]).iter_errors(case["value"]))
    assert (not errors) == case.get("schema_valid", case["valid"]), [e.message for e in errors]


def test_every_named_schema_has_a_positive_case_and_valid_definition():
    covered = {case["schema"] for case in CASES if case["valid"]}
    for name, schema in API["components"]["schemas"].items():
        Draft202012Validator.check_schema(schema)
        assert "openapi.json#/components/schemas/" + name in covered
    Draft202012Validator.check_schema(BUNDLE)
    for name in BUNDLE["$defs"]:
        assert "model-bundle.schema.json#/$defs/" + name in covered


def test_all_references_resolve_locally():
    def visit(value, resolver):
        if isinstance(value, dict):
            if "$id" in value:
                resolver = REGISTRY.resolver(value["$id"])
            if "$ref" in value:
                resolver.lookup(value["$ref"])
            for child in value.values():
                visit(child, resolver)
        elif isinstance(value, list):
            for child in value:
                visit(child, resolver)

    visit(API, REGISTRY.resolver(BASE + "openapi.json"))
    visit(BUNDLE, REGISTRY.resolver(BASE + "model-bundle.schema.json"))


@pytest.mark.parametrize("name", list(API["components"]["schemas"]))
def test_required_api_fields_cannot_be_omitted(name):
    schema = API["components"]["schemas"][name]
    example = next(case["value"] for case in CASES if case["name"] == "api_" + name)
    for field in schema.get("required", []):
        candidate = copy.deepcopy(example)
        del candidate[field]
        assert not validator("openapi.json#/components/schemas/" + name).is_valid(candidate), field
