"""Run pinned native value validators without connecting to a database."""

import argparse
import hashlib
import json
import subprocess
import zipfile
from pathlib import Path

from native_fixture import load_config, write_json


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def absolute(path):
    if not path.is_absolute():
        raise ValueError("All native validation inputs and outputs must be absolute")
    return path.resolve()


def run(args):
    config = load_config(absolute(args.reference_config))
    java = absolute(args.java_home)
    cases = absolute(args.cases)
    source = absolute(args.source)
    output = absolute(args.output)
    oracle_kind = getattr(args, "oracle_kind", "values")
    oracle_class = {
        "values": "NativeValidationOracle",
        "identifiers": "NativeIdentifierOracle",
        "permissions": "NativePermissionOracle",
    }[oracle_kind]
    if output.exists():
        raise ValueError("Use a fresh output directory; native evidence is retained")
    for path in [config["output_root"], config["pack_root"], java, cases, source]:
        if output.is_relative_to(path) or path.is_relative_to(output):
            raise ValueError("Evidence output overlaps a native input")
    library = (
        config["output_root"] / "installed/servers/openBIS-server/jetty/webapps/openbis/WEB-INF/lib"
    )
    jars = list(library.glob("server-application-server-*.jar"))
    if len(jars) != 1:
        raise ValueError("Expected the sole pinned native server library")
    inventory = json.loads(config["pack_inventory"].read_text())
    matches = [item for item in inventory if item["target"].endswith("/" + jars[0].name)]
    server_digest = digest(jars[0])
    if not matches or any(item["sha256"] != server_digest for item in matches):
        raise ValueError("Native server library does not match the release pack inventory")
    payload = json.loads(cases.read_text())
    if not isinstance(payload, list) or not 1 <= len(payload) <= 1024:
        raise ValueError("Native probe requires a bounded nonempty case array")
    if len({item["id"] for item in payload}) != len(payload):
        raise ValueError("Duplicate native probe case identity")
    output.mkdir(mode=0o700)
    classes = output / "classes"
    classes.mkdir()
    classpath = str(library / "*")
    commands = [
        [str(java / "bin/java"), "-version"],
        [str(java / "bin/javac"), "-proc:none", "-cp", classpath, "-d", str(classes), str(source)],
        [
            str(java / "bin/java"),
            "-ea",
            "-cp",
            str(classes) + ":" + classpath,
            oracle_class,
            str(cases),
            str(output / "observations.json"),
        ],
    ]
    for index, command in enumerate(commands):
        result = subprocess.run(command, cwd=output, capture_output=True, text=True, timeout=120)
        (output / f"process-{index}.log").write_text(result.stdout + "\n" + result.stderr)
        if result.returncode:
            raise RuntimeError(
                f"Native validation process failed; inspect {output / f'process-{index}.log'}"
            )
    observations = json.loads((output / "observations.json").read_text())
    if [row["id"] for row in observations] != [row["id"] for row in payload]:
        raise RuntimeError("Native validator omitted or reordered cases")
    with zipfile.ZipFile(jars[0]) as archive:
        resources = {
            name: hashlib.sha256(archive.read(name)).hexdigest()
            for name in archive.namelist()
            if name.endswith(".class")
            and any(
                marker in name
                for marker in [
                    "SimplePropertyValidator",
                    "/dataaccess/validators/",
                    "SampleCodeGeneratorByType",
                    "EntityCodeGenerator",
                    "PermIdDAO",
                    "CodeSequenceDAO",
                    "/dataaccess/db/AbstractDAO",
                    "AuthorizationExecutor",
                    "RoleWithHierarchy",
                ]
            )
        }
    write_json(
        output / "manifest.json",
        {
            "format": "openmis.native-validation-oracle/1",
            "oracle_kind": oracle_kind,
            "server_library_sha256": server_digest,
            "native_classes": resources,
            "source_sha256": digest(source),
            "cases_sha256": digest(cases),
            "observations_sha256": digest(output / "observations.json"),
            "cases": len(observations),
            "native_rejections": sum(row["accepted"] is False for row in observations),
            "database_access_configured": False,
            "scope": f"native {oracle_kind} behavior only; no OpenMIS equivalence or write certification",
        },
    )
    print(f"Native validator measured {len(observations)} cases; evidence: {output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["reference-config", "java-home", "cases", "source", "output"]:
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument(
        "--oracle-kind", choices=["values", "identifiers", "permissions"], default="values"
    )
    args = parser.parse_args()
    try:
        run(args)
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Native validation failed: {error}\n")


if __name__ == "__main__":
    main()
