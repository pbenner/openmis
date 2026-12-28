import os
import subprocess
from pathlib import Path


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
