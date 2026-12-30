"""Locally install SDK archives and exercise them with the checkout hidden on Linux."""

import argparse
import json
import platform
import re
import subprocess
from pathlib import Path

from build_sdk_packages import digest
from sdk_package_layout import prepare, probe


def run(command, log, *, cwd, env=None):
    with log.open("w") as output:
        subprocess.run(
            command, cwd=cwd, env=env, stdout=output, stderr=subprocess.STDOUT, check=True
        )


def isolated(args, installed, *, runtime=None, build=None):
    command = [
        str(args.bwrap),
        "--die-with-parent",
        "--unshare-user",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-uts",
        "--unshare-net",
        "--ro-bind",
        "/",
        "/",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
        "--tmpfs",
        str(args.root),
        "--ro-bind",
        str(installed),
        "/tmp/installed",
        "--clearenv",
        "--setenv",
        "PATH",
        "/usr/bin:/bin",
        "--setenv",
        "LANG",
        "C.UTF-8",
        "--setenv",
        "PYTHONDONTWRITEBYTECODE",
        "1",
        "--setenv",
        "PYTHONNOUSERSITE",
        "1",
        "--dir",
        "/tmp/working directory Größe",
        "--chdir",
        "/tmp/working directory Größe",
    ]
    if runtime is not None:
        base = runtime.resolve().parent.parent
        if base.is_relative_to(args.root):
            command += ["--ro-bind", str(base), str(base)]
    if build is not None:
        command += [
            "--bind",
            str(args.cargo_home),
            "/tmp/cargo",
            "--ro-bind",
            str(args.rustup_home),
            "/tmp/rustup",
            "--bind",
            str(build),
            "/tmp/build",
            "--setenv",
            "CARGO_HOME",
            "/tmp/cargo",
            "--setenv",
            "RUSTUP_HOME",
            "/tmp/rustup",
            "--setenv",
            "CARGO_TARGET_DIR",
            "/tmp/build",
            "--setenv",
            "PATH",
            "/tmp/cargo/bin:/usr/bin:/bin",
        ]
    return command


def python_checks(args, installed):
    results = []
    manifest = json.loads((installed / "manifest.json").read_text())
    wheel = next(p for p in (installed / "python").iterdir() if p.suffix == ".whl")
    for interpreter in args.python:
        version = subprocess.check_output(
            [str(interpreter), "-c", "import platform;print(platform.python_version())"], text=True
        ).strip()
        name = "python-" + version
        environment = installed / "environments" / name
        run(
            [
                args.uv,
                "venv",
                "--no-project",
                "--relocatable",
                "--python",
                str(interpreter),
                str(environment),
            ],
            installed / (name + "-venv.log"),
            cwd=args.root,
        )
        executable = environment / "bin/python"
        run(
            [
                args.uv,
                "pip",
                "install",
                "--python",
                str(executable),
                "--require-hashes",
                "--link-mode",
                "copy",
                "-r",
                str(installed / "python-dependencies.txt"),
            ],
            installed / (name + "-dependencies.log"),
            cwd=args.root,
        )
        run(
            [
                args.uv,
                "pip",
                "install",
                "--python",
                str(executable),
                "--link-mode",
                "copy",
                "--constraint",
                str(installed / "test-constraints.txt"),
                "pytest==9.2.0",
            ],
            installed / (name + "-test-dependencies.log"),
            cwd=args.root,
        )
        run(
            [
                args.uv,
                "pip",
                "install",
                "--python",
                str(executable),
                "--no-deps",
                "--link-mode",
                "copy",
                str(wheel),
            ],
            installed / (name + "-install.log"),
            cwd=args.root,
        )
        prefix = isolated(args, installed, runtime=interpreter)
        binary = "/tmp/installed/" + str(executable.relative_to(installed))
        probe_log = installed / (name + "-probe.json")
        run(
            [
                *prefix,
                binary,
                "/tmp/installed/python-probe.py",
                "/tmp/installed/manifest.json",
                str(args.root),
            ],
            probe_log,
            cwd=args.root,
        )
        result = json.loads(probe_log.read_text())
        if result["package_version"] != manifest["versions"]["python"]:
            raise ValueError("Installed wheel version differs from build manifest")
        log = installed / (name + "-tests.log")
        run(
            [
                *prefix,
                binary,
                "-m",
                "pytest",
                "-q",
                "-c",
                "/tmp/installed/python-tests/pytest.ini",
                "--basetemp",
                "/tmp/pytest",
                "/tmp/installed/python-tests/tests/contracts/python",
            ],
            log,
            cwd=args.root,
        )
        passed = re.findall(r"(\d+) passed", log.read_text())
        if not passed:
            raise ValueError("No installed Python SDK tests ran")
        result.update(tests_passed=int(passed[-1]), test_log=str(log))
        results.append(result)
    return results


