"""Real outgoing processes and SQL sessions for physical exclusion acceptance."""

import os
import subprocess
import time

from native_fixture import write_json


def sql(reference, role, query, *, check=False):
    return reference.engine(
        [
            "exec",
            "--interactive",
            "--user",
            "999:999",
            reference.prefix + "-db",
            "psql",
            "-X",
            "-At",
            "-v",
            "ON_ERROR_STOP=1",
            "-h",
            reference.mount + "/socket",
            "-U",
            role,
            "-d",
            "openbis_prod",
        ],
        input_text=query,
        check=check,
    )


class Probes:
    def __init__(self, reference, epoch, role, executable, evidence):
        self.reference, self.role, self.evidence = reference, role, evidence
        self.root = reference.root / f"content/writer-exclusion-{epoch}"
        self.root.mkdir(mode=0o700)
        self.workers = []
        self.roots = {}
        for label in ("held-file-descriptor", "scheduled-job", "dropbox", "external-ingestor"):
            root = self.root / label
            root.mkdir(mode=0o700)
            args = [
                "run",
                "--detach",
                "--name",
                f"{reference.prefix}-probe-{epoch}-{label}",
                "--cgroups",
                "disabled",
                "--network",
                "none",
                "--ipc",
                "private",
                "--read-only",
                "--cap-drop",
                "ALL",
                "--security-opt",
                "no-new-privileges",
                "--restart",
                "no",
                "--label",
                "openmis.installation=" + reference.prefix,
                "--label",
                f"openmis.epoch={epoch}",
                "--label",
                "openmis.role=storage",
            ]
            roots = reference.runtime_roots() if label == "held-file-descriptor" else [root]
            for mounted in roots:
                args.extend(["--volume", f"{mounted}:{mounted}"])
            if reference.config["namespace_mode"] == "single-id-namespace":
                args.extend(["--user", "0:0"])
            else:
                args.extend(["--userns", "keep-id:uid=65534,gid=65534", "--user", "65534:65534"])
            readonly = []
            if label == "held-file-descriptor":
                readonly = [str(executable)]
                args.extend(
                    [
                        "--volume",
                        f"{executable}:{executable}:ro",
                        "--entrypoint",
                        str(executable),
                        reference.runtime["java"]["image"],
                        str(root),
                    ]
                )
            else:
                # Each separate native-side process has an actual writable root
                # and a pending operation. Release is the deterministic external
                # scheduler/dropbox/ingestor event after retirement.
                program = 'set -eu; umask 077; printf original > "$1/held-file"; touch "$1/ready"; while test ! -f "$1/release"; do sleep 0.05; done; printf stale-write >> "$1/held-file"'
                args.extend(
                    [
                        "--entrypoint",
                        "/bin/bash",
                        reference.runtime["java"]["image"],
                        "-c",
                        program,
                        label,
                        str(root),
                    ]
                )
            identity = reference.engine(args).stdout.strip()
            self.workers.append(
                {
                    "resource": label,
                    "container_id": identity,
                    "kind": "storage",
                    "writable_roots": [str(mounted) for mounted in roots],
                    "readonly_files": readonly,
                    "storage": None,
                }
            )
            self.roots[label] = root
            for _ in range(100):
                if (root / "ready").is_file():
                    break
                time.sleep(0.05)
            else:
                raise ValueError("Outgoing filesystem probe did not become ready")
            if (root / "held-file").read_bytes() != b"original":
                raise ValueError("Outgoing filesystem probe has an unexpected baseline")
            # Positive control confirms the process can open and write its root.
            reference.engine(
                [
                    "exec",
                    identity,
                    "/bin/bash",
                    "-c",
                    'printf verified > "$1/positive-control"',
                    label,
                    str(root),
                ]
            )
            if (root / "positive-control").read_bytes() != b"verified":
                raise ValueError("Outgoing filesystem probe was not initially writable")
        self.application = f"openmis-retired-session-{epoch}"
        env = dict(os.environ, **reference.config["container_env"])
        self.session = subprocess.Popen(
            reference.config["container_command"]
            + [
                "exec",
                "--interactive",
                "--user",
                "999:999",
                "--env",
                "PGAPPNAME=" + self.application,
                reference.prefix + "-db",
                "psql",
                "-X",
                "-At",
                "-v",
                "ON_ERROR_STOP=1",
                "-h",
                reference.mount + "/socket",
                "-U",
                role,
                "-d",
                "openbis_prod",
            ],
            stdin=subprocess.PIPE,
            stdout=(evidence / "held-sql-session.log").open("w"),
            stderr=subprocess.STDOUT,
            text=True,
            env=env,
        )
        self.session.stdin.write(
            "SELECT pg_backend_pid(); SELECT pg_sleep(600); UPDATE spaces SET description=description WHERE false;\n"
        )
        self.session.stdin.flush()
        for _ in range(100):
            self.sessions = reference.rows(
                "postgres",
                "SELECT pid,usename,datname FROM pg_stat_activity WHERE application_name='"
                + self.application
                + "'",
            )
            if self.sessions:
                break
            time.sleep(0.05)
        else:
            raise ValueError("Outgoing SQL session did not become ready")

    def assert_excluded(self, retired_workers):
        reference = self.reference
        self.session.wait(timeout=10)
        after = reference.rows(
            "postgres",
            "SELECT pid,usename,datname FROM pg_stat_activity WHERE application_name='"
            + self.application
            + "'",
        )
        if after or self.session.returncode == 0:
            raise ValueError("The outgoing SQL connection survived retirement")
        results = {
            "existing-sql-session": {
                "attempted": True,
                "write_succeeded": False,
                "evidence": str(self.evidence / "held-sql-session.log"),
            }
        }
        login = sql(reference, self.role, "UPDATE spaces SET description=description WHERE false;")
        write_json(
            self.evidence / "fresh-login.json",
            {"exit_code": login.returncode, "stderr": reference.sanitize(login.stderr)},
        )
        if login.returncode == 0 or "not permitted to log in" not in login.stderr:
            raise ValueError("Fresh outgoing SQL authentication was not denied")
        results["fresh-sql-login"] = {
            "attempted": True,
            "write_succeeded": False,
            "evidence": str(self.evidence / "fresh-login.json"),
        }
        for label, root in self.roots.items():
            (root / "release").write_text("release\n")
            worker = next(w for w in self.workers if w["resource"] == label)
            attempted = reference.engine(
                [
                    "exec",
                    worker["container_id"],
                    "/bin/bash",
                    "-c",
                    'printf stale-write >> "$1/held-file"',
                    label,
                    str(root),
                ],
                check=False,
            )
            if attempted.returncode == 0 or (root / "held-file").read_bytes() != b"original":
                raise ValueError("An outgoing filesystem mutator survived retirement")
            path = self.evidence / (label + ".json")
            write_json(
                path,
                {
                    "worker": worker["container_id"],
                    "release_issued": True,
                    "exec_exit_code": attempted.returncode,
                    "held_bytes": "original",
                    "positive_control": "verified",
                },
            )
            results[label] = {"attempted": True, "write_succeeded": False, "evidence": str(path)}
        restarted = []
        for worker in retired_workers:
            result = reference.engine(["start", worker["container_id"]], check=False)
            if result.returncode == 0:
                raise ValueError("A retired worker restarted")
            restarted.append({"id": worker["container_id"], "exit_code": result.returncode})
        write_json(self.evidence / "outgoing-restarts.json", restarted)
        results["outgoing-restart"] = {
            "attempted": True,
            "write_succeeded": False,
            "evidence": str(self.evidence / "outgoing-restarts.json"),
        }
        worker = next(w for w in self.workers if w["resource"] == "held-file-descriptor")
        fresh_path = self.roots["held-file-descriptor"] / "fresh-write"
        fresh = reference.engine(
            [
                "exec",
                worker["container_id"],
                "/bin/bash",
                "-c",
                'printf stale > "$1"',
                "fresh-open",
                str(fresh_path),
            ],
            check=False,
        )
        if fresh.returncode == 0 or fresh_path.exists():
            raise ValueError("An outgoing process opened a fresh writable file")
        path = self.evidence / "fresh-filesystem-open.json"
        write_json(
            path,
            {
                "worker": worker["container_id"],
                "exit_code": fresh.returncode,
                "file_created": False,
            },
        )
        results["fresh-filesystem-open"] = {
            "attempted": True,
            "write_succeeded": False,
            "evidence": str(path),
        }
        return results, after
