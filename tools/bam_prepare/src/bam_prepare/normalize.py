"""Normalize reconciled source/export data into a declarative, unapproved bundle."""

from __future__ import annotations

import copy
import json
import re
from importlib.resources import files
from typing import Any

from jsonschema import Draft202012Validator, FormatChecker

from .export import reconcile_export
from .normalize_values import ValueMappings, localized, reference, source_annotations


def bundle_schema() -> dict[str, Any]:
    value: dict[str, Any] = json.loads(
        files("bam_prepare").joinpath("model-bundle.schema.json").read_text()
    )
    return value


def validate_structure(bundle: dict[str, Any]) -> None:
    errors = Draft202012Validator(bundle_schema(), format_checker=FormatChecker()).iter_errors(
        bundle
    )
    if error := next(errors, None):
        path = ".".join(str(item) for item in error.absolute_path)
        raise ValueError(f"Invalid bundle schema at {path}: {error.validator}")


def assignment_id(owner: dict[str, Any], code: str) -> str:
    return f"{owner['kind']}/{owner['code']}/{code}"


class Normalizer:
    def __init__(self, inventory: dict[str, Any], behaviors: dict[str, Any]) -> None:
        self.inventory = inventory
        self.source = {d["id"]: d for d in inventory["definitions"]}
        self.behaviors = behaviors
        self.values = ValueMappings()
        self.definitions: dict[str, list[dict[str, Any]]] = {
            key: []
            for key in (
                "entityTypes",
                "propertyDefinitions",
                "propertyAssignments",
                "vocabularies",
                "vocabularyTerms",
                "behaviorReferences",
            )
        }
        self.mappings: dict[tuple[str, str, str], dict[str, Any]] = {}
        self.properties: dict[str, int] = {}
        self.rule_indices: dict[str, int] = {}

    def add(self, category: str, value: dict[str, Any], source: dict[str, Any], kind: str) -> str:
        index = len(self.definitions[category])
        self.definitions[category].append(value)
        pointer = f"/definitions/{category}/{index}"
        self.map(source, kind, pointer)
        return pointer

    def map(self, source: dict[str, Any], kind: str, pointer: str) -> None:
        key = (source["path"], source["symbol"], kind)
        entry = self.mappings.setdefault(
            key, {"source": source, "sourceKind": kind, "normalizedPointers": []}
        )
        if pointer not in entry["normalizedPointers"]:
            entry["normalizedPointers"].append(pointer)

    def behavior(
        self, name: str | None, kind: str, source: dict[str, Any]
    ) -> dict[str, str] | None:
        if not name:
            return None
        binding = self.behaviors.get(name)
        if not isinstance(binding, dict) or binding.get("kind") != kind:
            raise ValueError(f"Unresolved required behavior: {name}")
        digest, capability = binding.get("source_digest"), binding.get("capability")
        if not isinstance(digest, str) or re.fullmatch(r"[0-9a-f]{64}", digest) is None:
            raise ValueError(f"Missing required behavior source digest: {name}")
        if (
            not isinstance(capability, str)
            or re.fullmatch(r"[a-z][a-z0-9.-]*(?:/[a-zA-Z0-9._-]+)+", capability) is None
        ):
            raise ValueError(f"Missing required behavior capability: {name}")
        self.values.capabilities.add(capability)
        if name not in self.rule_indices:
            self.rule_indices[name] = len(self.definitions["behaviorReferences"])
            self.add(
                "behaviorReferences",
                {
                    "ref": reference(name),
                    "kind": kind,
                    "sourceReference": name,
                    "sourceCodeDigest": {"algorithm": "sha256", "value": digest},
                    "requiredCapability": capability,
                    "source": source,
                    "rawMetadata": [],
                },
                source,
                "behavior_reference",
            )
        else:
            self.map(
                source,
                "behavior_reference",
                f"/definitions/behaviorReferences/{self.rule_indices[name]}",
            )
        # A binding records the source identity and required capability. It does
        # not certify equivalent native execution or confer source approval.
        return reference(name)

    def entity(self, item: dict[str, Any]) -> None:
        source, row = item["source"], item["runtime"]["defs"]
        where, kind = source["source"], source["kind"]
        owner = reference(source["code"], kind)
        refs = {identity: reference(d["code"], d["kind"]) for identity, d in self.source.items()}
        self.add(
            "entityTypes",
            {
                "ref": owner,
                "description": localized(row, "description"),
                "previousVersions": row.get("prev_versions") or [],
                "ontologyIris": row.get("iri") or [],
                "ancestry": {
                    "declaredParents": [refs[p] for p in source["parents"]],
                    "linearization": [refs[p] for p in source["linearization"]],
                    "declaredAssignments": [
                        assignment_id(owner, m["fields"]["code"]) for m in source["members"]
                    ],
                    "effectiveAssignments": [
                        assignment_id(owner, m["runtime"]["code"]) for m in item["members"]
                    ],
                },
                "generatedCode": {
                    "autoGenerate": row.get("auto_generate_codes", True),
                    "prefix": row.get("generated_code_prefix") or source["code"][:3],
                    "behavior": None,
                }
                if kind == "object"
                else None,
                "validationBehavior": self.behavior(
                    row.get("validation_script"), "entity_validation", where
                ),
                "datasetPresentation": {
                    "mainFilePattern": row.get("main_dataset_pattern"),
                    "mainFilePath": row.get("main_dataset_path"),
                }
                if kind == "dataset"
                else None,
                "source": where,
                "rawMetadata": source_annotations(row, where),
            },
            where,
            "entity_type",
        )
        for member in item["members"]:
            self.assignment(source, owner, member, refs)

    def assignment(
        self,
        entity: dict[str, Any],
        owner: dict[str, Any],
        item: dict[str, Any],
        refs: dict[str, Any],
    ) -> None:
        member, row = item["source"], item["runtime"]
        where = member["source"]
        value = self.values.property(row, where)
        value["dynamicBehavior"] = self.behavior(
            row.get("dynamic_script"), "property_dynamic", where
        )
        if row["code"] not in self.properties:
            self.properties[row["code"]] = len(self.definitions["propertyDefinitions"])
            self.add("propertyDefinitions", value, where, "property_assignment")
        else:
            index = self.properties[row["code"]]
            original = self.definitions["propertyDefinitions"][index]
            # Source location/ID annotations differ between declarations. Actual
            # global semantics must agree across every assignment of one code.
            if any(
                original[k] != value[k]
                for k in value
                if k not in {"source", "rawMetadata", "nativeMetadata"}
            ):
                raise ValueError(f"Conflicting global source property: {row['code']}")

            def native(values: list[dict[str, Any]]) -> list[dict[str, Any]]:
                return [{k: v for k, v in item.items() if k != "source"} for item in values]

            if native(original["nativeMetadata"]) != native(value["nativeMetadata"]):
                raise ValueError(f"Conflicting global native property metadata: {row['code']}")
            self.map(where, "property_assignment", f"/definitions/propertyDefinitions/{index}")
        own = member["declared_in"] == entity["id"]
        overrides = [
            assignment_id(refs[parent], m["fields"]["code"])
            for parent in entity["linearization"]
            for m in self.source[parent]["members"]
            if own and m["attribute"] == member["attribute"]
        ]
        origin = "override" if overrides else "declared" if own else "inherited"
        source_assignment = (
            overrides[0]
            if overrides
            else None
            if own
            else assignment_id(refs[member["declared_in"]], row["code"])
        )
        self.add(
            "propertyAssignments",
            {
                "id": assignment_id(owner, row["code"]),
                "ownerType": owner,
                "property": reference(row["code"]),
                "origin": origin,
                "declaredIn": refs[member["declared_in"]],
                "sourceAssignment": source_assignment,
                "overrides": overrides,
                "required": row.get("mandatory", False),
                "visibleInEdit": row.get("show_in_edit_views", True),
                "section": {"default": row.get("section", ""), "translations": {}},
                "ordinal": row.get("ordinal"),
                "uniqueness": self.values.constraint(row.get("unique")),
                "internalAssignment": self.values.constraint(row.get("internal_assignment")),
                "source": where,
                "rawMetadata": source_annotations(row, where),
            },
            where,
            "property_assignment",
        )

    def vocabulary(self, item: dict[str, Any]) -> None:
        source, row = item["source"], item["runtime"]["defs"]
        where, identity = source["source"], reference(source["code"])
        if source["parents"]:
            raise ValueError("Vocabulary ancestry has no verified bundle representation")
        self.add(
            "vocabularies",
            {
                "ref": identity,
                "description": localized(row, "description"),
                "urlTemplate": row.get("url_template"),
                "previousVersions": row.get("prev_versions") or [],
                "ontologyIris": row.get("iri") or [],
                "source": where,
                "rawMetadata": source_annotations(row, where),
            },
            where,
            "vocabulary",
        )
        for member in item["members"]:
            row, where = member["runtime"], member["source"]["source"]
            if row.get("url_template"):
                raise ValueError(
                    "Per-term URL template requires an explicit verified representation"
                )
            self.add(
                "vocabularyTerms",
                {
                    "vocabulary": identity,
                    "code": row["code"],
                    "label": localized(row, "label"),
                    "description": localized(row, "description"),
                    "official": row.get("official", True),
                    "ordinal": row.get("ordinal"),
                    "previousVersions": row.get("prev_versions") or [],
                    "ontologyIris": row.get("iri") or [],
                    "source": where,
                    "rawMetadata": source_annotations(row, where),
                },
                where,
                "vocabulary_term",
            )


