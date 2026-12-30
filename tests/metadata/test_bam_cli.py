"""Installed preparation entry point, explicit paths and lossless source anomalies."""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

import pytest
from bam_prepare.inventory import inventory_source
from bam_prepare.normalize import bundle_schema, prepare_bundle
from contracts.bam_source_fixture import exported, source_tree

ROOT = Path(__file__).resolve().parents[2]


def test_native_inactive_vocabulary_and_empty_term_label_are_preserved(tmp_path):
    source = source_tree(tmp_path)
    path = source / "model/arbitrary_module.py"
    path.write_text(
        path.read_text().replace(
            'property_label="Length",', 'vocabulary_code="UNUSED", property_label="Length",'
        )
    )
    output = exported()
    for row in output["arbitrary_module"].values():
        for prop in row.get("properties", []):
            if prop["code"] == "LENGTH":
                prop["vocabulary_code"] = "UNUSED"
    # Exercise exact empty text without substituting a made-up label.
    original = output["arbitrary_module"]["STATES"]["terms"][0]["label"]
    path.write_text(path.read_text().replace(f'label="{original}"', 'label=""'))
    output["arbitrary_module"]["STATES"]["terms"][0]["label"] = ""
    metadata = bundle_schema()["examples"][0]
    bundle = prepare_bundle(
        inventory_source(source, Path("model")),
        output,
        package=metadata["package"],
        provenance=metadata["provenance"],
        behavior_registry={},
    )
    prop = next(
        p for p in bundle["definitions"]["propertyDefinitions"] if p["ref"]["code"] == "LENGTH"
    )
    assert prop["dataType"] == "REAL" and prop["vocabulary"] is None
    assert any(
        m["key"] == "inactive.vocabulary_code" and m["value"] == "UNUSED"
        for m in prop["rawMetadata"]
    )
    assert bundle["definitions"]["vocabularyTerms"][0]["label"]["default"] == ""


@pytest.mark.parametrize("failure", [None, "partial", "schema"])
def test_cli_runs_outside_checkout_and_never_emits_a_partial_bundle(failure):
    with tempfile.TemporaryDirectory(prefix="prepare CLI ü ", dir=ROOT / ".cache") as directory:
        root = Path(directory)
        source = source_tree(root / "source")
        payload = exported()
        if failure == "partial":
            del payload["arbitrary_module"]["SPECIMEN"]
        exporter = root / "exporter"
        exporter.write_text(
            "#!/usr/bin/env python3\nimport sys\nfrom pathlib import Path\n"
            'out=Path(sys.argv[sys.argv.index("--export-dir")+1])\n'
            f'(out/"masterdata.json").write_text({json.dumps(payload)!r})\n'
        )
        exporter.chmod(0o700)
        example = bundle_schema()["examples"][0]
        metadata = {k: example[k] for k in ("package", "provenance")}
        metadata["provenance"]["catalogPath"] = "model"
        if failure == "schema":
            metadata["provenance"]["preparedAt"] = "invalid timestamp"
        config = root / "metadata.json"
        config.write_text(json.dumps(metadata))
        result = subprocess.run(
            [
                sys.executable,
                "-m",
                "bam_prepare",
                "--source-root",
                str(source),
                "--catalog-path",
                "model",
                "--exporter",
                str(exporter),
                "--output-root",
                str(root / "output"),
                "--scratch-root",
                str(root / "scratch"),
                "--metadata-file",
                str(config),
            ],
            cwd=root,
            text=True,
            capture_output=True,
            check=False,
        )
        if failure:
            assert result.returncode != 0
            assert not (root / "output/bundle.json").exists()
            assert "Traceback" not in result.stderr
        else:
            assert result.returncode == 0, result.stderr
            bundle = json.loads((root / "output/bundle.json").read_text())
            assert bundle["inventory"]["normalizedCounts"]["propertyAssignments"] == 9
            receipt = json.loads((root / "output/preparation.json").read_text())
            assert receipt["activation_approved"] is False
            assert receipt["native_behavior_verified"] is False
            assert receipt["bundle_sha256"]


def test_packaged_schema_is_the_authoritative_contract():
    assert bundle_schema() == json.loads(
        (ROOT / "specs/001-openmis-foundation/contracts/model-bundle.schema.json").read_text()
    )
