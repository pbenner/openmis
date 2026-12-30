"""Release gates reject newer baselines and unsafe asset replacement."""

import importlib.util
import stat
from pathlib import Path

import pytest


@pytest.fixture
def builder():
    path = Path(__file__).parents[1] / "tools/build_desktop.py"
    spec = importlib.util.spec_from_file_location("desktop_build", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_release_baseline_requires_declared_os_architecture_and_actual_elf_symbols(builder):
    builder.baseline({"ID": "ubuntu", "VERSION_ID": "22.04"}, "x86_64")
    for distribution, version, architecture in [
        ("ubuntu", "24.04", "x86_64"),
        ("debian", "12", "x86_64"),
        ("ubuntu", "22.04", "aarch64"),
    ]:
        with pytest.raises(ValueError, match="22.04"):
            builder.baseline({"ID": distribution, "VERSION_ID": version}, architecture)
    assert builder.glibc_requirement("GLIBC_2.2.5 GLIBC_2.34 GLIBC_2.35") == "2.35"
    for symbols in ["no version information", "GLIBC_2.35 GLIBC_2.39", "GLIBC_2.9 GLIBC_2.36"]:
        with pytest.raises(ValueError, match="GLIBC"):
            builder.glibc_requirement(symbols)


def test_asset_staging_preserves_other_files_and_rejects_symlink_inputs(builder, tmp_path):
    source = tmp_path / "shared ui ü"
    destination = tmp_path / "application resources ü"
    source.mkdir()
    destination.mkdir()
    for name in builder.ASSETS:
        (source / name).write_bytes(name.encode())
    saved = destination / "operator-note"
    saved.write_text("retain")
    with pytest.raises(ValueError, match="not owned"):
        builder.stage_assets(source, destination)
    assert saved.read_text() == "retain"
    fresh = tmp_path / "fresh assets"
    receipt = builder.stage_assets(source, fresh)
    assert len(receipt) == 5
    assert (fresh / "assets/openmis_ui_bg.wasm").read_bytes() == b"openmis_ui_bg.wasm"
    before = (fresh / "assets/openmis_ui_bg.wasm").stat().st_mtime_ns
    builder.stage_assets(source, fresh)
    assert (fresh / "assets/openmis_ui_bg.wasm").stat().st_mtime_ns == before
    escaped = tmp_path / "escaped assets"
    escaped.symlink_to(fresh, target_is_directory=True)
    with pytest.raises(ValueError, match="symlink"):
        builder.stage_assets(source, escaped)
    (source / "app.js").unlink()
    (source / "app.js").symlink_to(source / "style.css")
    with pytest.raises(ValueError, match="symlink"):
        builder.stage_assets(source, fresh)


def test_packaging_normalizes_restrictive_sources_and_checks_extracted_modes(builder, tmp_path):
    source = tmp_path / "source"
    for relative in ("packaging/openmis", "packaging/runtime.json", "icons/icon.png"):
        path = source / "crates/desktop" / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(relative)
        path.chmod(0o600)
    staged = tmp_path / "staged"
    override = builder.package_inputs(source, staged)
    assert override["bundle"]["linux"]["deb"]["files"]["/usr/bin/openmis"] == str(
        staged / "openmis"
    )
    assert stat.S_IMODE((staged / "openmis").stat().st_mode) == 0o755
    assert stat.S_IMODE((staged / "runtime.json").stat().st_mode) == 0o644
    assert stat.S_IMODE((source / "crates/desktop/packaging/openmis").stat().st_mode) == 0o600
    staged.chmod(0o755)
    builder.check_package_permissions(staged)
    for mode in (0o700, 0o600, 0o777, 0o4755, 0o2755):
        (staged / "openmis").chmod(mode)
        with pytest.raises(ValueError, match="permissions"):
            builder.check_package_permissions(staged)
