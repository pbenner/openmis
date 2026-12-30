"""T055: source/export/normalized coverage must agree before a catalog is usable."""

import copy
import importlib
import json
from pathlib import Path

import pytest
from contracts.bam_source_fixture import exported, source_tree
from jsonschema import Draft202012Validator, FormatChecker

ROOT = Path(__file__).resolve().parents[2]
SCHEMA = json.loads(
    (ROOT / "specs/001-openmis-foundation/contracts/model-bundle.schema.json").read_text()
)


@pytest.fixture
def modules():
    # Delayed imports let pytest report every authored requirement while its
    # implementation is absent, without marking any case skipped or passed.
    class Modules:
        def __getitem__(self, name):
            return importlib.import_module("bam_prepare." + name)

    return Modules()


@pytest.fixture
def sample(tmp_path):
    return source_tree(tmp_path / "source ü"), exported()


def inventory(modules, source):
    return modules["inventory"].inventory_source(source, Path("model"))


def prepare(modules, source, output):
    metadata = copy.deepcopy(SCHEMA["examples"][0])
    metadata["provenance"]["catalogPath"] = "model"
    return modules["normalize"].prepare_bundle(
        inventory(modules, source),
        output,
        package=metadata["package"],
        provenance=metadata["provenance"],
        behavior_registry={},
    )


def test_inventory_does_not_import_source_and_counts_declarations(modules, sample):
    source, _ = sample
    observed = inventory(modules, source)
    assert observed["counts"] == {
        "objectDefinitions": 2,
        "collectionDefinitions": 1,
        "datasetDefinitions": 0,
        "vocabularyDefinitions": 1,
        "declaredPropertyAssignments": 6,
        "vocabularyTerms": 1,
    }
    assert observed["source_files"] == ["model/arbitrary_module.py"]
    assert {d["code"]: d["kind"] for d in observed["definitions"]} == {
        "SPECIMEN": "object",
        "CHILD": "object",
        "EXPERIMENT": "collection",
        "STATES": "vocabulary",
    }


def test_source_inventory_includes_files_the_exporter_would_skip(modules, sample):
    source, _ = sample
    hidden = source / "model/tmp/_hidden.py"
    hidden.parent.mkdir()
    hidden.write_text('class Hidden(ObjectType):\n    defs = ObjectTypeDef(code="HIDDEN")\n')
    observed = inventory(modules, source)
    assert observed["counts"]["objectDefinitions"] == 3
    assert "model/tmp/_hidden.py" in observed["source_files"]
    with pytest.raises(ValueError, match="HIDDEN|Hidden|skip"):
        modules["export"].reconcile_export(observed, exported(), diagnostics="")


@pytest.mark.parametrize("code", ["SPECIMEN", "CHILD", "EXPERIMENT", "STATES"])
def test_missing_exported_definition_is_not_success(modules, sample, code):
    source, output = sample
    del output["arbitrary_module"][code]
    with pytest.raises(ValueError, match="missing|omitted|inventory"):
        modules["export"].reconcile_export(inventory(modules, source), output, diagnostics="")


def test_success_exit_does_not_hide_reported_class_failure(modules, sample):
    source, output = sample
    with pytest.raises(ValueError, match="Failed to process|export.*fail"):
        modules["export"].reconcile_export(
            inventory(modules, source),
            output,
            diagnostics="Failed to process class Extra in model/extra.py: invalid unit",
        )


@pytest.mark.parametrize("code,member", [("SPECIMEN", "LABELS"), ("CHILD", "PAYLOAD")])
def test_missing_declared_or_inherited_property_is_rejected(modules, sample, code, member):
    source, output = sample
    row = output["arbitrary_module"][code]
    row["properties"] = [p for p in row["properties"] if p["code"] != member]
    with pytest.raises(ValueError, match="assignment|property|member"):
        prepare(modules, source, output)


def test_missing_term_and_uninventoried_definition_are_rejected(modules, sample):
    source, output = sample
    output["arbitrary_module"]["STATES"]["terms"] = []
    with pytest.raises(ValueError, match="term"):
        prepare(modules, source, output)
    output = exported()
    output["arbitrary_module"]["INVENTED"] = {"defs": {"code": "INVENTED"}, "properties": []}
    with pytest.raises(ValueError, match="unexpected|uninventoried|inventory"):
        prepare(modules, source, output)


