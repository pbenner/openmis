"""Independent complete-row preservation around guided native record mutations."""

from collections import Counter

from compatibility_preservation import identifier
from governance_cases import preservation
from native_assessment_profile import read_database

OPERATIONAL = {
    "persons",
    "events",
    "data_stores",
    "data_store_services",
    "data_store_service_data_set_types",
}
OWNERS = {
    "project": ("projects", "main_proj_id"),
    "experiment": ("experiments_all", "main_expe_id"),
    "sample": ("samples_all", "main_samp_id"),
    "data": ("data_all", "main_data_id"),
}


def snapshot(fixture):
    summary = preservation(fixture)
    reference = fixture.reference
    kwargs = {"role": "fixture_reader", "socket": reference.mount + "/socket"}
    result = {"summary": summary, "rows": {}, "record_ids": {}}
    for db in ("openbis_prod", "messages_prod", "pathinfo_prod"):
        tables = read_database(
            reference,
            db,
            {
                "tables": "SELECT relname AS name FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='public' AND c.relkind IN ('r','p') ORDER BY relname"
            },
            **kwargs,
        )["catalog"]["tables"]
        queries = {}
        for row in tables:
            name = row["name"]
            if db == "openbis_prod" and name in OPERATIONAL:
                continue
            owner = next(
                (
                    column
                    for prefix, (_, column) in OWNERS.items()
                    if name.startswith(prefix + "_") and name.endswith("_history")
                ),
                None,
            )
            owner = {
                "sample_properties_history": "samp_id",
                "experiment_properties_history": "expe_id",
                "data_set_properties_history": "ds_id",
                "data_set_copies_history": "data_id",
            }.get(name, owner)
            owner_sql = f"to_jsonb(t)->>'{owner}'" if owner else "NULL::text"
            queries[name] = (
                "SELECT digest,owner,count(*) AS copies,sum(bytes) AS bytes FROM (SELECT "
                "encode(sha256(convert_to(row_to_json(t)::text,'UTF8')),'hex') AS digest,"
                f"{owner_sql} AS owner,octet_length(row_to_json(t)::text) AS bytes "
                f"FROM public.{identifier(name)} t LIMIT 100001) bounded GROUP BY digest,owner ORDER BY digest"
            )
        values = read_database(reference, db, queries, **kwargs)["catalog"]
        for rows in values.values():
            if (
                sum(r["copies"] for r in rows) > 100000
                or sum(r["bytes"] for r in rows) > 67_108_864
            ):
                raise ValueError("Complete-row preservation budget exceeded")
        result["rows"][db] = values
    for table, _ in OWNERS.values():
        result["record_ids"][table] = [
            r["id"]
            for r in read_database(
                reference,
                "openbis_prod",
                {"ids": f"SELECT id::text FROM {identifier(table)} ORDER BY id"},
                **kwargs,
            )["catalog"]["ids"]
        ]
        if len(result["record_ids"][table]) > 4096:
            raise ValueError("Record identity preservation budget exceeded")
    return result


def compare(before, after):
    for key in ("schema", "files", "service_configuration", "native_definitions"):
        assert before["summary"][key] == after["summary"][key], key
    additions = {}
    for db, tables in before["rows"].items():
        assert set(tables) == set(after["rows"][db])
        additions[db] = {}
        for table, rows in tables.items():
            previous = Counter({r["digest"]: r["copies"] for r in rows})
            current_rows = after["rows"][db][table]
            current = Counter({r["digest"]: r["copies"] for r in current_rows})
            assert not previous - current, (db, table, "existing native row changed")
            added = current - previous
            additions[db][table] = sum(added.values())
            if table.endswith("_history") and added:
                candidates = [v for k, v in OWNERS.items() if table.startswith(k + "_")]
                assert len(candidates) == 1, (table, "Unclassified history additions")
                record_table, _ = candidates[0]
                new_ids = set(after["record_ids"][record_table]) - set(
                    before["record_ids"][record_table]
                )
                assert all(r["owner"] in new_ids for r in current_rows if r["digest"] in added), (
                    table
                )
    return {
        "unrelated_records_unchanged": True,
        "unrelated_history_unchanged": True,
        "committed_files_unchanged": True,
        "row_additions": additions,
        "method": "Complete native row digest multisets retained; new history owners belong to newly created records; schema, definitions, files and service configuration equal",
    }
