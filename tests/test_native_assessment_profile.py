import hashlib
import importlib
import json
from pathlib import Path
from types import SimpleNamespace

import pytest


@pytest.fixture
def profile(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / "tools"))
    return importlib.import_module("native_assessment_profile")


def test_schema_fingerprints_separate_sequence_positions_from_shape(profile):
    a = {"sequencename": "native", "last_value": 4, "sequenceowner": "old", "increment_by": 1}
    b = dict(a, last_value=9999, sequenceowner="new")
    assert profile.fingerprint("sequences", [a]) == profile.fingerprint("sequences", [b])
    assert profile.fingerprint("sequences", [a]) != profile.fingerprint(
        "sequences", [dict(b, increment_by=2)]
    )


def test_internal_trigger_normalization_preserves_enabled_state_and_action(profile):
    def trigger(key, internal=True):
        return {
            "name": f"RI_ConstraintTrigger_a_{key}",
            "internal": internal,
            "enabled": "O",
            "constraint_name": "fk",
            "definition": f'CREATE CONSTRAINT TRIGGER "RI_ConstraintTrigger_a_{key}" AFTER DELETE ON public.a FROM b EXECUTE FUNCTION action()',
        }

    assert profile.fingerprint("triggers", [trigger(1)]) == profile.fingerprint(
        "triggers", [trigger(100)]
    )
    assert profile.fingerprint("triggers", [trigger(1, False)]) != profile.fingerprint(
        "triggers", [trigger(100, False)]
    )
    assert profile.fingerprint("triggers", [trigger(1)]) != profile.fingerprint(
        "triggers", [dict(trigger(1), enabled="D")]
    )
    with pytest.raises(ValueError, match="Unexpected internal"):
        profile.fingerprint("triggers", [dict(trigger(1), definition="different trigger")])


def test_migration_bytes_are_hashed_without_normalizing_source_or_status(profile):
    source = b"native migration\n"
    old = {
        "db_version": "213",
        "module_name": "module",
        "run_status": "SUCCESS",
        "module_code": "\\x" + source.hex(),
        "run_status_timestamp": "old",
        "run_exception": None,
    }
    observed = {
        "db_version": "213",
        "module_name": "module",
        "run_status": "SUCCESS",
        "module_sha256": hashlib.sha256(source).hexdigest(),
        "exception": False,
    }
    assert profile.fingerprint("version_records", [old]) == profile.fingerprint(
        "version_records", [observed]
    )
    assert profile.fingerprint("version_records", [old]) != profile.fingerprint(
        "version_records", [dict(observed, run_status="FAILED")]
    )


def test_fixture_catalog_capture_uses_read_only_bounded_snapshot(profile):
    calls = []

    def execute(family, command):
        calls.append((family, command))
        return SimpleNamespace(stdout=json.dumps({"catalog": {"relations": []}}) + "\n")

    result = profile.read_database(
        SimpleNamespace(execute=execute), "native", {"relations": "SELECT 1 AS id"}
    )
    assert result == {"catalog": {"relations": []}}
    assert len(calls) == 1
    sql = calls[0][1][-1]
    assert "REPEATABLE READ READ ONLY" in sql
    assert "LIMIT 4097" in sql
    assert "statement_timeout='30s'" in sql
    assert sql.endswith("COMMIT;")
