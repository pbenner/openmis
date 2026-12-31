"""Precision-preserving model conversion and offline shared-contract validation."""

from __future__ import annotations

import json
from dataclasses import dataclass, fields
from decimal import Decimal
from enum import Enum
from functools import lru_cache
from importlib.resources import files
from typing import Any, ClassVar, Self, TypeAlias, cast

from jsonschema import Draft202012Validator, FormatChecker
from referencing import Registry, Resource

from .errors import ProtocolError, UnsupportedVariant

JsonValue: TypeAlias = (
    None | bool | int | Decimal | str | list["JsonValue"] | dict[str, "JsonValue"]
)


class UnsetType(Enum):
    UNSET = "UNSET"


UNSET = UnsetType.UNSET
BASE = "https://openmis.invalid/contracts/"


@dataclass(frozen=True, kw_only=True)
class Model:
    _schema_ref: ClassVar[str]

    @classmethod
    def from_json(cls, text: str) -> Self:
        return cast(Self, decode(cls._schema_ref, text))

    def to_json(self) -> str:
        value = plain(self)
        validate(self._schema_ref, value)
        return dumps(value)


def plain(value: Any) -> Any:
    if isinstance(value, Model):
        return {
            field.metadata["wire"]: plain(getattr(value, field.name))
            for field in fields(value)
            if getattr(value, field.name) is not UNSET
        }
    if isinstance(value, (list, tuple)):
        return [plain(item) for item in value]
    if isinstance(value, dict):
        return {key: plain(item) for key, item in value.items()}
    return value


def dumps(value: Any) -> str:
    if isinstance(value, Decimal):
        if not value.is_finite():
            raise ProtocolError("JSON")
        return str(value)
    if isinstance(value, dict):
        if any(not isinstance(key, str) for key in value):
            raise ProtocolError("JSON")
        return (
            "{"
            + ",".join(
                json.dumps(key, ensure_ascii=False) + ":" + dumps(item)
                for key, item in value.items()
            )
            + "}"
        )
    if isinstance(value, list):
        return "[" + ",".join(dumps(item) for item in value) + "]"
    try:
        return json.dumps(value, ensure_ascii=False, allow_nan=False, separators=(",", ":"))
    except (TypeError, ValueError):
        raise ProtocolError("JSON") from None


