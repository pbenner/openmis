"""One-shot restricted recovery in the original filesystem UID/GID namespace.

SQL credentials can only resolve old prepared transactions. The process exits
and its container is removed before the fixture admits the next Java writer.
"""

import json
from pathlib import Path
from urllib.parse import unquote, urlsplit

from compatibility_fixture import private
from compatibility_generation import endpoint
from compatibility_scenarios import load
from native_fixture import write_json


def execute(fixture, path, *, retain=False):
    reference = fixture.reference
    settings = load(path)
    files = {Path(p) for p in load(fixture.root / "storage-worker.json")["readonly_files"]}
    files.add(fixture.executable)
    number = len(list(fixture.root.glob("recovery-container-*.json")))
    for participant in settings["action"].get("participants", []):
        connection = participant["connection"]
        original = urlsplit(Path(connection["url_file"]).read_text().strip())
        target = fixture.root / f"recovery-{number}-{participant['resource']}.url"
        private(
            target,
            endpoint(connection["role"], unquote(original.password), connection["database"], 5432)
            + "\n",
        )
        connection["url_file"] = str(target)
        files.add(target)
    config = fixture.root / f"recovery-container-{number}.json"
    private(config, json.dumps(settings) + "\n")
    files.add(config)
    args = [
        "run",
        "--name",
        f"{reference.prefix}-recovery-{settings['core']['epoch']}-{number}",
        "--cgroups",
        "disabled",
        "--network",
        "container:" + reference.prefix + "-db",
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
        f"openmis.epoch={settings['core']['epoch']}",
        "--label",
        "openmis.role=storage",
    ]
    for file in sorted(files):
        if not file.is_absolute() or file.is_symlink() or not file.is_file():
            raise ValueError("Regular explicit recovery inputs required")
        args.extend(["--volume", f"{file}:{file}:ro"])
    content = reference.root / "content"
    args.extend(["--volume", f"{content}:{content}"])
    if reference.config["namespace_mode"] == "single-id-namespace":
        args.extend(["--user", "0:0"])
    else:
        args.extend(["--userns", "keep-id:uid=65534,gid=65534", "--user", "65534:65534"])
    args.extend(
        [
            "--entrypoint",
            str(fixture.executable),
            reference.runtime["java"]["image"],
            "governance-worker",
            "--settings",
            str(config),
        ]
    )
    if not retain:
        args.insert(1, "--rm")
    else:
        write_json(
            fixture.root / f"recovery-worker-{number}.json",
            {
                "resource": settings["core"]["files"]["resource"],
                "container_name": f"{reference.prefix}-recovery-{settings['core']['epoch']}-{number}",
                "kind": "storage",
                "writable_roots": [str(content)],
                "readonly_files": [str(p) for p in sorted(files)],
                "storage": {
                    key: settings["core"]["files"][value]
                    for key, value in (
                        ("native", "committed_root"),
                        ("state", "state_root"),
                        ("staging", "staging_root"),
                    )
                },
            },
        )
    return reference.engine(args, timeout=3600, check=False)
