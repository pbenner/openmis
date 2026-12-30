"""T058/Q08: bounded independent inventory and explicitly located upstream execution."""

import json
import tempfile
from pathlib import Path

import pytest
from bam_prepare.export import reconcile_export, run_export, validate_export_paths
from bam_prepare.inventory import inventory_source
from contracts.bam_source_fixture import exported, source_tree

ROOT = Path(__file__).resolve().parents[2]


def test_source_reexports_resolve_without_importing_modules(tmp_path):
    root = source_tree(tmp_path)
    (root / "model/alias.py").write_text("from model.arbitrary_module import Specimen as Parent\n")
    (root / "model/child.py").write_text(
        "from model.alias import Parent\nclass ExportedChild(Parent):\n"
        '    defs = ObjectTypeDef(code="REEXPORTED", description="Another child")\n'
    )
    observed = inventory_source(root, Path("model"))
    child = next(d for d in observed["definitions"] if d["code"] == "REEXPORTED")
    assert child["parents"] == ["model.arbitrary_module.Specimen"]
    assert {m["fields"]["code"] for m in child["effective_members"]} == {
        "LENGTH",
        "LABELS",
        "PAYLOAD",
        "STATE",
    }


@pytest.mark.parametrize(
    "body,diagnostic",
    [
        (
            'class A(B):\n    defs = ObjectTypeDef(code="A")\nclass B(A):\n    defs = ObjectTypeDef(code="B")\n',
            "cycle",
        ),
        ('class A(Missing):\n    defs = ObjectTypeDef(code="A")\n', "Unresolved"),
        ("class A(ObjectType):\n    defs = ObjectTypeDef(code=compute_code())\n", "Nonliteral"),
        (
            'if enabled:\n    class A(ObjectType):\n        defs = ObjectTypeDef(code="A")\n',
            "Unaccounted",
        ),
        (
            'class A(ObjectType):\n    defs = ObjectTypeDef(code="SAME")\nclass B(ObjectType):\n    defs = ObjectTypeDef(code="SAME")\n',
            "Duplicate",
        ),
    ],
)
def test_inventory_refuses_unaccounted_source_structure(tmp_path, body, diagnostic):
    path = tmp_path / "model"
    path.mkdir()
    (path / "types.py").write_text(body)
    with pytest.raises(ValueError, match=diagnostic):
        inventory_source(tmp_path, Path("model"))


def test_inventory_rejects_source_file_redirection(tmp_path):
    root = source_tree(tmp_path / "source")
    target = tmp_path / "outside.py"
    target.write_text("pass\n")
    (root / "model/link.py").symlink_to(target)
    with pytest.raises(ValueError, match="redirected"):
        inventory_source(root, Path("model"))


def test_export_cannot_add_semantics_absent_from_source_and_native_defaults(tmp_path):
    root = source_tree(tmp_path)
    output = exported()
    output["arbitrary_module"]["SPECIMEN"]["properties"][0]["multivalued"] = True
    with pytest.raises(ValueError, match="Source/default.*multivalued"):
        reconcile_export(inventory_source(root, Path("model")), output, diagnostics="")


def test_tmp_diagnostic_is_specific_to_source_and_does_not_guess_a_replacement_root(tmp_path):
    with pytest.raises(ValueError, match="tmp.*directory component"):
        validate_export_paths(tmp_path / "tmp/source", tmp_path / "output", tmp_path / "scratch")
    # Pure path validation neither creates directories nor prohibits temporary
    # output/scratch paths. Only upstream source traversal has this limitation.
    validate_export_paths(Path("/operator/source"), Path("/tmp/output"), Path("/tmp/scratch"))
    assert not list(tmp_path.iterdir())
    with pytest.raises(ValueError, match="overlap"):
        validate_export_paths(
            Path("/operator/source"), Path("/operator/source/export"), Path("/operator/scratch")
        )


@pytest.mark.parametrize("duplicate", ["entity", "property", "term"])
def test_runtime_duplicate_or_uninventoried_symbols_cannot_be_accepted(tmp_path, duplicate):
    source = source_tree(tmp_path)
    output = exported()
    group = output["arbitrary_module"]
    if duplicate == "entity":
        output["another_module"] = {"SPECIMEN": group["SPECIMEN"]}
    else:
        members = (
            group["SPECIMEN"]["properties"] if duplicate == "property" else group["STATES"]["terms"]
        )
        members.append(members[0].copy())
    with pytest.raises(ValueError, match="Duplicate|uninventoried"):
        reconcile_export(inventory_source(source, Path("model")), output, diagnostics="")


@pytest.mark.parametrize("failure", [None, "partial", "diagnostic", "exit"])
def test_export_execution_uses_explicit_roots_and_keeps_failures_visible(failure):
    # The source root is explicitly supplied outside a tmp path component;
    # using the default pytest tmp directory would trigger the upstream defect.
    with tempfile.TemporaryDirectory(prefix="bam source ü ", dir=ROOT / ".cache") as directory:
        root = Path(directory)
        source = source_tree(root / "source")
        output = exported()
        if failure == "partial":
            del output["arbitrary_module"]["SPECIMEN"]
        executable = root / "upstream-export"
        executable.write_text(
            "#!/usr/bin/env python3\nimport sys\nfrom pathlib import Path\n"
            "target=Path(sys.argv[sys.argv.index('--export-dir')+1])\n"
            f"(target/'masterdata.json').write_text({json.dumps(output)!r})\n"
            + (
                "print('Failed to process class Hidden in source: invalid model')\n"
                if failure == "diagnostic"
                else ""
            )
            + ("sys.exit(2)\n" if failure == "exit" else "")
        )
        executable.chmod(0o700)
        kwargs = dict(
            executable=executable, output_root=root / "export", scratch_root=root / "scratch"
        )
        if failure:
            with pytest.raises(ValueError):
                run_export(source, Path("model"), **kwargs)
        else:
            inventory, result = run_export(source, Path("model"), **kwargs)
            assert inventory["counts"]["declaredPropertyAssignments"] == 6
            assert result["runtime_counts"]["effectivePropertyAssignments"] == 9
            assert result["runtime_counts"]["vocabularyTerms"] == 1
        assert (root / "scratch/upstream-export.log").exists()
        assert (source / "model/arbitrary_module.py").is_file()
        with pytest.raises(ValueError, match="fresh"):
            run_export(source, Path("model"), **kwargs)
