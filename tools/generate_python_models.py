"""Generate Python structural models and package the authoritative offline schemas."""

import argparse
import json
import keyword
import re
from pathlib import Path


def pascal(name):
    return "".join(word[:1].upper() + word[1:] for word in re.split(r"[^a-zA-Z0-9]+", name))


def field_name(name):
    return name + "_" if keyword.iskeyword(name) or name in {"from_json", "to_json"} else name


def generate(root):
    source = root / "specs/001-openmis-foundation/contracts"
    destination = root / "python/openmis/src/openmis"
    schemas = {
        name: json.loads((source / name).read_text())
        for name in ("openapi.json", "model-bundle.schema.json")
    }
    names = {"model-bundle.schema.json#": "ModelBundle"}
    for name in schemas["openapi.json"]["components"]["schemas"]:
        names["openapi.json#/components/schemas/" + name] = name
    for name in schemas["model-bundle.schema.json"]["$defs"]:
        names["model-bundle.schema.json#/$defs/" + name] = "Bundle" + name
    classes, aliases, registry = {}, {}, {}

    def kind(schema, ref, hint, named=False):
        if ref in classes or ref in aliases:
            return repr(names[ref])
        name = names.get(ref, hint)
        if "$ref" in schema:
            target = schema["$ref"]
            target = (
                ref.split("#")[0] + target
                if target.startswith("#")
                else target.removeprefix("./") + "#"
            )
            result = repr(names[target])
        elif schema.get("properties") is not None:
            names[ref] = name
            classes[ref] = []
            registry[ref] = name
            fields = []
            required = schema.get("required", [])
            for key, child in schema["properties"].items():
                annotation = kind(child, ref + "/properties/" + key, name + pascal(key))
                optional = key not in required
                if optional:
                    annotation = f"Union[{annotation}, UnsetType]"
                # Secret fields never appear in dataclass representations.
                secret = any(word in key.lower() for word in ("token", "password", "secret"))
                default = "default=UNSET, " if optional else ""
                fields.append(
                    f"    {field_name(key)}: {annotation} = dc_field({default}repr={not secret}, metadata={{'wire': {key!r}}})"
                )
            classes[ref] = fields
            return repr(name)
        elif "const" in schema:
            result = f"Literal[{schema['const']!r}]" if schema["const"] is not None else "None"
        elif "enum" in schema:
            result = "Literal[" + ", ".join(repr(x) for x in schema["enum"]) + "]"
        elif "oneOf" in schema or "anyOf" in schema:
            keyword_ = "oneOf" if "oneOf" in schema else "anyOf"
            variants = [
                kind(child, f"{ref}/{keyword_}/{i}", name + "Variant" + str(i + 1))
                for i, child in enumerate(schema[keyword_])
            ]
            result = "Union[" + ", ".join(variants) + "]"
        elif isinstance(schema.get("type"), list):
            result = (
                "Union["
                + ", ".join(
                    kind({**schema, "type": t}, ref + "/" + t, name + pascal(t))
                    for t in schema["type"]
                )
                + "]"
            )
        elif schema.get("type") == "array":
            result = "list[" + kind(schema.get("items", {}), ref + "/items", name + "Item") + "]"
        elif schema.get("type") == "object":
            child = schema.get("additionalProperties", {})
            result = (
                "dict[str, "
                + (
                    kind(child, ref + "/additionalProperties", name + "Value")
                    if isinstance(child, dict)
                    else "JsonValue"
                )
                + "]"
            )
        else:
            result = {
                "string": "str",
                "integer": "int",
                "number": "Decimal",
                "boolean": "bool",
                "null": "None",
            }.get(schema.get("type"), "JsonValue")
        if named:
            aliases[ref] = result
            return repr(name)
        return result

    for ref, name in list(names.items()):
        document, pointer = ref.split("#")
        schema = schemas[document]
        for part in pointer.strip("/").split("/") if pointer else []:
            schema = schema[part]
        kind(schema, ref, name, True)
    lines = [
        '"""Generated contract models. Regenerate with tools/generate_python_models.py."""',
        "from __future__ import annotations",
        "from dataclasses import dataclass, field as dc_field",
        "from decimal import Decimal",
        "from typing import ClassVar, Literal, TypeAlias, Union",
        "from ._model import Model, UNSET, UnsetType, JsonValue",
    ]
    for ref, fields in classes.items():
        lines += [
            "",
            "@dataclass(frozen=True, kw_only=True)",
            f"class {names[ref]}(Model):",
            f"    _schema_ref: ClassVar[str] = {ref!r}",
            *fields,
        ]
    for ref, annotation in aliases.items():
        if names[ref] in registry.values():
            continue
        lines += [f"{names[ref]}: TypeAlias = {annotation}"]
    lines += [
        "",
        "MODEL_TYPES: dict[str, type[Model]] = {",
        *[f"    {ref!r}: {name}," for ref, name in registry.items()],
        "}",
    ]
    (destination / "models.py").write_text("\n".join(lines) + "\n")
    resources = destination / "schema"
    resources.mkdir(exist_ok=True)
    (resources / "__init__.py").write_text(
        '"""Bundled schemas; resolution never uses the network."""\n'
    )
    for name in schemas:
        (resources / name).write_bytes((source / name).read_bytes())
    (destination / "py.typed").touch()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    generate(parser.parse_args().root)
