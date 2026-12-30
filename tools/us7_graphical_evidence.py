"""Validate complete measured access/governance parity on the declared client matrix."""

import hashlib
import io
import json
import re
import subprocess
import tarfile
from pathlib import Path
from urllib.parse import unquote, urlsplit

from compatibility_scenarios import load
from native_fixture import digest
from us7_native_evidence import ACCESS
from us7_scenario_sources import sources as compare_sources

CASES = {"access-administration", "catalog-processes", "schema-review"}
GATES = {"G03", "G04", "G05", "G06", "G07", "G08", "G09", "G10", "G11", "G14"}


def fingerprint(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def source_input(root, name, sha):
    current = (root / name).read_bytes()
    if hashlib.sha256(current).hexdigest() == sha:
        return None
    # Tauri CLI 2.13.1 writes an explicit empty build-feature list into its
    # isolated source copy. Accept only these exact bytes, not arbitrary TOML
    # equivalence or changes to dependencies/features.
    before = b'tauri-build = { version = "=2.8.1", default-features = false }'
    after = b'tauri-build = { version = "=2.8.1", default-features = false , features = [] }'
    assert name == "crates/desktop/Cargo.toml" and current.count(before) == 1, name
    assert hashlib.sha256(current.replace(before, after)).hexdigest() == sha, name
    return {
        "file": name,
        "workspace_sha256": hashlib.sha256(current).hexdigest(),
        "build_copy_sha256": sha,
        "change": "Tauri CLI adds features = [] to the otherwise identical tauri-build dependency",
    }


def packages(root, manifests, ui):
    assets = {p.name: digest(p) for p in ui.iterdir() if p.is_file()}
    result = {}
    for path in manifests:
        value = load(path)
        assert value["result"] == "built"
        assert value["baseline"] == {
            "distribution": "ubuntu",
            "version": "22.04",
            "architecture": "x86_64",
        }
        assert digest(path.parent / value["package"]["file"]) == value["package"]["sha256"]
        assert digest(path.parent / value["binary"]["file"]) == value["binary"]["sha256"]
        assert {Path(a["path"]).name: a["sha256"] for a in value["assets"]} == assets
        value["source_normalizations"] = [
            normalization
            for name, sha in value["source_inputs"].items()
            if (normalization := source_input(root, name, sha)) is not None
        ]
        for name, field in (
            ("Cargo.toml", "workspace_manifest_sha256"),
            ("Cargo.lock", "cargo_lock_sha256"),
            ("rust-toolchain.toml", "toolchain_manifest_sha256"),
        ):
            assert digest(root / name) == value[field]
        assert value["format"] not in result
        archive = path.parent / value["package"]["file"]
        if value["format"] == "deb":
            contents = subprocess.check_output(["dpkg-deb", "--fsys-tarfile", str(archive)])
            with tarfile.open(fileobj=io.BytesIO(contents)) as files:
                executable = files.extractfile("usr/bin/openmis-desktop").read()
        else:
            offset = subprocess.check_output([str(archive), "--appimage-offset"], text=True).strip()
            assert offset.isdecimal() and 0 < int(offset) < archive.stat().st_size
            executable = subprocess.check_output(
                ["unsquashfs", "-cat", "-o", offset, str(archive), "usr/bin/openmis-desktop"]
            )
        # Bundling patches ELF search paths; the packaged bytes differ from the
        # pre-bundling release executable also retained by the build receipt.
        value["packaged_executable_sha256"] = hashlib.sha256(executable).hexdigest()
        result[value["format"]] = value
    assert set(result) == {"deb", "appimage"}
    assert result["appimage"]["tools"]["appimage_runtime_sha256"]
    return assets, result


def access_operations(api, requests):
    found = set()
    for route, methods in api["paths"].items():
        pattern = "/api/v1" + re.sub(r"\{[^}]+\}", "[^/]+", route)
        for method, operation in methods.items():
            if not isinstance(operation, dict) or operation.get("operationId") not in ACCESS:
                continue
            if any(
                r["method"].lower() == method
                and 200 <= r["status"] < 300
                and re.fullmatch(pattern, unquote(urlsplit(r["path"]).path))
                for r in requests
            ):
                found.add(operation["operationId"])
    assert found == ACCESS, sorted(ACCESS - found)
    return sorted(found)


def graphical(root, matrix_path, package_manifests, ui, executable):
    manifest_path = root / "fixtures/manifests/client-environments.json"
    manifest = load(manifest_path)
    environments = {e["id"]: e for e in manifest["environments"]}
    assert len(environments) == 14
    matrix = load(matrix_path)
    assert matrix["format"] == "openmis.us7-graphical-matrix/1" and matrix["state"] == "passed"
    assert matrix["fixture_only"] is True and matrix["compatibility_certified"] is False
    for source in matrix.get("source_matrices", []):
        assert digest(Path(source["path"])) == source["sha256"]
        assert digest(Path(source["fixture_preparation"])) == source["fixture_preparation_sha256"]
        assert digest(Path(source["launch_inputs"])) == source["launch_inputs_sha256"]
    expected = {(e, c) for e in environments for c in CASES}
    assert len(matrix["cases"]) == len(expected) == 42
    assert {(r["environment"], r["case"]) for r in matrix["cases"]} == expected
    assets, built = packages(root, package_manifests, ui)
    api = load(root / "specs/001-openmis-foundation/contracts/openapi.json")
    semantics, builds, variants, verified = {}, {}, {}, []
    patch = load(root / "fixtures/manifests/openbis-7.0.0-null-array-history.json")
    for row in matrix["cases"]:
        path = Path(row["report"])
        assert path.is_relative_to(root) and digest(path) == row["sha256"]
        value = load(path)
        env, case = environments[row["environment"]], row["case"]
        assert value["format"] == "openmis.desktop-evidence/1" and value["state"] == "passed"
        assert value["case"] == case and value["environment"] == env
        assert value["compatibility_certified"] is False and value["source_stable"] is True
        assert value["source_files_changed_during_run"] == []
        assert not value.get("failure_type") and not value.get("handover_failure_type")
        assert value["environment_manifest_sha256"] == digest(manifest_path)
        assert value["build"]["server_executable_sha256"] == digest(executable)
        assert value["ui_files"] == assets and value["build"]["ui_sha256"] == fingerprint(assets)
        assert value["build"]["scenario_sha256"] == fingerprint(value["source_files"])
        evidence = path.parent / "evidence" / value["run_id"]
        for name, sha in value["source_files"].items():
            assert Path(name).name == name and digest(evidence / "scenario-source" / name) == sha
        for entry in value["evidence_files"]:
            assert Path(entry["file"]).name == entry["file"]
            assert digest(evidence / entry["file"]) == entry["sha256"]
        assert {
            "graphical-requests.json",
            "public-readbacks.json",
            "injected-protocol-faults.json",
        } <= {e["file"] for e in value["evidence_files"]}
        client = value["client"]
        assert client["kind"] == env["client"] and client["implementation"] == "shared-wasm-ui"
        assert (
            client["actions"]
            and client["page_errors"] == []
            and client["unexpected_external_requests"] == []
        )
        assert client["browser_substitute"] is False and client["fabricated_api_replies"] is False
        assert (
            client["injected_protocol_faults"]
            == load(evidence / "injected-protocol-faults.json")
            == []
        )
        assert client["packaged_application"] is (env["client"] == "desktop")
        assert value["reference"]["patch_id"] == "openbis-7.0.0-openmis-null-array-history-1"
        for field, patch_field in (
            ("server_sha256", "patched_server_sha256"),
            ("release_bundle_sha256", "release_bundle_sha256"),
        ):
            assert value["reference"][field] == patch[patch_field]
        for library in ("as", "dss_as"):
            assert (
                value["reference"]["libraries"][library]["sha256"] == patch["patched_server_sha256"]
            )
        if env["client"] == "desktop":
            runtime = client["runtime"]
            for key in ("distribution", "version", "architecture", "display"):
                assert runtime[key] == env[key]
            host = manifest["runtimes"][env["runtime"]]
            application = manifest["runtimes"][env.get("application_runtime", env["runtime"])]
            for library in ("gtk", "webkitgtk"):
                assert runtime[library] == host[library]
                assert runtime["application"]["versions"][library] == application[library]
                assert runtime["application"]["libraries"][library]["sha256"]
            assert runtime["webdriver"]["version"] == application["webdriver_package"]
            package = built[env["format"]]
            assert value["package"]["package_sha256"] == package["package"]["sha256"]
            assert value["package"]["assets"] == assets
            assert (
                runtime["application"]["executable_sha256"]
                == client["executable_sha256"]
                == package["packaged_executable_sha256"]
            )
        else:
            assert client["engine"] == env["browser"]
            assert (
                client["runtime"]["browser"] == manifest["browser_tools"][env["browser"]]["version"]
            )
        observed = value["observations"]
        if case == "access-administration":
            for name in ("identity", "group", "membership", "role", "grant", "revocation"):
                assert observed[name]["public_readback_matches"] is True
                assert observed[name]["unauthorized_action_denied"] is True
            assert (
                observed["implemented"] is True and observed["administration_pass_claimed"] is True
            )
            assert observed["zoom_scale"] == "2"
            assert all(value["semantic_outcome"].values())
            access_operations(api, load(evidence / "graphical-requests.json"))
        elif case == "catalog-processes":
            assert (
                all(value["semantic_outcome"].values())
                and observed["model_preparation_steps"] == []
            )
        else:
            assert observed["all_source_review_paths_verified"] is True
            assert (
                observed["external_submission_sent"] is False
                and observed["local_approval_control"] is False
            )
            assert all(observed[g]["passed"] is True and observed[g]["actions"] for g in GATES)
        if case in semantics:
            assert semantics[case] == value["semantic_outcome"]
        semantics[case] = value["semantic_outcome"]
        builds[value["build"]["scenario_sha256"]] = value["build"]
        variants[value["build"]["scenario_sha256"]] = {
            "files": value["source_files"],
            "root": evidence / "scenario-source",
        }
        verified.append(
            {
                "environment": env["id"],
                "case": case,
                "report": str(path.relative_to(root)),
                "sha256": digest(path),
            }
        )
    source_comparison = compare_sources(root, variants)
    common_build = {
        key: next(iter(builds.values()))[key] for key in ("server_executable_sha256", "ui_sha256")
    }
    assert all(
        all(build[key] == expected for key, expected in common_build.items())
        for build in builds.values()
    )
    return {
        "environment_count": 14,
        "independent_native_fixtures": matrix.get("independent_native_fixtures", 1),
        "measured_case_count": 42,
        "cases": verified,
        "build": common_build,
        "semantic_outcomes": semantics,
        "access_operations": sorted(ACCESS),
        "governance_gates": sorted(GATES),
        "scenario_source_comparison": source_comparison,
        "package_source_normalizations": {
            kind: value["source_normalizations"] for kind, value in built.items()
        },
    }
