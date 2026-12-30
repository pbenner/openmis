"""Independent native SQL projections and Java follow-up for administration evidence."""

import re

from collaboration_recovery import literal
from native_oracle import dto, request_identities


def rows(fixture, query):
    return fixture.reference.rows("openbis_prod", query)


def identity(fixture, identity_id):
    found = rows(
        fixture,
        "SELECT id::text AS id,user_id,first_name,last_name,email,is_active,pers_id_registerer::text AS actor "
        "FROM persons WHERE id::text=" + literal(identity_id),
    )
    if not found:
        return {"exists": False}
    value = found[0]
    return {
        "id": value["id"],
        "user_name": value["user_id"],
        "display_name": " ".join(
            v for v in [value["first_name"], value["last_name"]] if v is not None
        ),
        "email": value["email"],
        "active": value["is_active"],
    }


def group(fixture, code):
    found = rows(
        fixture,
        "SELECT code,description FROM authorization_groups WHERE code=" + literal(code),
    )
    return {"id": code, **found[0]} if found else {"exists": False}


def membership(fixture, identity_id):
    found = rows(
        fixture,
        "SELECT a.ag_id::text||':'||a.pers_id::text AS id,g.code AS group_id,a.pers_id::text AS identity_id "
        "FROM authorization_group_persons a JOIN authorization_groups g ON g.id=a.ag_id "
        "WHERE a.ag_id::text||':'||a.pers_id::text=" + literal(identity_id),
    )
    return found[0] if found else {"exists": False}


def grant(fixture, identity_id):
    found = rows(
        fixture,
        "SELECT r.id::text AS id,r.role_code,r.pers_id_grantee::text AS person,g.code AS group_code,"
        "s.code AS space,p.perm_id AS project FROM role_assignments r "
        "LEFT JOIN authorization_groups g ON g.id=r.ag_id_grantee "
        "LEFT JOIN spaces s ON s.id=r.space_id LEFT JOIN projects p ON p.id=r.project_id "
        "WHERE r.id::text=" + literal(identity_id),
    )
    if not found:
        return {"exists": False}
    value = found[0]
    scope = {"kind": "instance"}
    if value["project"] is not None:
        scope = {"kind": "project", "entity_id": value["project"]}
    elif value["space"] is not None:
        scope = {"kind": "space", "entity_id": value["space"]}
    return {
        "id": value["id"],
        "subject": {
            "kind": "identity" if value["person"] is not None else "group",
            "id": value["person"] if value["person"] is not None else value["group_code"],
        },
        "role": value["role_code"],
        "scope": scope,
    }


def roles(fixture):
    constraints = rows(
        fixture,
        "SELECT pg_get_constraintdef(oid) AS definition FROM pg_constraint "
        "WHERE contypid=(SELECT atttypid FROM pg_attribute "
        "WHERE attrelid='public.role_assignments'::regclass AND attname='role_code') AND contype='c'",
    )
    codes = set()
    for constraint in constraints:
        codes.update(re.findall(r"'([A-Z_]+)'", constraint["definition"]))
    assert codes and "DISABLED" not in codes
    return sorted(codes)


def events(fixture, code):
    return rows(
        fixture,
        "SELECT id::text,event_type,entity_type,identifiers,description,reason,pers_id_registerer::text AS actor "
        "FROM events WHERE entity_type='AUTHORIZATION_GROUP' AND identifiers="
        + literal(code)
        + " ORDER BY id",
    )


def projection(public, native):
    if native == {"exists": False}:
        return {"exists": False}
    return {key: public.get(key) for key in native}


def snapshot(fixture):
    result = {}
    for table in (
        "persons",
        "authorization_groups",
        "authorization_group_persons",
        "role_assignments",
        "events",
    ):
        result[table] = rows(
            fixture,
            "SELECT count(*) AS rows,md5(coalesce(string_agg(to_jsonb(t)::text,E'\\n' "
            "ORDER BY to_jsonb(t)::text),'')) AS digest FROM " + table + " t",
        )[0]
    return result


def finish(fixture, report):
    """After physical handback, Java reads and edits a group created through the SDK."""
    followup = report["native_followup_edit"]
    reference = fixture.reference
    token = reference.login()
    try:
        identity = dto("authorizationgroup.id.AuthorizationGroupPermId", permId=followup["code"])

        def get():
            result = reference.rpc(
                "getAuthorizationGroups",
                request_identities(
                    [
                        token,
                        [identity],
                        dto("authorizationgroup.fetchoptions.AuthorizationGroupFetchOptions"),
                    ]
                ),
            )
            assert len(result) == 1
            value = next(iter(result.values()))
            return {"code": value["code"], "description": value.get("description")}

        before = get()
        assert before == followup["expected_before"]
        description = "Java native follow-up after SDK administration"
        reference.rpc(
            "updateAuthorizationGroups",
            request_identities(
                [
                    token,
                    [
                        dto(
                            "authorizationgroup.update.AuthorizationGroupUpdate",
                            groupId=identity,
                            description=dto(
                                "common.update.FieldUpdateValue", isModified=True, value=description
                            ),
                        )
                    ],
                ]
            ),
        )
        after = get()
        assert after == {"code": followup["code"], "description": description}
        assert group(fixture, followup["code"])["description"] == description
        followup.update(passed=True, native_before=before, native_after=after, origin="native-api")
    finally:
        reference.rpc("logout", [token])
