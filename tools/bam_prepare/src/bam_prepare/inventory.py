"""Independent AST inventory of trusted BAM source; importing it is never required."""

from __future__ import annotations

import ast
import hashlib
from pathlib import Path
from typing import Any

KINDS = {
    "ObjectTypeDef": "object",
    "CollectionTypeDef": "collection",
    "DatasetTypeDef": "dataset",
    "VocabularyTypeDef": "vocabulary",
}
MEMBERS = {"PropertyTypeAssignment": "property_assignment", "VocabularyTerm": "vocabulary_term"}
BASES = {"ObjectType", "CollectionType", "DatasetType", "VocabularyType"}
COUNT_KEYS = {
    "object": "objectDefinitions",
    "collection": "collectionDefinitions",
    "dataset": "datasetDefinitions",
    "vocabulary": "vocabularyDefinitions",
    "property_assignment": "declaredPropertyAssignments",
    "vocabulary_term": "vocabularyTerms",
}


def _call(node: ast.expr, aliases: dict[str, str]) -> tuple[str, dict[str, Any]] | None:
    if not isinstance(node, ast.Call):
        return None
    name = ast.unparse(node.func)
    name = aliases.get(name, name).rsplit(".", 1)[-1]
    if name not in KINDS and name not in MEMBERS:
        return None
    if node.args or any(k.arg is None for k in node.keywords):
        raise ValueError("Unsupported positional/dynamic definition constructor")
    fields: dict[str, Any] = {}
    for keyword in node.keywords:
        assert keyword.arg is not None
        try:
            fields[keyword.arg] = ast.literal_eval(keyword.value)
        except (ValueError, TypeError) as error:
            raise ValueError(f"Nonliteral required source field: {keyword.arg}") from error
    if not isinstance(fields.get("code"), str) or not fields["code"]:
        raise ValueError("A source definition requires an independently readable code")
    return name, fields


def _module(path: str) -> str:
    return str(Path(path).with_suffix("")).replace("/", ".")


def inventory_source(source_root: Path, catalog_path: Path) -> dict[str, Any]:
    if not source_root.is_absolute() or catalog_path.is_absolute() or ".." in catalog_path.parts:
        raise ValueError("An absolute source root and contained relative catalog path are required")
    root = source_root.resolve(strict=True)
    catalog = root / catalog_path
    if not catalog.is_dir() or not catalog.resolve().is_relative_to(root):
        raise ValueError("Catalog must be an existing directory inside the source root")
    paths = sorted(catalog.rglob("*.py"))
    if not paths or len(paths) > 2048:
        raise ValueError("Source inventory is empty or exceeds its file budget")
    definitions: list[dict[str, Any]] = []
    files: list[dict[str, Any]] = []
    module_aliases: dict[str, str] = {}
    counts = dict.fromkeys(COUNT_KEYS.values(), 0)
    total = 0
    for path in paths:
        if path.is_symlink() or path.resolve() != path:
            raise ValueError("Source inventory does not follow redirected files")
        size = path.stat().st_size
        total += size
        if size > 4_194_304 or total > 67_108_864:
            raise ValueError("Source inventory exceeds its byte budget")
        data = path.read_bytes()
        relative = path.relative_to(root).as_posix()
        tree = ast.parse(data.decode("utf-8"), filename=relative)
        aliases: dict[str, str] = {}
        for node in tree.body:
            if isinstance(node, ast.ImportFrom):
                module = node.module or ""
                if node.level:
                    parents = _module(relative).split(".")[: -node.level]
                    module = ".".join([*parents, *module.split(".")]).strip(".")
                for alias in node.names:
                    if alias.name == "*":
                        raise ValueError(
                            f"Wildcard source imports cannot be reconciled: {relative}"
                        )
                    aliases[alias.asname or alias.name] = module + "." + alias.name
            elif isinstance(node, ast.Import):
                for alias in node.names:
                    aliases[alias.asname or alias.name] = alias.name
        module_aliases.update(
            {_module(relative) + "." + name: target for name, target in aliases.items()}
        )
        recognized = [
            node for node in ast.walk(tree) if isinstance(node, ast.Call) and _call(node, aliases)
        ]
        consumed = 0
        for node in tree.body:
            if not isinstance(node, ast.ClassDef):
                continue
            members: list[dict[str, Any]] = []
            definition: dict[str, Any] | None = None
            for statement in node.body:
                value: ast.expr | None
                if isinstance(statement, ast.Assign):
                    targets = statement.targets
                    value = statement.value
                elif isinstance(statement, ast.AnnAssign):
                    targets = [statement.target]
                    value = statement.value
                else:
                    continue
                if value is None or (call := _call(value, aliases)) is None:
                    continue
                if len(targets) != 1 or not isinstance(targets[0], ast.Name):
                    raise ValueError("Aliased source declarations require explicit accounting")
                attribute = targets[0].id
                name, fields = call
                consumed += 1
                item = {
                    "attribute": attribute,
                    "fields": fields,
                    "source": {
                        "path": relative,
                        "symbol": node.name + "." + attribute,
                        "line": statement.lineno,
                    },
                }
                if name in KINDS:
                    if attribute != "defs" or definition is not None:
                        raise ValueError(
                            "Each source type must declare exactly one defs constructor"
                        )
                    definition = dict(item, kind=KINDS[name])
                else:
                    members.append(dict(item, kind=MEMBERS[name]))
            if definition is None:
                if members:
                    raise ValueError(
                        f"Members without an explicit type definition: {relative}:{node.name}"
                    )
                continue
            bases = []
            for base in node.bases:
                name = ast.unparse(base)
                resolved = aliases.get(name, _module(relative) + "." + name)
                if resolved.rsplit(".", 1)[-1] not in BASES:
                    bases.append(resolved)
            identity = _module(relative) + "." + node.name
            kind = definition["kind"]
            counts[COUNT_KEYS[kind]] += 1
            for member in members:
                if (kind == "vocabulary") != (member["kind"] == "vocabulary_term"):
                    raise ValueError("Source type and member constructor kinds disagree")
                counts[COUNT_KEYS[member["kind"]]] += 1
            definitions.append(
                {
                    "id": identity,
                    "kind": kind,
                    "code": definition["fields"]["code"],
                    "source": {"path": relative, "symbol": node.name, "line": node.lineno},
                    "fields": definition["fields"],
                    "parents": bases,
                    "members": members,
                    "upstream_skip_reason": "excluded source path"
                    if path.name.startswith("_") or "tmp" in path.parts
                    else None,
                }
            )
        if consumed != len(recognized):
            raise ValueError(f"Unaccounted conditional/nested source constructors: {relative}")
        files.append({"path": relative, "sha256": hashlib.sha256(data).hexdigest(), "bytes": size})
    if not definitions:
        raise ValueError("Source catalog contains no independently inventoried definitions")
    from .lineage import resolve_lineage

    resolve_lineage(definitions, module_aliases)
    return {
        "format": "openmis.bam-source-inventory/1",
        "counts": counts,
        "source_files": [item["path"] for item in files],
        "files": files,
        "definitions": definitions,
    }
