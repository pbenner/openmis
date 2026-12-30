import importlib
import os
import subprocess
from pathlib import Path


def test_fixture_restart_preserves_database_and_uses_disk_backed_dynamic_segments(
    tmp_path, monkeypatch
):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / "tools"))
    fixture = importlib.import_module("control_fixture")
    root = tmp_path / "retained fixture ü"
    root.mkdir()
    binaries = tmp_path / "bin"
    binaries.mkdir()
    initdb = binaries / "initdb"
    initdb.write_text(
        '#!/bin/sh\nset -eu\n[ "$1" = -D ]\nmkdir "$2"\n'
        'printf "18\\n" > "$2/PG_VERSION"\nprintf "initialized\\n" >> "$STARTUP_LOG"\n'
    )
    postgres = binaries / "postgres"
    postgres.write_text('#!/bin/sh\nprintf "%s\\n" "$@" >> "$STARTUP_LOG"\n')
    for binary in (initdb, postgres):
        binary.chmod(0o700)
    log = tmp_path / "startup.log"
    env = dict(
        os.environ, PATH=str(binaries) + os.pathsep + os.environ["PATH"], STARTUP_LOG=str(log)
    )
    command = fixture.database_command(str(root), 55499, True)
    subprocess.run(["/bin/sh", "-c", command], env=env, check=True, capture_output=True)
    retained = root / "data" / "existing-database"
    retained.write_bytes(b"retained native fixture")
    subprocess.run(["/bin/sh", "-c", command], env=env, check=True, capture_output=True)
    assert retained.read_bytes() == b"retained native fixture"
    lines = log.read_text().splitlines()
    assert lines.count("initialized") == 1
    assert lines.count("dynamic_shared_memory_type=mmap") == 2
    assert lines.count("unix_socket_directories=" + str(root / "socket")) == 2
