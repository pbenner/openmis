"""Generate structural Rust DTOs from the checked-in contracts.

Input/output roots are explicit overrides; defaults derive from this script's checkout.
Constraint validation remains in the shared offline boundary, never in client policy.
"""

import argparse
import json
import re
import subprocess
from pathlib import Path


def pascal(name):
    result = "".join(
        word[:1].upper() + word[1:] for word in re.split(r"[^A-Za-z0-9]+", name) if word
    )
    return "V" + result if result[:1].isdigit() else result


def field_name(name):
    value = re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", name).lower()
    return "r#" + value if value in {"type", "ref", "match", "default", "self", "async"} else value


class Generator:
    def __init__(self, schema, bundle=False):
        self.schema = schema
        self.bundle = bundle
        self.definitions = schema["$defs"] if bundle else schema["components"]["schemas"]
        self.output = {}
        self.building = set()

    def reference(self, ref):
        if ref == "./model-bundle.schema.json":
            return "crate::bundle::ModelBundle"
        name = ref.rsplit("/", 1)[-1]
        if name == "JsonValue" and self.bundle:
            return "serde_json::Value"
        return name

    def kind(self, name, schema):
        if "$ref" in schema:
            return self.reference(schema["$ref"])
        if "const" in schema:
            value = schema["const"]
            if isinstance(value, str):
                return self.enumeration(name, [value])
            return "bool" if isinstance(value, bool) else "serde_json::Value"
        if "enum" in schema:
            return self.enumeration(name, schema["enum"])
        union = schema.get("oneOf", schema.get("anyOf"))
        if union:
            non_null = [item for item in union if item.get("type") != "null"]
            if len(non_null) < len(union):
                inner = (
                    self.kind(name + "Value", non_null[0])
                    if len(non_null) == 1
                    else self.union(name + "Value", non_null)
                )
                return f"Nullable<{inner}>"
            return self.union(name, union)
        type_ = schema.get("type")
        if isinstance(type_, list):
            non_null = [item for item in type_ if item != "null"]
            inner = (
                self.kind(name + "Value", {"type": non_null[0]})
                if len(non_null) == 1
                else self.union(name + "Value", [{"type": item} for item in non_null])
            )
            return f"Nullable<{inner}>" if "null" in type_ else inner
        if type_ == "string":
            return "String"
        if type_ == "boolean":
            return "bool"
        if type_ in ("integer", "number"):
            return "serde_json::Number"
        if type_ == "array":
            return f"Vec<{self.kind(name + 'Item', schema.get('items', {}))}>"
        if type_ == "object":
            if not schema.get("properties"):
                extra = schema.get("additionalProperties", {})
                inner = (
                    self.kind(name + "Entry", extra)
                    if isinstance(extra, dict)
                    else "serde_json::Value"
                )
                return f"BTreeMap<String, {inner}>"
            return self.structure(name, schema)
        if type_ == "null":
            return "()"
        return "serde_json::Value"

    def enumeration(self, name, values):
        if not all(isinstance(value, str) for value in values):
            return "serde_json::Value"
        variants = [
            f"    #[serde(rename = {json.dumps(value)})]\n    {pascal(value)}," for value in values
        ]
        self.output[name] = (
            "#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]\npub enum "
            + name
            + " {\n"
            + "\n".join(variants)
            + "\n}\n"
        )
        return name

    def structure(self, name, schema):
        fields = []
        for field, value in schema["properties"].items():
            type_ = self.kind(name + pascal(field), value)
            if type_ == "FilterExpression":
                type_ = "Box<FilterExpression>"
            attrs = [f"#[serde(rename = {json.dumps(field)})]"]
            if field not in schema.get("required", []):
                type_ = f"Presence<{type_}>"
                attrs += ['#[serde(default, skip_serializing_if = "Presence::is_missing")]']
            fields += ["    " + "\n    ".join(attrs), f"    pub {field_name(field)}: {type_},"]
        self.output[name] = (
            "#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]\n#[serde(deny_unknown_fields)]\npub struct "
            + name
            + " {\n"
            + "\n".join(fields)
            + "\n}\n"
        )
        return name

    def union(self, name, branches):
        tagged = all(
            "properties" in item
            and "kind" in item["properties"]
            and ("const" in item["properties"]["kind"] or "enum" in item["properties"]["kind"])
            for item in branches
        )
        if tagged:
            variants = []
            for branch in branches:
                discriminator = branch["properties"]["kind"]
                tags = discriminator.get("enum", [discriminator.get("const")])
                for tag in tags:
                    variant = pascal(tag)
                    variants.append(f"    #[serde(rename = {json.dumps(tag)})]\n    {variant} {{")
                    for field, schema in branch["properties"].items():
                        if field == "kind":
                            continue
                        type_ = self.kind(name + variant + pascal(field), schema)
                        # Operation results range from small IDs to whole model proposals.
                        # Box their payloads so each pending operation has bounded enum size.
                        if type_ == name or name == "OperationResult":
                            type_ = f"Box<{type_}>"
                        if field not in branch.get("required", []):
                            variants.append(
                                '        #[serde(default, skip_serializing_if = "Presence::is_missing")]'
                            )
                            type_ = f"Presence<{type_}>"
                        variants += [
                            f"        #[serde(rename = {json.dumps(field)})]",
                            f"        {field_name(field)}: {type_},",
                        ]
                    variants.append("    },")
            self.output[name] = (
                '#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]\n#[serde(tag = "kind", deny_unknown_fields)]\npub enum '
                + name
                + " {\n"
                + "\n".join(variants)
                + "\n}\n"
            )
        else:
            variants = []
            for i, branch in enumerate(branches):
                inner = self.kind(name + f"Variant{i + 1}", branch)
                variants.append(f"    Variant{i + 1}({inner}),")
            self.output[name] = (
                "#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]\n#[serde(untagged)]\npub enum "
                + name
                + " {\n"
                + "\n".join(variants)
                + "\n}\n"
            )
        return name

    def generate(self, domain=False):
        definitions = {**self.definitions}
        if self.bundle:
            definitions["ModelBundle"] = self.schema
        for name, schema in definitions.items():
            if name == "JsonValue" and self.bundle:
                self.output[name] = "pub type JsonValue = serde_json::Value;\n"
                continue
            result = self.kind(name, schema)
            if result != name:
                self.output[name] = (
                    f"#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]\n#[serde(transparent)]\npub struct {name}(pub {result});\n"
                )
        result = "// Generated by tools/generate_wire_types.py; edit the contract, then regenerate.\n\nuse serde::{Deserialize, Serialize};\nuse std::collections::BTreeMap;\nuse crate::values::{Nullable, Presence};\n\n"
        if self.bundle:
            result = result.replace(
                "use crate::values::{Nullable, Presence};", "use crate::values::Nullable;"
            )
        result += "\n".join(self.output.values())
        if domain:
            result = result.replace("use crate::values::Nullable;", "use super::bundle::Nullable;")
            return result
        for name in definitions:
            if name == "JsonValue" and self.bundle:
                continue
            reference = (
                "model-bundle.schema.json#/$defs/"
                if self.bundle
                else "openapi.json#/components/schemas/"
            ) + name
            if self.bundle and name == "ModelBundle":
                reference = "model-bundle.schema.json"
            result += f'\nimpl crate::Wire for {name} {{ const SCHEMA: &\'static str = "{reference}"; }}\n'
        return result


