"""Timing-only harness variants cannot remove or change workflow assertions."""

import importlib
from pathlib import Path

import pytest


@pytest.mark.parametrize("change", [None, "assertion", "unapproved_wait"])
def test_source_comparison_allows_only_the_added_receipt_waits(monkeypatch, tmp_path, change):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("us7_scenario_sources")
    original = "def pending(page):\n    assert page\n\ndef settle(page, completed):\n    assert completed\n    return completed\n"
    current = original
    intermediate = original
    for name, message in module.WAITS.items():
        signature = (
            "def pending(page):\n" if name == "pending" else "def settle(page, completed):\n"
        )
        addition = f"    page.wait(lambda: True, {message!r})\n"
        current = current.replace(signature, signature + addition)
        if name == "settle":
            intermediate = intermediate.replace(signature, signature + addition)
    if change == "assertion":
        intermediate = intermediate.replace("assert completed", "assert True")
    elif change == "unapproved_wait":
        intermediate = intermediate.replace("lambda: True", "lambda: False")
    # The matrix can predate the second wait; the collector separately requires
    # the current helper's real browser regression to pass.
    for folder, text in (("old", original), ("intermediate", intermediate), ("tools", current)):
        directory = tmp_path / folder
        directory.mkdir()
        (directory / "ui_actions.py").write_text(text)
    variants = {
        name: {
            "root": tmp_path / name,
            "files": {"ui_actions.py": module.digest(tmp_path / name / "ui_actions.py")},
        }
        for name in ("old", "intermediate")
    }
    if change:
        with pytest.raises(AssertionError, match="Existing workflow steps"):
            module.sources(tmp_path, variants)
    else:
        value = module.sources(tmp_path, variants)
        assert "sole permitted source delta" in value["comparison"]
        assert len(value["variants"]) == 2
