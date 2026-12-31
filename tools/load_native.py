"""Read-only observations of the isolated native and control databases."""

import json

from compatibility_fixture import CycleFixture
from load_configuration import read_json
from native_fixture import load_config


def literal(value):
    if not isinstance(value, str) or "\0" in value:
        raise ValueError("Invalid native observation string")
    return "'" + value.replace("'", "''") + "'"


class Native:
    def __init__(self, settings):
        self.reference = CycleFixture(load_config(settings["fixture_config"]))
        self.control = read_json(settings["control_manifest"], private=True)

    def rows(self, query, *, control=False, database=None, timeout_seconds=30):
        metadata = self.control
        arguments = [
            "exec",
            "--interactive",
            "--user",
            "999:999",
            metadata["container_name"] if control else self.reference.prefix + "-db",
            "psql",
            "-X",
            "-qAt",
            "-v",
            "ON_ERROR_STOP=1",
            "-h",
            (metadata["native_mount"] if control else self.reference.mount) + "/socket",
        ]
        if control:
            arguments += ["-p", str(metadata["port"])]
        arguments += [
            "-U",
            "control_admin" if control else "fixture_operator",
            "-d",
            database or (metadata["control_database"] if control else "openbis_prod"),
        ]
        sql = (
            "BEGIN READ ONLY; SET LOCAL statement_timeout='20s'; SELECT coalesce(json_agg(r),'[]'::json) FROM ("
            + query
            + ") r; COMMIT;"
        )
        result = self.reference.engine(arguments, input_text=sql, timeout=timeout_seconds)
        return json.loads(result.stdout)

    def generation(self):
        rows = self.rows(
            "SELECT id,epoch::text,active_family,mode,release_manifest->'native_cycle_fixture' AS fixture_only FROM openmis_control.installation",
            control=True,
        )
        if (
            len(rows) != 1
            or rows[0]["fixture_only"] is not True
            or rows[0]["active_family"] != "openmis"
            or rows[0]["mode"] != "enabled"
        ):
            raise ValueError("Load requires the owned enabled native fixture generation")
        return rows[0]

    def sample(self):
        stats = """SELECT json_build_object(
            'database',current_database(),
            'max_connections',current_setting('max_connections')::integer,
            'shared_buffers',current_setting('shared_buffers'),
            'track_io_timing',current_setting('track_io_timing'),
            'databases',(SELECT coalesce(json_agg(r),'[]') FROM
                (SELECT datname,numbackends,xact_commit,xact_rollback,blks_read,blks_hit,
                    temp_files,temp_bytes,deadlocks,blk_read_time,blk_write_time,stats_reset
                 FROM pg_stat_database WHERE datname IS NOT NULL) r),
            'activity',(SELECT coalesce(json_agg(r),'[]') FROM
                (SELECT datname,state,wait_event_type,wait_event,count(*) AS connections
                 FROM pg_stat_activity GROUP BY datname,state,wait_event_type,wait_event) r),
            'prepared',(SELECT json_build_object('count',count(*),'oldest_seconds',
                 coalesce(max(extract(epoch FROM clock_timestamp()-prepared)),0)) FROM pg_prepared_xacts)
            ) AS value"""
        activity = self.rows(
            """SELECT coalesce((SELECT json_agg(q) FROM (
                SELECT state,count(*) AS count,
                    max(extract(epoch FROM clock_timestamp()-created_at)) AS oldest_seconds
                FROM openmis_control.job WHERE state IN ('queued','running','recovering')
                GROUP BY state) q), '[]'::json) AS queue,
            json_build_object(
                'pending',(SELECT count(*) FROM openmis_control.search_pending),
                'publication_blocked',EXISTS(SELECT 1 FROM openmis_control.publication_barrier),
                'scan_complete',s.scan_complete,'step',s.step) AS search
            FROM openmis_control.installation i LEFT JOIN openmis_control.search_projection_state s
                ON s.installation_id=i.id WHERE i.singleton""",
            control=True,
        )[0]
        return {
            "native": self.rows(stats)[0]["value"],
            "control": self.rows(stats, control=True)[0]["value"],
            "queue": activity["queue"],
            "search": activity["search"],
            "scope": "database-clusters-and-control-queue",
            "connections_are_not_pool_wait_measurements": True,
        }

    def population(self, inventory):
        return self.rows(
            "SELECT count(*) AS record_count, encode(sha256(convert_to(coalesce(string_agg(s.perm_id,E'\\n' ORDER BY s.perm_id COLLATE \"C\"),''),'UTF8')),'hex') AS ids_sha256 FROM samples_all s JOIN sample_types t ON t.id=s.saty_id WHERE s.del_id IS NULL AND t.code="
            + literal(inventory["type_code"])
        )[0]

    def effects(self, inventory, journal, seed_receipt):
        population = self.population(inventory)
        expected = {key: seed_receipt[key] for key in ("record_count", "ids_sha256")}
        if population != expected:
            raise ValueError("Native population changed from the measured seed")
        high_watermark = seed_receipt["history_high_watermark"]
        if type(high_watermark) is not int or high_watermark < 0:
            raise ValueError("Invalid native history baseline")
        history = self.rows(
            "SELECT s.perm_id AS target,count(*) AS effects FROM sample_properties_history h "
            "JOIN samples_all s ON s.id=h.samp_id JOIN sample_types t ON t.id=s.saty_id "
            "JOIN sample_type_property_types a ON a.id=h.stpt_id JOIN property_types p ON p.id=a.prty_id "
            "WHERE h.id>"
            + str(high_watermark)
            + " AND t.code="
            + literal(inventory["type_code"])
            + " AND p.code="
            + literal(inventory["mutation_property"])
            + " GROUP BY s.perm_id"
        )
        wanted = {
            row["target"]: row["n"]
            for row in journal.db.execute(
                "SELECT target,count(*) AS n FROM intent WHERE state='completed' GROUP BY target"
            )
        }
        if {row["target"]: row["effects"] for row in history} != wanted:
            raise ValueError("Native history has lost, duplicate or unaccounted mutation effects")
        checked = 0
        cursor = journal.db.execute(
            "SELECT key,operation_id,state FROM intent WHERE operation_id IS NOT NULL"
        )
        while rows := cursor.fetchmany(500):
            keys = ",".join(literal(row["key"]) for row in rows)
            jobs = self.rows(
                "SELECT id,idempotency_key,state FROM openmis_control.job WHERE idempotency_key IN ("
                + keys
                + ")",
                control=True,
            )
            expected_jobs = {row["key"]: row for row in rows}
            if len(jobs) != len(rows):
                raise ValueError("Acknowledged load work has a missing or duplicate durable job")
            for job in jobs:
                intent = expected_jobs[job["idempotency_key"]]
                if (
                    job["id"] != intent["operation_id"]
                    or job["state"] != "completed"
                    or intent["state"] != "completed"
                ):
                    raise ValueError("Acknowledged load mutation did not complete durably")
                checked += 1
        prepared = self.rows("SELECT gid,database FROM pg_prepared_xacts", database="postgres")
        if prepared:
            raise ValueError("Load run left prepared native transactions")
        return {
            "state": "passed",
            "population": population,
            "acknowledged_effects": checked,
            "native_history_effects": sum(wanted.values()),
            "native_history_targets": len(wanted),
            "lost_acknowledged_effects": 0,
            "duplicate_effects": 0,
            "prepared_transactions": [],
            "scope": "native-sql-and-durable-jobs",
            "java_readback_performed": False,
        }
