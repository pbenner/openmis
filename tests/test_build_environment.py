import os
import subprocess
from pathlib import Path

import pytest


@pytest.mark.parametrize("configured", [False, True])
def test_make_honors_the_uv_cache_directory(tmp_path, configured):
    root = Path(__file__).resolve().parents[1]
    environment = os.environ.copy()
    environment.pop("UV_CACHE_DIR", None)
    if configured:
        environment["UV_CACHE_DIR"] = str(tmp_path / "setup-uv-cache")
    result = subprocess.run(
        ["make", "--no-print-directory", "--eval=cache-dir:;@uv cache dir", "cache-dir"],
        cwd=root,
        env=environment,
        check=True,
        capture_output=True,
        text=True,
    )
    expected = tmp_path / "setup-uv-cache" if configured else root / ".cache/uv"
    assert Path(result.stdout.strip()) == expected


def test_empty_gcc_search_entries_are_removed_without_losing_user_paths():
    root = Path(__file__).resolve().parents[1]
    environment = dict(os.environ, LIBRARY_PATH=":/custom/one::/custom/two:", BASH_ENV="")
    result = subprocess.run(
        ["bash", "-c", 'source dev/environment.sh; printf "%s" "$LIBRARY_PATH"'],
        cwd=root,
        env=environment,
        check=True,
        capture_output=True,
        text=True,
    )
    assert result.stdout == "/custom/one:/custom/two"
