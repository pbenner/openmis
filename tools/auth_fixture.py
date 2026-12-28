"""Run authentication HTTP and provider checks in the native fixture's private network.

Uses explicit package/output roots and the existing native/control fixture manifests.
The LDAP container has no published ports and is stopped even when a test fails.
"""

import argparse
import json
import re
import subprocess
import sys
import time
from pathlib import Path

from ldap_fixture import entry_ldif, prepare
from native_fixture import Fixture, load_config


def run(args):
    reference = Fixture(load_config(args.reference_config))
    if not re.fullmatch(r"[a-z][a-z0-9-]{0,40}", args.name):
        raise ValueError("Invalid fixture container name")
    root, packages, private, config, admin_password, user_password = prepare(args)
    reference.secret_values.extend([admin_password, user_password])
    endpoint = f"ldap://127.0.0.1:{args.port}"
    dn = "uid=fixture-user,ou=people,dc=openmis,dc=fixture"
    env_file = private / "auth.env"
    env_file.write_text(
        f"OPENMIS_LDAP_TEST_URL={endpoint}\nOPENMIS_LDAP_TEST_DN={dn}\nOPENMIS_LDAP_TEST_PASSWORD={user_password}\n"
    )
    env_file.chmod(0o600)
    command = [
        "run",
        "--detach",
        "--name",
        args.name,
        "--cgroups",
        "disabled",
        "--network",
        "container:" + reference.prefix + "-db",
        "--volume",
        f"{root}:{root}",
        "--volume",
        f"{packages}:{packages}:ro",
        "--env",
        f"LD_LIBRARY_PATH={packages / 'usr/lib/x86_64-linux-gnu'}",
    ]
    slapd = [str(packages / "usr/sbin/slapd"), "-f", str(config), "-h", endpoint, "-d", "0"]
    image = reference.runtime["java"]["image"]
    if reference.config["namespace_mode"] == "single-id-namespace":
        command += [
            "--entrypoint",
            "/usr/bin/unshare",
            image,
            "--user",
            "--map-user=65534",
            "--map-group=65534",
            *slapd,
        ]
    else:
        command += [
            "--userns",
            "keep-id:uid=65534,gid=65534",
            "--user",
            "65534:65534",
            "--entrypoint",
            slapd[0],
            image,
            *slapd[1:],
        ]
    reference.engine(command)
    try:
        auth = [
            "-x",
            "-H",
            endpoint,
            "-D",
            "cn=fixture-admin,dc=openmis,dc=fixture",
            "-y",
            str(private / "admin-password"),
        ]
        prefix = ["exec", "--interactive", "--user", "65534:65534", args.name]
        for _ in range(80):
            ready = reference.engine(
                [*prefix, str(packages / "usr/bin/ldapwhoami"), *auth], check=False
            )
            if ready.returncode == 0:
                break
            time.sleep(0.1)
        else:
            raise RuntimeError("Private LDAP fixture readiness deadline exceeded")
        reference.engine(
            [*prefix, str(packages / "usr/bin/ldapadd"), *auth],
            input_text=entry_ldif(dn, user_password),
        )
        suites = {}
        for suite in ["providers", "auth-http"]:
            result = subprocess.run(
                [
                    sys.executable,
                    str(Path(__file__).with_name("control_fixture.py")),
                    "--reference-config",
                    str(args.reference_config),
                    "test",
                    "--manifest",
                    str(args.control_manifest),
                    "--workspace",
                    str(args.workspace),
                    "--cargo",
                    args.cargo,
                    "--suite",
                    suite,
                    "--auth-env-file",
                    str(env_file),
                    *(
                        ["--participant-env-file", str(args.participant_env_file)]
                        if args.participant_env_file
                        else []
                    ),
                ],
                capture_output=True,
                text=True,
                timeout=180,
            )
            output = result.stdout + result.stderr
            if any(secret in output for secret in [admin_password, user_password]):
                raise RuntimeError("Authentication test output exposed a fixture credential")
            (root / f"{suite}.log").write_text(output)
            print(output)
            if result.returncode:
                raise RuntimeError(f"Authentication {suite} checks failed")
            suites[suite] = "passed"
        (root / "result.json").write_text(
            json.dumps(
                {
                    "suites": suites,
                    "network": "private-native-fixture",
                    "published_ports": [],
                    "native_schema": "unchanged",
                    "ldap": "OpenLDAP",
                },
                indent=2,
            )
            + "\n"
        )
    finally:
        logs = reference.engine(["logs", args.name], check=False)
        (root / "slapd.log").write_text(reference.sanitize(logs.stdout + logs.stderr))
        reference.engine(["stop", "--time", "10", args.name], check=False)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference-config", type=Path, required=True)
    parser.add_argument("--control-manifest", type=Path, required=True)
    parser.add_argument("--participant-env-file", type=Path)
    parser.add_argument("--sysroot", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--workspace", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--cargo", default="cargo")
    args = parser.parse_args()
    try:
        run(args)
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Authentication fixture failed: {error}\n")


if __name__ == "__main__":
    main()
