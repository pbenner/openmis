"""Run native credential tests on a new private session bus and login collection."""

import argparse
import json
import os
import secrets
import subprocess
import time
from contextlib import ExitStack, contextmanager
from pathlib import Path
from urllib.parse import quote


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)


@contextmanager
def private_session(args):
    """Provide an owned bus and collection to credential and graphical fixtures."""
    root = args.root
    if not root.is_absolute() or root.exists():
        raise ValueError("Select a fresh absolute fixture root")
    for path in [args.daemon]:
        if not path.is_absolute() or not path.is_file():
            raise ValueError("Fixture executables must be explicit absolute files")
    root.mkdir(mode=0o700, parents=True)
    (root / "fixture-owned").write_text("OpenMIS isolated credential fixture\n")
    env = os.environ.copy()
    env["DBUS_SESSION_BUS_ADDRESS"] = f"unix:path={quote(str(root / 'bus'), safe='/')}"
    env["OPENMIS_SECRET_SERVICE_FIXTURE"] = str(root)
    env["LD_LIBRARY_PATH"] = args.library_path
    for name in ["DATA", "CONFIG", "CACHE", "RUNTIME"]:
        directory = root / name.lower()
        directory.mkdir(mode=0o700)
        env[f"XDG_{name}_DIR" if name == "RUNTIME" else f"XDG_{name}_HOME"] = str(directory)
    env["XDG_DATA_DIRS"] = str(root / "data")
    schema_directory = getattr(args, "gsettings_schema_dir", None)
    if schema_directory is not None:
        directory = Path(schema_directory)
        if not directory.is_absolute() or not (directory / "gschemas.compiled").is_file():
            raise ValueError("An explicit compiled GSettings schema directory is required")
        # D-Bus-activated accessibility services inherit the bus environment, not
        # later changes made only to the application launch environment.
        env["GSETTINGS_SCHEMA_DIR"] = str(directory)
    if args.nss_wrapper:
        if not args.nss_wrapper.is_absolute() or not args.nss_wrapper.is_file():
            raise ValueError("NSS fixture library must be an explicit absolute file")
        if any(c in str(root) for c in ":\n\r"):
            raise ValueError("This fixture root cannot be represented in a passwd entry")
        # Container hosts may omit the mapped UID from passwd. Supply only this
        # fixture's real UID/GID; keep normal Unix-socket EXTERNAL authentication.
        passwd = root / "passwd"
        group = root / "group"
        passwd.write_text(
            f"openmis-fixture:x:{os.getuid()}:{os.getgid()}:OpenMIS fixture:{root}:/bin/false\n"
        )
        group.write_text(f"openmis-fixture:x:{os.getgid()}:\n")
        env["LD_PRELOAD"] = str(args.nss_wrapper)
        env["NSS_WRAPPER_PASSWD"] = str(passwd)
        env["NSS_WRAPPER_GROUP"] = str(group)
    with ExitStack() as stack:
        bus_log = stack.enter_context((root / "bus.log").open("wb"))
        bus = subprocess.Popen(
            [
                args.dbus_daemon,
                "--session",
                "--nofork",
                "--nopidfile",
                "--address",
                env["DBUS_SESSION_BUS_ADDRESS"],
            ],
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=bus_log,
            stderr=subprocess.STDOUT,
        )
        stack.callback(stop, bus)
        deadline = time.monotonic() + 30
        while not (root / "bus").exists():
            if bus.poll() is not None or time.monotonic() >= deadline:
                raise RuntimeError("Private session bus did not start")
            time.sleep(0.05)
        keyring_log = stack.enter_context((root / "keyring.log").open("wb"))
        keyring = subprocess.Popen(
            [
                str(args.daemon),
                "--foreground",
                "--components=secrets",
                "--control-directory",
                str(root / "control"),
                "--unlock",
            ],
            env=env,
            stdin=subprocess.PIPE,
            stdout=keyring_log,
            stderr=subprocess.STDOUT,
        )
        stack.callback(stop, keyring)
        keyring.stdin.write(secrets.token_urlsafe(32).encode())
        keyring.stdin.close()
        deadline = time.monotonic() + 30
        while True:
            if keyring.poll() is not None:
                raise RuntimeError("Private credential daemon exited")
            probe = subprocess.run(
                [
                    args.gdbus,
                    "call",
                    "--session",
                    "--dest",
                    "org.freedesktop.DBus",
                    "--object-path",
                    "/org/freedesktop/DBus",
                    "--method",
                    "org.freedesktop.DBus.NameHasOwner",
                    "org.freedesktop.secrets",
                ],
                env=env,
                capture_output=True,
                timeout=5,
                check=False,
            )
            if probe.returncode == 0 and b"true" in probe.stdout:
                break
            if time.monotonic() >= deadline:
                raise RuntimeError("Private Secret Service did not become ready")
            time.sleep(0.1)
        yield root, env


def run(args):
    if not args.test_executable.is_absolute() or not args.test_executable.is_file():
        raise ValueError("Fixture executable must be an explicit absolute file")
    with private_session(args) as (root, env), (root / "tests.log").open("wb") as log:
        test = subprocess.run(
            [str(args.test_executable), "--test-threads=1"],
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=log,
            stderr=subprocess.STDOUT,
            timeout=60,
            check=False,
        )
        report = {
            "format": "openmis.secret-service-fixture/1",
            "state": "passed" if test.returncode == 0 else "failed",
            "exit_code": test.returncode,
            "isolated_bus": True,
            "synthetic_collection": True,
            "graphical_acceptance": False,
        }
        (root / "result.json").write_text(json.dumps(report, indent=2) + "\n")
        if test.returncode:
            raise RuntimeError(f"Native credential tests failed; inspect {root / 'tests.log'}")
    print(f"Native credential tests passed; evidence: {root / 'result.json'}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--daemon", type=Path, required=True)
    parser.add_argument("--test-executable", type=Path, required=True)
    parser.add_argument("--library-path", required=True)
    parser.add_argument("--nss-wrapper", type=Path)
    parser.add_argument("--dbus-daemon", default="dbus-daemon")
    parser.add_argument("--gdbus", default="gdbus")
    args = parser.parse_args()
    try:
        run(args)
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Credential fixture failed: {error}\n")


if __name__ == "__main__":
    main()
