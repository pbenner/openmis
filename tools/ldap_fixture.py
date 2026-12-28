"""Run real OpenLDAP provider checks from an explicitly selected local package tree.

No system services, package scripts or privileged ports are used. Existing fixture
roots are preserved. Plaintext LDAP is limited to this loopback-only synthetic fixture.
"""

import argparse
import json
import os
import secrets
import socket
import subprocess
import time
from pathlib import Path


def entry_ldif(dn, user_password):
    return f"""dn: dc=openmis,dc=fixture
objectClass: top
objectClass: dcObject
objectClass: organization
dc: openmis
o: Synthetic OpenMIS fixture

dn: ou=people,dc=openmis,dc=fixture
objectClass: organizationalUnit
ou: people

dn: {dn}
objectClass: inetOrgPerson
cn: Fixture User
sn: User
uid: fixture-user
userPassword: {user_password}

"""


def prepare(args):
    if not args.sysroot.is_absolute() or not args.output.is_absolute():
        raise ValueError("Select absolute package and output roots")
    root = args.output.resolve()
    packages = args.sysroot.resolve()
    if root.is_relative_to(packages) or packages.is_relative_to(root):
        raise ValueError("Output overlaps package inputs")
    if not 1024 <= args.port <= 65535:
        raise ValueError("Select an unprivileged loopback port")
    root.mkdir(mode=0o700)
    (root / "data").mkdir(mode=0o700)
    private = root / "private"
    private.mkdir(mode=0o700)
    admin_password, user_password = secrets.token_urlsafe(32), secrets.token_urlsafe(32)
    for name, value in [("admin-password", admin_password), ("user-password", user_password)]:
        path = private / name
        path.write_text(value)
        path.chmod(0o600)
    config = private / "slapd.conf"
    lines = [
        f"include {json.dumps(str(packages / 'etc/ldap/schema' / (name + '.schema')), ensure_ascii=False)}"
        for name in ["core", "cosine", "inetorgperson"]
    ]
    lines += [
        f"pidfile {json.dumps(str(private / 'slapd.pid'), ensure_ascii=False)}",
        f"argsfile {json.dumps(str(private / 'slapd.args'), ensure_ascii=False)}",
        f"modulepath {json.dumps(str(packages / 'usr/lib/ldap'), ensure_ascii=False)}",
        "moduleload back_mdb",
        "database mdb",
        "maxsize 10485760",
        'suffix "dc=openmis,dc=fixture"',
        'rootdn "cn=fixture-admin,dc=openmis,dc=fixture"',
        f"rootpw {admin_password}",
        f"directory {json.dumps(str(root / 'data'), ensure_ascii=False)}",
        "access to attrs=userPassword by self write by anonymous auth by * none",
        "access to * by * read",
    ]
    config.write_text("\n".join(lines) + "\n")
    config.chmod(0o600)
    return root, packages, private, config, admin_password, user_password


def run(args):
    root, packages, private, config, admin_password, user_password = prepare(args)
    env = dict(os.environ)
    env["LD_LIBRARY_PATH"] = str(packages / "usr/lib/x86_64-linux-gnu")
    endpoint = f"ldap://127.0.0.1:{args.port}"
    dn = "uid=fixture-user,ou=people,dc=openmis,dc=fixture"
    with (root / "slapd.log").open("w") as log:
        process = subprocess.Popen(
            [str(packages / "usr/sbin/slapd"), "-f", str(config), "-h", endpoint, "-d", "0"],
            env=env,
            stdout=log,
            stderr=log,
        )
        try:
            for _ in range(80):
                if process.poll() is not None:
                    raise RuntimeError("OpenLDAP exited before readiness; inspect its fixture log")
                try:
                    with socket.create_connection(("127.0.0.1", args.port), timeout=0.25):
                        break
                except OSError:
                    time.sleep(0.1)
            else:
                raise RuntimeError("OpenLDAP readiness deadline exceeded")
            ldif = entry_ldif(dn, user_password)
            result = subprocess.run(
                [
                    str(packages / "usr/bin/ldapadd"),
                    "-x",
                    "-H",
                    endpoint,
                    "-D",
                    "cn=fixture-admin,dc=openmis,dc=fixture",
                    "-y",
                    str(private / "admin-password"),
                ],
                input=ldif,
                env=env,
                capture_output=True,
                text=True,
                timeout=15,
            )
            if result.returncode:
                raise RuntimeError("LDAP synthetic entry preparation failed")
            test_env = dict(os.environ)
            test_env.update(
                OPENMIS_LDAP_TEST_URL=endpoint,
                OPENMIS_LDAP_TEST_DN=dn,
                OPENMIS_LDAP_TEST_PASSWORD=user_password,
            )
            result = subprocess.run(
                [args.cargo, "test", "--locked", "-p", "openmis-server", "--test", "providers"],
                cwd=args.workspace,
                env=test_env,
                capture_output=True,
                text=True,
                timeout=180,
            )
            text = result.stdout + result.stderr
            if any(value in text for value in [admin_password, user_password]):
                raise RuntimeError("A provider test exposed a fixture password")
            (root / "tests.log").write_text(text)
            print(text)
            if result.returncode:
                raise RuntimeError("Provider interoperability tests failed")
        finally:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
    (root / "result.json").write_text(
        json.dumps(
            {
                "passed": True,
                "real_ldap_server": "OpenLDAP",
                "loopback_only": True,
                "provider_test_suite": "providers",
                "system_installation": False,
            },
            indent=2,
        )
        + "\n"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sysroot", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--workspace", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--cargo", default="cargo")
    args = parser.parse_args()
    try:
        run(args)
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"LDAP fixture failed: {error}\n")


if __name__ == "__main__":
    main()
