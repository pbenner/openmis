"""Preserve every baseline row and file while allowing explicit new scenario records."""

from copy import deepcopy

from forms_preservation import compare as records_compare


def compare(before, after):
    # Each scenario creates its mutation targets after the baseline. Existing
    # records, history and files must remain byte-identical; new files are kept
    # in the full snapshots, including their measured sizes and hashes.
    before_files = before["summary"]["files"]
    after_files = {k: after["summary"]["files"].get(k) for k in before_files}
    assert before_files == after_files
    comparable_after = deepcopy(after)
    comparable_after["summary"]["files"] = after_files
    checked = records_compare(before, comparable_after)
    observed = {}
    for label, historical in (("unrelated_records", False), ("unrelated_history", True)):
        initial, current = {}, {}
        for db, tables in before["rows"].items():
            initial[db], current[db] = {}, {}
            for table, rows in tables.items():
                if table.endswith("_history") != historical:
                    continue
                initial[db][table] = rows
                digests = {row["digest"] for row in rows}
                current[db][table] = [r for r in after["rows"][db][table] if r["digest"] in digests]
        assert initial == current
        observed[label] = {"before": initial, "after": current}
    observed["committed_files"] = {"before": before_files, "after": after_files}
    checked["new_committed_files"] = sorted(set(after["summary"]["files"]) - set(before_files))
    return checked, observed
