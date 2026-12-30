"""Resolve source inheritance and effective members independently of Python imports."""

from __future__ import annotations

from typing import Any


def resolve_lineage(definitions: list[dict[str, Any]], aliases: dict[str, str]) -> None:
    by_id = {d["id"]: d for d in definitions}
    identities = {(d["kind"], d["code"]) for d in definitions}
    if len(by_id) != len(definitions) or len(identities) != len(definitions):
        raise ValueError("Duplicate source identity in its native namespace")
    for definition in definitions:
        parents = []
        for parent in definition["parents"]:
            visited: set[str] = set()
            while parent not in by_id and parent in aliases:
                if parent in visited:
                    raise ValueError("Cyclic source re-export alias")
                visited.add(parent)
                parent = aliases[parent]
            parents.append(parent)
        definition["parents"] = parents
    visiting: set[str] = set()

    def linearize(identity: str) -> list[str]:
        if identity in visiting:
            raise ValueError("Source inheritance cycle")
        definition = by_id.get(identity)
        if definition is None:
            raise ValueError(f"Unresolved source ancestor: {identity}")
        if "linearization" in definition:
            return [identity, *definition["linearization"]]
        visiting.add(identity)
        parents = definition["parents"]
        if len(set(parents)) != len(parents):
            raise ValueError("Duplicate source ancestor")
        sequences = [linearize(parent) for parent in parents] + [parents.copy()]
        result = []
        while pending := [sequence for sequence in sequences if sequence]:
            candidate = next(
                (s[0] for s in pending if not any(s[0] in t[1:] for t in pending)), None
            )
            if candidate is None:
                raise ValueError("Inconsistent source inheritance precedence")
            if by_id[candidate]["kind"] != definition["kind"]:
                raise ValueError("Source ancestry crosses entity kinds")
            result.append(candidate)
            for sequence in pending:
                if sequence[0] == candidate:
                    sequence.pop(0)
        visiting.remove(identity)
        definition["linearization"] = result
        return [identity, *result]

    for definition in definitions:
        order = linearize(definition["id"])
        effective: dict[str, dict[str, Any]] = {}
        for ancestor in order:
            attributes: set[str] = set()
            for member in by_id[ancestor]["members"]:
                if member["attribute"] in attributes:
                    raise ValueError(
                        "A source declaration shadows another constructor in the same class"
                    )
                attributes.add(member["attribute"])
                effective.setdefault(member["attribute"], dict(member, declared_in=ancestor))
        values = list(effective.values())
        if len({m["fields"]["code"] for m in values}) != len(values):
            raise ValueError(f"Duplicate effective member code: {definition['id']}")
        definition["effective_members"] = values
