"""Capture history intervals and author attribution from the pinned native API."""

import argparse
from pathlib import Path

from native_mutation_probe import CLASSES, PLURALS, Probe, run
from native_oracle import dto

TABLES = {
    "project": [("project_relationships_history", "main_proj_id")],
    "experiment": [
        ("experiment_properties_history", "expe_id"),
        ("experiment_relationships_history", "main_expe_id"),
    ],
    "sample": [
        ("sample_properties_history", "samp_id"),
        ("sample_relationships_history", "main_samp_id"),
    ],
    "dataset": [
        ("data_set_properties_history", "ds_id"),
        ("data_set_relationships_history", "main_data_id"),
        ("data_set_copies_history", "data_id"),
    ],
}


class HistoryProbe(Probe):
    def capture(self, label):
        super().capture(label)
        observed = {}
        for kind, tables in TABLES.items():
            if kind not in self.ids:
                continue
            key = int(self.report["states"][label][kind]["row"]["id"])
            stored = {}
            for table, owner in tables:
                fields = "h.*,json_value::text AS json_text" if "properties" in table else "h.*"
                stored[table] = self.reference.rows(
                    "openbis_prod",
                    f"SELECT {fields} FROM {table} h WHERE {owner}={key} ORDER BY id",
                )
            api = self.request(
                "get" + PLURALS[kind],
                [self.ids[kind]],
                dto(
                    f"{kind}.fetchoptions.{CLASSES[kind]}FetchOptions",
                    history=dto(
                        "history.fetchoptions.HistoryEntryFetchOptions",
                        author=dto("person.fetchoptions.PersonFetchOptions"),
                    ),
                ),
            )
            observed[kind] = {"stored": stored, "api": api}
        self.report.setdefault("history", {})[label] = observed
        self.save()

    def cleanup(self):
        deletion = self.request(
            "deleteSamples",
            [self.ids["sample"]],
            dto("sample.delete.SampleDeletionOptions", reason="OpenMIS history observation"),
        )
        self.report["history_deletion"] = deletion
        self.save()
        self.capture("history_trashed")
        self.request("revertDeletions", [deletion])
        self.capture("history_restored")
        super().cleanup()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference-config", "seed-profile", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--fixture-only", action="store_true", required=True)
    parser.add_argument("--datastore", required=True)
    parser.set_defaults(movements=False)
    try:
        run(parser.parse_args(), HistoryProbe, [Path(__file__)])
    except (OSError, ValueError, RuntimeError) as error:
        parser.exit(1, f"Native history probe failed: {error}\n")


if __name__ == "__main__":
    main()
