"""Pinned BAM field mappings; metadata never supplies executable behavior or approval."""

from __future__ import annotations

import re
from typing import Any

import pint


def reference(code: str, kind: str | None = None) -> dict[str, str]:
    result = {"namespace": "openbis", "code": code}
    if kind is not None:
        result["kind"] = kind
    return result


def localized(row: dict[str, Any], field: str) -> dict[str, Any]:
    value = row.get(field) or ""
    if not isinstance(value, str):
        raise ValueError(f"Invalid source text: {field}")
    translation = row.get(field + "_de")
    return {"default": value, "translations": {"de": translation} if translation else {}}


def source_annotations(row: dict[str, Any], source: dict[str, Any]) -> list[dict[str, Any]]:
    return [
        {
            "namespace": "bam-masterdata",
            "key": "runtime." + key,
            "value": row[key],
            "required": False,
            "source": source,
        }
        for key in ("id", "row_location")
        if key in row
    ]


class ValueMappings:
    def __init__(self) -> None:
        # Match the exact upstream unit grammar without maintaining a second
        # handwritten parser or changing values. Each preparation owns its registry.
        self.units: pint.UnitRegistry[Any] = pint.UnitRegistry()
        self.capabilities = {"openmis.model/base/1"}

    def property(self, row: dict[str, Any], source: dict[str, Any]) -> dict[str, Any]:
        datatype = row["data_type"]
        target = row.get("object_code")
        if target == "(ALL)":
            target = None
        # The inspected BAM _openbis_data_type and property registration methods
        # map OBJECT to native SAMPLE; (ALL) omits its sampleType restriction.
        if datatype == "OBJECT" and target is None:
            datatype = "SAMPLE"
        multiple = row.get("multivalued", False)
        if type(multiple) is not bool:
            raise ValueError("Source multiplicity must be a boolean")
        units = None
        if row.get("units") is not None:
            symbol = row["units"]
            if datatype not in {"REAL", "INTEGER"} or not isinstance(symbol, str):
                raise ValueError("BAM units require a REAL or INTEGER property")
            try:
                self.units.Unit(symbol)
                match = re.search(r" in \[([^\[\]]+)\]$", row["property_label"])
                if match is None or self.units.Unit(match[1]) != self.units.Unit(symbol):
                    raise ValueError("Source unit label and declared units disagree")
            except (pint.UndefinedUnitError, pint.DefinitionSyntaxError) as error:
                raise ValueError("Invalid source units") from error
            units = {
                "symbol": symbol,
                "sourceSyntax": "pint",
                "labelIncludesUnits": True,
                "valueConversion": "none",
            }
            self.capabilities.add("openmis.model/units-pint/1")
        metadata = row.get("metadata") or {}
        if not isinstance(metadata, dict) or set(metadata) - {"custom_widget"}:
            raise ValueError("Unrecognized required native property metadata")
        widget = {
            None: "default",
            "Word Processor": "word_processor",
            "Spreadsheet": "spreadsheet",
        }.get(metadata.get("custom_widget"))
        if widget is None:
            raise ValueError("Unknown native custom widget")
        if multiple:
            self.capabilities.add("openmis.model/multiple-values/1")
        if datatype == "JSON":
            self.capabilities.add("openmis.model/json/1")
        if datatype in {"OBJECT", "SAMPLE"}:
            self.capabilities.add("openmis.model/object-reference/1")
        annotations = source_annotations(row, source)
        vocabulary = row.get("vocabulary_code")
        if vocabulary and datatype != "CONTROLLEDVOCABULARY":
            # Pinned upstream _sync_property_type supplies vocabulary only for
            # CONTROLLEDVOCABULARY. Retain the inactive source annotation without
            # inventing a constraint on its VARCHAR/INTEGER value.
            annotations.append(
                {
                    "namespace": "bam-masterdata",
                    "key": "inactive.vocabulary_code",
                    "value": vocabulary,
                    "required": False,
                    "source": source,
                }
            )
            vocabulary = None
        return {
            "ref": reference(row["code"]),
            "label": localized(row, "property_label"),
            "description": localized(row, "description"),
            "dataType": datatype,
            "multiplicity": {
                "mode": "multiple" if multiple else "single",
                "minItems": 0 if multiple else None,
                "maxItems": None,
                "uniqueItems": False,
                "itemNullable": multiple,
            },
            "units": units,
            "vocabulary": reference(vocabulary) if vocabulary else None,
            "referenceTarget": reference(target, "object") if target else None,
            "dynamicBehavior": None,
            "previousVersions": row.get("prev_versions") or [],
            "ontologyIris": row.get("iri") or [],
            "widget": widget,
            "nativeMetadata": [
                {
                    "namespace": "openbis",
                    "key": key,
                    "value": value,
                    "required": False,
                    "source": source,
                }
                for key, value in sorted(metadata.items())
            ],
            "source": source,
            "rawMetadata": annotations,
        }

    def constraint(self, value: str | bool | None) -> dict[str, Any]:
        capability = "openmis.model/native-constraints/1" if value is not None else None
        if capability:
            self.capabilities.add(capability)
        return {"nativeValue": value, "requiredCapability": capability}