def test_normalized_bundle_preserves_semantics_and_independent_accounting(modules, sample):
    source, output = sample
    bundle = prepare(modules, source, output)
    Draft202012Validator(SCHEMA, format_checker=FormatChecker()).validate(bundle)
    definitions = bundle["definitions"]
    properties = {p["ref"]["code"]: p for p in definitions["propertyDefinitions"]}
    assert properties["LENGTH"]["units"] == {
        "symbol": "mm",
        "sourceSyntax": "pint",
        "labelIncludesUnits": True,
        "valueConversion": "none",
    }
    assert properties["LABELS"]["multiplicity"]["mode"] == "multiple"
    assert properties["PAYLOAD"]["dataType"] == "JSON"
    assert properties["PAYLOAD"]["multiplicity"]["mode"] == "single"
    assert properties["SOURCE"]["referenceTarget"]["code"] == "SPECIMEN"
    assert properties["STATE"]["vocabulary"]["code"] == "STATES"
    entities = {e["ref"]["code"]: e for e in definitions["entityTypes"]}
    child = entities["CHILD"]
    assert child["ancestry"]["declaredParents"] == [entities["SPECIMEN"]["ref"]]
    assert child["ancestry"]["linearization"] == [entities["SPECIMEN"]["ref"]]
    assert child["previousVersions"] == ["CHILD_OLD:v0"]
    assert child["ontologyIris"] == ["https://example.invalid/Child"]
    assignments = {
        (a["ownerType"]["code"], a["property"]["code"]): a
        for a in definitions["propertyAssignments"]
    }
    assert assignments["CHILD", "LENGTH"]["origin"] == "override"
    assert assignments["CHILD", "LENGTH"]["required"] is False
    assert assignments["SPECIMEN", "LENGTH"]["required"] is True
    assert assignments["CHILD", "LABELS"]["origin"] == "inherited"
    assert assignments["CHILD", "LABELS"]["declaredIn"]["code"] == "SPECIMEN"
    assert bundle["inventory"]["sourceCounts"]["declaredPropertyAssignments"] == 6
    assert bundle["inventory"]["normalizedCounts"]["propertyAssignments"] == 9
    assert bundle["inventory"]["skippedDefinitions"] == []
    assert bundle["inventory"]["unrecognizedRequiredSemantics"] == []
    for mapping in bundle["inventory"]["mappings"]:
        for pointer in mapping["normalizedPointers"]:
            _, section, category, index = pointer.split("/")
            assert bundle[section][category][int(index)]


@pytest.mark.parametrize(
    "field,value", [("units", "s"), ("data_type", "INTEGER"), ("multivalued", True)]
)
def test_changed_exported_semantics_cannot_hide_behind_matching_counts(
    modules, sample, field, value
):
    source, output = sample
    output["arbitrary_module"]["SPECIMEN"]["properties"][0][field] = value
    with pytest.raises(ValueError, match="source|conflict|mismatch"):
        prepare(modules, source, output)


def test_missing_required_behavior_is_preserved_as_a_blocker(modules, sample):
    source, output = sample
    path = source / "model/arbitrary_module.py"
    path.write_text(
        path.read_text().replace(
            'code="EXPERIMENT", description="Experiment"',
            'code="EXPERIMENT", description="Experiment", validation_script="EXPERIMENT.range"',
        )
    )
    output["arbitrary_module"]["EXPERIMENT"]["defs"]["validation_script"] = "EXPERIMENT.range"
    with pytest.raises(ValueError, match="EXPERIMENT.range|behavior|capability"):
        prepare(modules, source, output)


def test_unknown_required_semantics_cannot_be_relegated_to_raw_metadata(modules, sample):
    source, output = sample
    output["arbitrary_module"]["SPECIMEN"]["properties"][0]["unknown_validation"] = "required"
    with pytest.raises(ValueError, match="unknown|unsupported|unrecognized"):
        prepare(modules, source, output)


def test_tmp_component_is_diagnosed_before_the_upstream_export_runs(modules, tmp_path):
    source = source_tree(tmp_path / "tmp/source")
    with pytest.raises(ValueError, match="tmp.*(component|directory)|component.*tmp"):
        modules["export"].validate_export_paths(
            source / "model", tmp_path / "export", tmp_path / "scratch"
        )


def test_schema_validation_rejects_an_invalid_preparation_timestamp(modules, sample):
    source, output = sample
    metadata = copy.deepcopy(SCHEMA["examples"][0])
    metadata["provenance"]["preparedAt"] = "yesterday"
    with pytest.raises(ValueError, match="preparedAt|date-time|schema"):
        modules["normalize"].prepare_bundle(
            inventory(modules, source),
            output,
            package=metadata["package"],
            provenance=metadata["provenance"],
            behavior_registry={},
        )