def main():
    root = Path(__file__).resolve().parents[1]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--contracts", type=Path, default=root / "specs/001-openmis-foundation/contracts"
    )
    parser.add_argument("--output", type=Path, default=root / "crates/contracts/src")
    parser.add_argument(
        "--schema-resources",
        type=Path,
        default=root / "crates/contracts/schema",
        help="Byte-identical schemas embedded by the separately packaged Rust crate",
    )
    parser.add_argument(
        "--check", action="store_true", help="Fail if generated types differ; do not write"
    )
    parser.add_argument("--rustfmt", default="rustfmt", help="Rust formatter executable")
    parser.add_argument(
        "--bundle-resource",
        type=Path,
        default=root / "tools/bam_prepare/src/bam_prepare/model-bundle.schema.json",
        help="Generated packaged copy of the authoritative model bundle schema",
    )
    parser.add_argument(
        "--domain-bundle",
        type=Path,
        default=root / "crates/domain/src/metadata/bundle_types.rs",
        help="Generated pure domain bundle structures; validation is injected at the boundary",
    )
    args = parser.parse_args()
    for name in ("openapi.json", "model-bundle.schema.json"):
        source = (args.contracts / name).read_bytes()
        destination = args.schema_resources / name
        if args.check:
            if not destination.is_file() or destination.read_bytes() != source:
                parser.exit(1, f"Packaged Rust schema is stale: {destination}\n")
        else:
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(source)
    args.output.mkdir(parents=True, exist_ok=True)
    for input_, output, bundle in [
        ("openapi.json", "dto.rs", False),
        ("model-bundle.schema.json", "bundle.rs", True),
    ]:
        schema = json.loads((args.contracts / input_).read_text())
        text = subprocess.run(
            [args.rustfmt, "--emit", "stdout", "--edition", "2024"],
            input=Generator(schema, bundle).generate(),
            text=True,
            capture_output=True,
            check=True,
        ).stdout
        path = args.output / output
        if args.check:
            if not path.is_file() or path.read_text() != text:
                parser.exit(1, f"Generated wire types are stale: {path}\n")
        else:
            path.write_text(text)
    source_schema = (args.contracts / "model-bundle.schema.json").read_bytes()
    if args.check:
        if not args.bundle_resource.is_file() or args.bundle_resource.read_bytes() != source_schema:
            parser.exit(1, f"Packaged model schema is stale: {args.bundle_resource}\n")
    else:
        args.bundle_resource.parent.mkdir(parents=True, exist_ok=True)
        args.bundle_resource.write_bytes(source_schema)
    domain_text = subprocess.run(
        [args.rustfmt, "--emit", "stdout", "--edition", "2024"],
        input=Generator(json.loads(source_schema), True).generate(domain=True),
        text=True,
        capture_output=True,
        check=True,
    ).stdout
    if args.check:
        if not args.domain_bundle.is_file() or args.domain_bundle.read_text() != domain_text:
            parser.exit(1, f"Generated domain bundle is stale: {args.domain_bundle}\n")
    else:
        args.domain_bundle.parent.mkdir(parents=True, exist_ok=True)
        args.domain_bundle.write_text(domain_text)


if __name__ == "__main__":
    main()