def loads(text: str) -> Any:
    def unique(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
        result: dict[str, Any] = {}
        for key, value in pairs:
            if key in result:
                raise ProtocolError("JSON")
            result[key] = value
        return result

    def invalid(_: str) -> None:
        raise ProtocolError("JSON")

    try:
        return json.loads(
            text, parse_float=Decimal, parse_constant=invalid, object_pairs_hook=unique
        )
    except (ValueError, RecursionError):
        raise ProtocolError("JSON") from None


@lru_cache(maxsize=1)
def catalog() -> tuple[dict[str, Any], Registry[Any]]:
    documents = {
        name: json.loads(files("openmis.schema").joinpath(name).read_text())
        for name in ("openapi.json", "model-bundle.schema.json")
    }
    api = {"$schema": "https://json-schema.org/draft/2020-12/schema", **documents["openapi.json"]}
    bundle = documents["model-bundle.schema.json"]
    registry: Registry[Any] = Registry().with_resources(
        [
            (BASE + "openapi.json", Resource.from_contents(api)),
            (BASE + "model-bundle.schema.json", Resource.from_contents(bundle)),
            (bundle["$id"], Resource.from_contents(bundle)),
        ]
    )
    return documents, registry


@lru_cache(maxsize=2048)
def schema_at(reference: str) -> dict[str, Any]:
    document, _, pointer = reference.partition("#")
    try:
        schema = catalog()[0][document]
        for component in pointer.strip("/").split("/") if pointer else []:
            schema = (
                schema[int(component)]
                if isinstance(schema, list)
                else schema[component.replace("~1", "/").replace("~0", "~")]
            )
        return cast(dict[str, Any], schema)
    except (KeyError, IndexError, ValueError):
        raise ProtocolError("unsupported_schema") from None


@lru_cache(maxsize=2048)
def validator(reference: str) -> Draft202012Validator:
    schema_at(reference)
    return Draft202012Validator(
        {"$ref": BASE + reference}, registry=catalog()[1], format_checker=FormatChecker()
    )


def target(reference: str, ref: str) -> str:
    return reference.split("#")[0] + ref if ref.startswith("#") else ref.removeprefix("./") + "#"


def walk(reference: str, value: Any, *, convert: bool, depth: int = 0) -> Any:
    if depth > 256:
        raise ProtocolError(reference)
    reference = reference if "#" in reference else reference + "#"
    schema = schema_at(reference)
    if "$ref" in schema:
        return walk(target(reference, schema["$ref"]), value, convert=convert, depth=depth + 1)
    if "enum" in schema and value not in schema["enum"]:
        raise UnsupportedVariant(reference)
    if reference == "openapi.json#/components/schemas/JsonText":
        loads(value)
    if reference == "openapi.json#/components/schemas/UpdateEntityRequest" and not value:
        raise ProtocolError(reference)
    if reference == "openapi.json#/components/schemas/Placement":
        if (value.get("kind") == "shared") == ("parent_id" in value):
            raise ProtocolError(reference)
    if (
        reference == "openapi.json#/components/schemas/PropertyValue"
        and value.get("kind") == "array"
    ):
        if any(
            item is not None and item.get("kind") != value["element_kind"]
            for item in value["values"]
        ):
            raise ProtocolError(reference)
    if reference == "openapi.json#/components/schemas/FilterExpression":
        pending, count = [(value, 1)], 0
        while pending:
            node, level = pending.pop()
            count += 1
            if level > 8 or count > 64:
                raise ProtocolError(reference)
            pending.extend((child, level + 1) for child in node.get("filters", []))
            if "filter" in node:
                pending.append((node["filter"], level + 1))
    for keyword in ("oneOf", "anyOf"):
        if keyword in schema:
            for i, _ in enumerate(schema[keyword]):
                branch = f"{reference}/{keyword}/{i}"
                if validator(branch).is_valid(value):
                    return walk(branch, value, convert=convert, depth=depth + 1)
            raise UnsupportedVariant(reference)
    if isinstance(value, dict):
        result = {}
        for key, child in value.items():
            suffix = (
                "/properties/" + key.replace("~", "~0").replace("/", "~1")
                if key in schema.get("properties", {})
                else "/additionalProperties"
            )
            if suffix == "/additionalProperties" and not isinstance(
                schema.get("additionalProperties"), dict
            ):
                result[key] = child
            else:
                result[key] = walk(reference + suffix, child, convert=convert, depth=depth + 1)
        if convert:
            from .models import MODEL_TYPES

            model = MODEL_TYPES.get(reference)
            if model is not None:
                attributes = {field.metadata["wire"]: field.name for field in fields(model)}
                return model(**{attributes[key]: child for key, child in result.items()})
        return result
    if isinstance(value, list) and isinstance(schema.get("items"), dict):
        return [
            walk(reference + "/items", child, convert=convert, depth=depth + 1) for child in value
        ]
    return value


def _validate_structure(reference: str, value: Any) -> None:
    # Schema first ensures semantic checks only inspect structurally valid values.
    error = next(validator(reference).iter_errors(value), None)
    if error is not None:

        def variant(issue: Any) -> bool:
            return issue.validator in ("enum", "const") or any(
                variant(child) for child in issue.context
            )

        error_type = UnsupportedVariant if variant(error) else ProtocolError
        raise error_type(reference, "/" + "/".join(str(part) for part in error.absolute_path))


def validate(reference: str, value: Any) -> None:
    _validate_structure(reference, value)
    walk(reference, value, convert=False)


def decode(reference: str, text: str) -> Any:
    value = loads(text)
    _validate_structure(reference, value)
    # The conversion walk checks the same semantic constraints as the encoding walk.
    return walk(reference, value, convert=True)


def encode(reference: str, value: Any) -> str:
    value = plain(value)
    validate(reference, value)
    return dumps(value)