def rust_checks(args, installed, consumer):
    run(
        [args.cargo, "generate-lockfile", "--offline"],
        installed / "consumer-lock.log",
        cwd=consumer,
    )
    build = installed / "consumer-build"
    build.mkdir()
    prefix = isolated(args, installed, build=build)
    results = []
    for features in ([], ["--all-features"]):
        surface = "blocking-and-async" if features else "async-default-features"
        log = installed / ("rust-" + surface + ".log")
        run(
            [
                *prefix,
                "/tmp/cargo/bin/cargo",
                "+" + args.toolchain,
                "test",
                "--locked",
                "--offline",
                "--manifest-path",
                "/tmp/installed/rust/consumer/Cargo.toml",
                "--test",
                "installed-sdk",
                *features,
            ],
            log,
            cwd=args.root,
        )
        passed = re.findall(r"test result: ok\. (\d+) passed", log.read_text())
        if len(passed) != 1 or int(passed[0]) == 0:
            raise ValueError("No installed Rust SDK tests ran")
        results.append(
            {
                "surface": surface,
                "tests_passed": int(passed[0]),
                "log": str(log),
                "checkout_hidden": True,
                "package_read_only": True,
            }
        )
    return {
        "toolchain": subprocess.check_output(
            [args.cargo, "+" + args.toolchain, "--version"], text=True
        ).strip(),
        "checks": results,
        "consumer_lock_sha256": digest(consumer / "Cargo.lock"),
    }


def qualify(args):
    installed = args.packages
    manifest = json.loads((installed / "manifest.json").read_text())
    for name, checksum in manifest["artifacts"].items():
        if digest(installed / name) != checksum:
            raise ValueError(f"Changed package artifact: {name}")
    if platform.system() != "Linux":
        raise ValueError("This qualification harness requires Linux mount namespaces")
    consumer = prepare(args.root, installed, manifest["versions"]["rust"])
    probe(installed)
    python = python_checks(args, installed)
    rust = rust_checks(args, installed, consumer)
    report = {
        "task": "T138",
        "state": "passed",
        "build": manifest,
        "python": python,
        "rust": rust,
        "host": {
            "system": platform.system(),
            "machine": platform.machine(),
            "libc": platform.libc_ver(),
        },
        "unrelated_working_directory": "working directory Größe",
        "limitations": [
            "Local package and HTTP-peer qualification; native four-client parity is T139/T141.",
            "Executed on Linux x86-64 glibc. Other operating systems, architectures, future Python releases and free-threaded builds are unqualified.",
            "No package was published. The Rust client archive uses the accompanying local contract crate through an explicit consumer patch.",
        ],
    }
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, indent=2) + "\n")
    print(f"Installed SDK package evidence: {args.report}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--packages", type=Path, required=True)
    parser.add_argument("--python", type=Path, action="append", required=True)
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("--bwrap", type=Path, required=True)
    parser.add_argument("--cargo-home", type=Path, required=True)
    parser.add_argument("--rustup-home", type=Path, required=True)
    parser.add_argument("--toolchain", default="1.101.0")
    parser.add_argument("--cargo", default="cargo")
    parser.add_argument("--uv", default="uv")
    args = parser.parse_args()
    for name in ("root", "packages", "report", "bwrap", "cargo_home", "rustup_home"):
        setattr(args, name, getattr(args, name).resolve())
    args.python = [path.resolve() for path in args.python]
    qualify(args)
