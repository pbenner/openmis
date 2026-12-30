"""Compile the conformance process against qualified, extracted SDK archives."""

import argparse
import json
import shutil
import subprocess
import tomllib
from pathlib import Path

from build_sdk_packages import digest, extract


def build(args):
    root, output = args.root, args.output
    report = json.loads(args.qualification.read_text())
    if report.get("state") != "passed" or report.get("task") != "T138":
        raise ValueError("Installed SDK qualification is required")
    manifest = json.loads((args.packages / "manifest.json").read_text())
    if manifest != report["build"]:
        raise ValueError("Package build differs from installed qualification")
    output.mkdir(parents=True, exist_ok=False)
    for name, checksum in manifest["artifacts"].items():
        archive = args.packages / name
        if digest(archive) != checksum:
            raise ValueError("Qualified package changed")
        if archive.suffix == ".crate":
            extract(archive, output / "packages", archive.stem)
    source = output / "rust"
    shutil.copytree(root / "tools/sdk_driver/rust", source / "src")
    shutil.copyfile(root / "tools/sdk_driver/python.py", output / "python-driver.py")
    dependencies = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["dependencies"]
    sdk = tomllib.loads((root / "crates/sdk/Cargo.toml").read_text())
    version = manifest["versions"]["rust"]
    (source / "Cargo.toml").write_text(f"""[package]
name = "openmis-sdk-conformance-driver"
version = "0.0.0"
edition = "2024"
publish = false
[workspace]
[dependencies]
openmis-client = {{ path = "../packages/openmis-client-{version}", features = ["blocking"] }}
serde = {{ version = {json.dumps(dependencies["serde"]["version"])}, features = ["derive"] }}
serde_json = {{ version = {json.dumps(dependencies["serde_json"]["version"])}, features = ["arbitrary_precision", "raw_value"] }}
tokio = {{ version = {json.dumps(dependencies["tokio"]["version"])}, features = ["rt-multi-thread", "io-util", "fs"] }}
sha2 = {json.dumps(sdk["dependencies"]["sha2"])}
[patch.crates-io]
openmis-contracts = {{ path = "../packages/openmis-contracts-{version}" }}
""")
    shutil.copyfile(root / "Cargo.lock", source / "Cargo.lock")
    with (output / "build.log").open("w") as log:
        subprocess.run(
            [
                args.cargo,
                "build",
                "--offline",
                "--manifest-path",
                str(source / "Cargo.toml"),
                "--target-dir",
                str(output / "target"),
            ],
            cwd=output,
            stdout=log,
            stderr=subprocess.STDOUT,
            check=True,
        )
    executable = output / "sdk-driver"
    shutil.copyfile(output / "target/debug/openmis-sdk-conformance-driver", executable)
    executable.chmod(0o555)
    result = {
        "format": "openmis.sdk-driver/1",
        "qualification": str(args.qualification),
        "packages": manifest["artifacts"],
        "rust_binary": str(executable),
        "rust_sha256": digest(executable),
        "python_source": str(output / "python-driver.py"),
        "python_sha256": digest(output / "python-driver.py"),
        "sources": {
            str(p.relative_to(root)): digest(p)
            for p in (root / "tools/sdk_driver").rglob("*")
            if p.is_file() and p.suffix in {".py", ".rs"}
        },
        "consumer_lock_sha256": digest(source / "Cargo.lock"),
    }
    (output / "manifest.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"Installed SDK conformance driver built: {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--packages", type=Path, required=True)
    parser.add_argument("--qualification", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--cargo", default="cargo")
    args = parser.parse_args()
    for field in ("root", "packages", "qualification", "output"):
        setattr(args, field, getattr(args, field).resolve())
    build(args)
