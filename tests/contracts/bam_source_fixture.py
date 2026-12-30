"""Independent, deliberately non-importable source and export examples for preparation."""

from copy import deepcopy

SOURCE = """
from bam_masterdata.metadata.definitions import (
    ObjectTypeDef, CollectionTypeDef, VocabularyTypeDef,
    PropertyTypeAssignment, VocabularyTerm,
)
from bam_masterdata.metadata.entities import ObjectType, CollectionType, VocabularyType

raise RuntimeError("An independent source inventory must never execute model code")

class Specimen(ObjectType):
    defs = ObjectTypeDef(code="SPECIMEN", description="Specimen//Probe", generated_code_prefix="SP", auto_generate_codes=True)
    length = PropertyTypeAssignment(code="LENGTH", data_type="REAL", property_label="Length", units="mm", mandatory=True, section="Dimensions")
    labels = PropertyTypeAssignment(code="LABELS", data_type="VARCHAR", property_label="Labels", multivalued=True)
    payload = PropertyTypeAssignment(code="PAYLOAD", data_type="JSON", property_label="JSON payload")
    state = PropertyTypeAssignment(code="STATE", data_type="CONTROLLEDVOCABULARY", property_label="State", vocabulary_code="STATES")

class Child(Specimen):
    defs = ObjectTypeDef(code="CHILD", description="Child", prev_versions=["CHILD_OLD:v0"], iri=["https://example.invalid/Child"])
    length = PropertyTypeAssignment(code="LENGTH", data_type="REAL", property_label="Length", units="mm", mandatory=False, section="Optional dimensions")
    source = PropertyTypeAssignment(code="SOURCE", data_type="SAMPLE", property_label="Source", object_code="SPECIMEN")

class Experiment(CollectionType):
    defs = CollectionTypeDef(code="EXPERIMENT", description="Experiment")

class States(VocabularyType):
    defs = VocabularyTypeDef(code="STATES", description="States")
    fresh = VocabularyTerm(code="FRESH", label="Fresh", description="Unused", official=True, ordinal=0)
"""


def prop(code, datatype, label, **extra):
    return {
        "code": code,
        "data_type": datatype,
        "property_label": label,
        "description": "",
        "mandatory": False,
        "show_in_edit_views": True,
        "section": "",
        "multivalued": False,
        "units": None,
        "vocabulary_code": None,
        "object_code": None,
        **extra,
    }


def exported():
    properties = [
        prop("LENGTH", "REAL", "Length in [mm]", units="mm", mandatory=True, section="Dimensions"),
        prop("LABELS", "VARCHAR", "Labels", multivalued=True),
        prop("PAYLOAD", "JSON", "JSON payload"),
        prop("STATE", "CONTROLLEDVOCABULARY", "State", vocabulary_code="STATES"),
    ]
    child = deepcopy(properties)
    child[0].update(mandatory=False, section="Optional dimensions")
    child.append(prop("SOURCE", "SAMPLE", "Source", object_code="SPECIMEN"))
    # This key is a Python module name, deliberately unrelated to entity kinds.
    return {
        "arbitrary_module": {
            "SPECIMEN": {
                "defs": {
                    "code": "SPECIMEN",
                    "description": "Specimen//Probe",
                    "generated_code_prefix": "SP",
                    "auto_generate_codes": True,
                },
                "properties": properties,
            },
            "CHILD": {
                "defs": {
                    "code": "CHILD",
                    "description": "Child",
                    "prev_versions": ["CHILD_OLD:v0"],
                    "iri": ["https://example.invalid/Child"],
                },
                "properties": child,
            },
            "EXPERIMENT": {
                "defs": {"code": "EXPERIMENT", "description": "Experiment"},
                "properties": [],
            },
            "STATES": {
                "defs": {"code": "STATES", "description": "States"},
                "terms": [
                    {
                        "code": "FRESH",
                        "label": "Fresh",
                        "description": "Unused",
                        "official": True,
                        "ordinal": 0,
                    }
                ],
            },
        }
    }


def source_tree(root):
    catalog = root / "model"
    catalog.mkdir(parents=True)
    (catalog / "arbitrary_module.py").write_text(SOURCE)
    return root
