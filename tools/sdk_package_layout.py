"""Assemble package consumers from installed archives and independent contract tests."""

import json
import shutil
import tomllib

PYTHON_TESTS = ("test_sdk.py", "test_sdk_models.py", "test_sdk_helpers.py", "test_sdk_transfers.py")


def copy(root, output, name):
    destination = output / name
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(root / name, destination)


def prepare(root, installed, version):
    python = installed / "python-tests"
    for name in PYTHON_TESTS:
        copy(root, python, "tests/contracts/python/" + name)
    for name in (
        "tests/contracts/wire-cases.json",
        "specs/001-openmis-foundation/contracts/openapi.json",
    ):
        copy(root, python, name)
    (python / "pytest.ini").write_text("[pytest]\naddopts = -p no:cacheprovider\n")
    consumer = installed / "rust/consumer"
    for name in (
        "tests/contracts/rust_sdk.rs",
        "tests/contracts/rust_sdk_methods.rs",
        "tests/contracts/wire-cases.json",
        "specs/001-openmis-foundation/contracts/openapi.json",
    ):
        copy(root, consumer, name)
    (consumer / "src").mkdir()
    (consumer / "src/lib.rs").write_text(
        "//! Independent consumer of the extracted local SDK archives.\n"
    )
    dependencies = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["dependencies"]
    toml = f"""[package]
name = "openmis-installed-sdk-consumer"
version = "0.0.0"
edition = "2024"
publish = false

[workspace]

[features]
default = []
blocking = ["openmis-client/blocking"]

[dependencies]
openmis-client = {{ path = "../packages/openmis-client-{version}" }}
openmis-contracts = {{ path = "../packages/openmis-contracts-{version}" }}

[patch.crates-io]
openmis-contracts = {{ path = "../packages/openmis-contracts-{version}" }}

[dev-dependencies]
axum = {json.dumps(dependencies["axum"])}
serde_json = {{ version = {json.dumps(dependencies["serde_json"]["version"])}, features = ["arbitrary_precision", "raw_value"] }}
tokio = {{ version = {json.dumps(dependencies["tokio"]["version"])}, features = ["macros", "rt-multi-thread", "time", "sync", "io-util", "net"] }}

[[test]]
name = "installed-sdk"
path = "tests/contracts/rust_sdk.rs"
"""
    (consumer / "Cargo.toml").write_text(toml)
    shutil.copyfile(root / "Cargo.lock", consumer / "Cargo.lock")
    # The locked workspace graph seeds the standalone consumer resolution; its own
    # resulting lock is retained and both subsequent isolated test runs use --locked.
    return consumer


PROBE = """import hashlib, importlib.metadata, importlib.resources, inspect, json, os, platform, sys
from pathlib import Path
import openmis
manifest=json.loads(Path(sys.argv[1]).read_text())
checkout=Path(sys.argv[2])
assert not (checkout/'Cargo.toml').exists(), 'Checkout must be hidden'
package=Path(openmis.__file__).parent
assert os.statvfs(package).f_flag & os.ST_RDONLY, 'Installed package must be mounted read-only'
assert str(package).startswith('/tmp/installed/'), package
assert (package/'py.typed').is_file(), 'Missing typing marker'
for name, expected in manifest['contract_sha256'].items():
    data=importlib.resources.files('openmis.schema').joinpath(name).read_bytes()
    assert hashlib.sha256(data).hexdigest()==expected
api=json.loads(importlib.resources.files('openmis.schema').joinpath('openapi.json').read_text())
operations=[op['operationId'] for path in api['paths'].values() for op in path.values() if isinstance(op,dict) and 'operationId' in op]
assert len(operations)==96
for cls in (openmis.Client,openmis.AsyncClient):
    for name in operations:
        method=getattr(cls,name)
        assert callable(method) and inspect.iscoroutinefunction(method)==(cls is openmis.AsyncClient)
print(json.dumps({'python':platform.python_version(),'implementation':platform.python_implementation(),'platform':platform.platform(),'package_version':importlib.metadata.version('openmis'),'package_path':str(package),'checkout_hidden':True,'package_read_only':True,'typing_marker':True,'operations_per_surface':len(operations),'schemas_match':True}))
"""


def probe(installed):
    destination = installed / "python-probe.py"
    destination.write_text(PROBE)
    return destination