def prepare_bundle(
    inventory: dict[str, Any],
    exported: dict[str, Any],
    *,
    package: dict[str, Any],
    provenance: dict[str, Any],
    behavior_registry: dict[str, Any],
) -> dict[str, Any]:
    reconciled = reconcile_export(inventory, exported, diagnostics="")
    normalizer = Normalizer(inventory, behavior_registry)
    for item in reconciled["definitions"]:
        if item["source"]["kind"] == "vocabulary":
            normalizer.vocabulary(item)
        else:
            normalizer.entity(item)
    bundle = {
        "format": "openmis.model/1",
        "package": copy.deepcopy(package),
        "provenance": copy.deepcopy(provenance),
        "requiredCapabilities": sorted(normalizer.values.capabilities),
        "dependencies": [],
        "inventory": {
            "method": "independent-source-and-runtime",
            "sourceCounts": inventory["counts"],
            "normalizedCounts": {k: len(v) for k, v in normalizer.definitions.items()},
            "sourceFiles": inventory["source_files"],
            "mappings": list(normalizer.mappings.values()),
            "skippedDefinitions": [],
            "unrecognizedRequiredSemantics": [],
        },
        "definitions": normalizer.definitions,
        "rawMetadata": [],
    }
    validate_structure(bundle)
    return bundle
