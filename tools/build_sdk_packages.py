"""Build local SDK distributions from their manifests, without publishing any package."""

import argparse
import hashlib
import json
import shutil
import subprocess
import tarfile
import tomllib
import zipfile
from pathlib import Path

SCHEMAS = ("openapi.json", "model-bundle.schema.json")


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def command(arguments, root, log):
    with log.open("w") as output:
        subprocess.run(arguments, cwd=root, stdout=output, stderr=subprocess.STDOUT, check=True)


def extract(archive, destination, prefix):
    with tarfile.open(archive) as source:
        for member in source.getmembers():
            if not member.name.startswith(prefix + "/") or not (member.isfile() or member.isdir()):
                raise ValueError("Unexpected crate archive entry")
        source.extractall(destination, filter="data")


def build(root, output, cargo, uv):
    output.mkdir(parents=True, exist_ok=False)
    versions = {
        "rust": tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"],
        "python": tomllib.loads((root / "python/openmis/pyproject.toml").read_text())["project"][
            "version"
        ],
    }
    contract = root / "specs/001-openmis-foundation/contracts"
    for name in SCHEMAS:
        for directory in (
            root / "crates/contracts/schema",
            root / "python/openmis/src/openmis/schema",
        ):
            if (directory / name).read_bytes() != (contract / name).read_bytes():
                raise ValueError(f"Stale packaged schema: {directory / name}")
    metadata = json.loads(
        subprocess.check_output(
            [cargo, "metadata", "--locked", "--offline", "--no-deps", "--format-version", "1"],
            cwd=root,
        )
    )
    archive_root = Path(metadata["target_directory"]) / "package"
    rust = output / "rust"
    rust.mkdir()
    archives = []
    for name in ("openmis-contracts", "openmis-client"):
        # The client dependency is deliberately unpublished. Its archive is verified
        # later through the extracted local dependency, not an external registry.
        extra = (
            ["--no-verify", "--exclude-lockfile", "--all-features"]
            if name == "openmis-client"
            else []
        )
        command(
            [
                cargo,
                "package",
                "--locked",
                "--offline",
                "--allow-dirty",
                "--no-metadata",
                "-p",
                name,
                *extra,
            ],
            root,
            output / f"{name}-build.log",
        )
        prefix = f"{name}-{versions['rust']}"
        archive = rust / (prefix + ".crate")
        shutil.copyfile(archive_root / archive.name, archive)
        extract(archive, rust / "packages", prefix)
        archives.append(archive)
    command(
        [uv, "build", "--package", "openmis", "--out-dir", str(output / "python")],
        root,
        output / "python-build.log",
    )
    wheel = output / "python" / f"openmis-{versions['python']}-py3-none-any.whl"
    with zipfile.ZipFile(wheel) as source:
        if "openmis/py.typed" not in source.namelist():
            raise ValueError("The wheel is missing py.typed")
        for name in SCHEMAS:
            if source.read("openmis/schema/" + name) != (contract / name).read_bytes():
                raise ValueError("Wheel schema differs from the authoritative contract")
    command(
        [
            uv,
            "export",
            "--frozen",
            "--package",
            "openmis",
            "--no-dev",
            "--no-emit-workspace",
            "--output-file",
            str(output / "python-dependencies.txt"),
        ],
        root,
        output / "python-export.log",
    )
    packages = tomllib.loads((root / "uv.lock").read_text())["package"]
    constraints = sorted(
        {f"{p['name']}=={p['version']}" for p in packages if "registry" in p["source"]}
    )
    (output / "test-constraints.txt").write_text("\n".join(constraints) + "\n")
    archives += sorted((output / "python").glob("*"))
    manifest = {
        "kind": "local-sdk-build",
        "versions": versions,
        "contract_version": json.loads((contract / "openapi.json").read_text())["info"]["version"],
        "contract_sha256": {name: digest(contract / name) for name in SCHEMAS},
        "artifacts": {
            str(path.relative_to(output)): digest(path) for path in archives if path.is_file()
        },
        "python_requires": tomllib.loads((root / "python/openmis/pyproject.toml").read_text())[
            "project"
        ]["requires-python"],
        "rust_requires": tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"][
            "rust-version"
        ],
        "source_manifests": {
            name: digest(root / name)
            for name in (
                "Cargo.toml",
                "Cargo.lock",
                "crates/contracts/Cargo.toml",
                "crates/sdk/Cargo.toml",
                "python/openmis/pyproject.toml",
                "uv.lock",
            )
        },
        "published_externally": False,
        "qualification": "pending-installed-tests",
    }
    (output / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(f"Local SDK packages built at {output}; installed qualification remains required.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--output", type=Path, required=True, help="New output directory")
    parser.add_argument("--cargo", default="cargo")
    parser.add_argument("--uv", default="uv")
    args = parser.parse_args()
    build(args.root.resolve(), args.output.resolve(), args.cargo, args.uv)
