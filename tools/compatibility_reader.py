"""Provision the physical fixture's bounded reader and explicit private URLs."""

import re

from compatibility_fixture import private


def restrict_public_routines(reference, writers):
    if not writers or any(not re.fullmatch(r"[a-z_][a-z0-9_]{0,62}", role) for role in writers):
        raise ValueError("Invalid fixture writer role inventory")
    changes = {}
    for database in ("openbis_prod", "messages_prod", "pathinfo_prod"):
        routines = reference.rows(
            database,
            "SELECT p.oid::regprocedure::text AS identity, "
            "format('REVOKE EXECUTE ON FUNCTION %s FROM PUBLIC;',p.oid::regprocedure) AS revoke "
            "FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace "
            "WHERE n.nspname='public' AND (p.provolatile='v' OR p.prosecdef) ORDER BY p.oid::regprocedure::text LIMIT 4097",
        )
        if len(routines) > 4096:
            raise ValueError("Native routine privilege inventory exceeds the fixture budget")
        # Preserve invocation rights for explicitly inventoried native writers.
        # A SELECT-only account must not inherit mutable routine execution from
        # PUBLIC, even when its default transaction mode is read-only.
        reference.operator(
            database,
            "GRANT EXECUTE ON ALL FUNCTIONS IN SCHEMA public TO "
            + ",".join(writers)
            + ";\n"
            + "\n".join(r["revoke"] for r in routines),
        )
        changes[database] = [r["identity"] for r in routines]
    return changes


def provision(reference, credentials):
    from compatibility_generation import endpoint

    password = credentials["reader"]
    private(reference.root / "private/reader-password", password + "\n")
    reference.operator(
        "postgres",
        f"CREATE ROLE fixture_reader LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD '{password}'; ALTER ROLE fixture_reader SET default_transaction_read_only=on;",
    )
    for label, database in (
        ("main", "openbis_prod"),
        ("messages", "messages_prod"),
        ("pathinfo", "pathinfo_prod"),
    ):
        reference.operator(
            database,
            f"GRANT CONNECT ON DATABASE {database} TO fixture_reader; "
            "GRANT USAGE ON SCHEMA public TO fixture_reader; "
            "GRANT SELECT ON ALL TABLES IN SCHEMA public TO fixture_reader; "
            "GRANT SELECT ON ALL SEQUENCES IN SCHEMA public TO fixture_reader; "
            "GRANT EXECUTE ON FUNCTION pg_control_system() TO fixture_reader;",
        )
        for suffix, role, secret in (
            ("read", "fixture_reader", password),
            ("operator", "fixture_operator", credentials["operator"]),
        ):
            private(
                reference.root / "private" / f"{label}-{suffix}.url",
                endpoint(role, secret, database, 5432, socket=reference.root / "socket") + "\n",
            )
    return restrict_public_routines(
        reference, ["fixture_owner", "fixture_legacy_1", "fixture_recovery"]
    )
