"""Read native catalog effects for one synthetic AFS owner; never mutate SQL."""

import re


def observe_owner(reference, owner):
    if not re.fullmatch(r"[0-9]+-[0-9]+", owner):
        raise ValueError("Expected the synthetic native owner identity")
    return reference.rows(
        "openbis_prod", f"SELECT * FROM samples_all WHERE perm_id='{owner}' ORDER BY id"
    )


def verify(report, initial_stage="created"):
    catalog = report["catalog"]
    if any(catalog["before_files"].values()):
        raise ValueError("AFS catalog observations require a fresh owner")
    created = catalog[initial_stage]
    expected_counts = {
        "dataset": 1,
        "physical": 1,
        "properties": 0,
        "property_history": 0,
        "relationship_history": 1,
        "copy_history": 0,
        "events": 0,
        "messages": 1,
        "pathinfo_datasets": 0,
    }
    if {key: len(rows) for key, rows in created.items()} != expected_counts:
        raise ValueError("Unexpected native AFS registration effects")
    dataset, physical, history = (
        created[key][0] for key in ("dataset", "physical", "relationship_history")
    )
    if (
        dataset["code"] != report["owner"]
        or dataset["afs_data"] is not True
        or dataset["data_set_kind"] != "PHYSICAL"
        or physical["id"] != dataset["id"]
        or history["main_data_id"] != dataset["id"]
        or history["relation_type"] != "OWNED"
        or history["pers_id_author"] != dataset["pers_id_registerer"]
    ):
        raise ValueError("AFS registration or ownership attribution differs")
    if set(catalog) != {"before_files", *report["stages"]}:
        raise ValueError("Missing catalog observation for a file operation")
    for stage, state in catalog.items():
        if stage != "before_files" and state != created:
            raise ValueError(f"Native file operation changed catalog history: {stage}")


def observe(reference, owner):
    # Native synthetic sample permanent IDs, not user-authored SQL identifiers.
    if not re.fullmatch(r"[0-9]+-[0-9]+", owner):
        raise ValueError("Expected the synthetic native owner identity")
    key = f"SELECT id FROM data_all WHERE code='{owner}'"
    result = {}
    for label, table, column in (
        ("dataset", "data_all", "id"),
        ("physical", "external_data", "id"),
        ("properties", "data_set_properties", "ds_id"),
        ("property_history", "data_set_properties_history", "ds_id"),
        ("relationship_history", "data_set_relationships_history", "main_data_id"),
        ("copy_history", "data_set_copies_history", "data_id"),
    ):
        result[label] = reference.rows(
            "openbis_prod", f"SELECT * FROM {table} WHERE {column} IN ({key}) ORDER BY id"
        )
    result["events"] = reference.rows(
        "openbis_prod",
        f"SELECT * FROM events WHERE identifiers LIKE '%{owner}%' ORDER BY id",
    )
    result["messages"] = reference.rows(
        "messages_prod",
        f"SELECT * FROM messages WHERE meta_data::text LIKE '%{owner}%' ORDER BY id",
    )
    result["pathinfo_datasets"] = reference.rows(
        "pathinfo_prod", f"SELECT * FROM data_sets WHERE code='{owner}' ORDER BY id"
    )
    return result
