"""Observe AFS writes after explicit native owner lifecycle updates."""

import json
import secrets
from shlex import quote

from native_file_catalog import observe, observe_owner
from native_oracle import decode_chunk, dto, encode_chunk, ensure, type_id


def attribution(oracle, namespace):
    user = namespace.lower() + "_writer"
    # Register a new synthetic authentication account before its native person.
    # Credentials remain in the fixture's private directory, never in the report.
    password = secrets.token_urlsafe(32)
    oracle.fixture.secret_values.append(password)
    oracle.fixture.write_private(user + "-password", password)
    executable = oracle.fixture.mount + "/installed/servers/openBIS-server/jetty/bin/passwd.sh"
    private = oracle.fixture.mount + "/private/" + user + "-password"
    oracle.fixture.execute(
        "as",
        [
            "/bin/bash",
            "-c",
            f"IFS= read -r openmis_fixture_password < {quote(private)}; "
            f'exec {quote(executable)} add {quote(user)} -p "$openmis_fixture_password" -e writer@example.invalid',
        ],
    )
    oracle.create("createPersons", [dto("person.create.PersonCreation", userId=user)])
    oracle.create(
        "createRoleAssignments",
        [
            dto(
                "roleassignment.create.RoleAssignmentCreation",
                userId=dto("person.id.PersonPermId", permId=user),
                role="USER",
                spaceId=dto("space.id.SpacePermId", permId=namespace),
            )
        ],
    )
    owner = oracle.create(
        "createSamples",
        [
            dto(
                "sample.create.SampleCreation",
                code="ATTRIBUTION",
                typeId=type_id(namespace),
                spaceId=dto("space.id.SpacePermId", permId=namespace),
            )
        ],
    )[0]["permId"]
    before = observe_owner(oracle.fixture, owner)
    previous = oracle.token
    password = (oracle.fixture.root / "private/fixture_admin-password").read_text()
    oracle.fixture.secret_values.append(password)
    token = oracle.request("loginAs", ["fixture_admin", password, user])
    ensure(isinstance(token, str) and token, "Native fixture impersonation failed")
    oracle.fixture.secret_values.append(token)
    oracle.token = token
    try:
        oracle.afs("write", {}, encode_chunk(owner, "/file", 0, 4, b"user"))
        return {
            "owner": owner,
            "actor_name": user,
            "before": before,
            "after": observe_owner(oracle.fixture, owner),
            "catalog": observe(oracle.fixture, owner),
        }
    finally:
        oracle.request("logout", [oracle.token])
        oracle.token = previous


def verify(report):
    owners = report["owner_rows"]
    ensure(set(owners) == {"before_files", *report["stages"]}, "Missing native owner observation")
    before, created = owners["before_files"][0], owners["created"][0]
    changed = {key for key, value in created.items() if before.get(key) != value}
    ensure(changed == {"modification_timestamp"}, "Unexpected initial AFS owner effects")
    ensure(
        all(rows == [created] for stage, rows in owners.items() if stage != "before_files"),
        "Later native file operations changed the owner record",
    )
    ensure(
        set(report["owner_access"]) == {"immutable", "frozen", "frozen_immutable"},
        "Missing native owner restriction case",
    )
    for label, case in report["owner_access"].items():
        row = case["row"][0]
        ensure(row["immutable_data_timestamp"] is not None, "Missing native immutable-data flag")
        ensure(row["frozen"] == (label != "immutable"), "Unexpected native frozen flag")
        # Native getRights still grants UPDATE to this administrator; the AFS
        # immutable-data restriction is an additional current-state check.
        ensure("UPDATE" in case["rights"][case["owner"]]["rights"], "Unexpected native role rights")
        fresh = case["fresh_session"]
        ensure(fresh["write_status"] == 400, "Fresh native session retained a stale write grant")
        ensure(
            json.loads(fresh["write_response"])["error"][1]["exceptionCode"] == 40001,
            "Native restriction failed for a different reason",
        )
        ensure(fresh["bytes_hex"] == case["bytes_hex"], "Denied native write changed bytes")
        ensure(
            case["bytes_hex"] == (b"edit" if case["write_status"] == 200 else b"base").hex(),
            "Unexpected initial native write outcome",
        )


def verify_attribution(report):
    case = report["initial_attribution"]
    before, after = case["before"][0], case["after"][0]
    data = case["catalog"]["dataset"][0]
    history = case["catalog"]["relationship_history"][0]
    actor = data["pers_id_registerer"]
    ensure(actor != before["pers_id_modifier"], "Attribution probe needs a different writer")
    ensure(
        after["pers_id_modifier"] == data["pers_id_modifier"] == history["pers_id_author"] == actor,
        "Native initial AFS registration lost writer attribution",
    )
    changed = {key for key, value in after.items() if before.get(key) != value}
    ensure(
        changed == {"pers_id_modifier", "tsvector_document", "modification_timestamp"},
        "Unexpected attributed AFS owner effects",
    )
    ensure(
        data["code"] == case["owner"] == after["perm_id"]
        and data["samp_id"] == after["id"]
        and history["main_data_id"] == data["id"]
        and history["relation_type"] == "OWNED",
        "Attributed AFS registration changed ownership",
    )


def run(oracle, namespace):
    result = {}
    for label, flags in (
        ("immutable", {"immutableData": True}),
        ("frozen", {"freeze": True}),
        ("frozen_immutable", {"freeze": True, "immutableData": True}),
    ):
        identity = oracle.create(
            "createSamples",
            [
                dto(
                    "sample.create.SampleCreation",
                    code=label.upper(),
                    typeId=type_id(namespace),
                    spaceId=dto("space.id.SpacePermId", permId=namespace),
                )
            ],
        )[0]
        owner = identity["permId"]
        oracle.afs("write", {}, encode_chunk(owner, "/file", 0, 4, b"base"))
        oracle.create(
            "updateSamples", [dto("sample.update.SampleUpdate", sampleId=identity, **flags)]
        )
        status, response = oracle.afs(
            "write",
            {},
            encode_chunk(owner, "/file", 0, 4, b"edit"),
            expected_status=(200, 400, 403, 500),
        )
        _, body = oracle.afs("read", {}, encode_chunk(owner, "/file", 0, 4, b""))
        data = decode_chunk(body)["data"]
        ensure(data == (b"edit" if status == 200 else b"base"), "AFS denial changed file bytes")
        result[label] = {
            "owner": owner,
            "flags": flags,
            "row": observe_owner(oracle.fixture, owner),
            "rights": oracle.request(
                "getRights",
                [oracle.token, [identity], dto("rights.fetchoptions.RightsFetchOptions")],
            ),
            "write_status": status,
            "write_response": response.decode(),
            "bytes_hex": data.hex(),
        }
        # AFS caches rights by session and owner. Use a new native session to
        # distinguish a stale grant from the current immutable-data restriction.
        previous = oracle.token
        oracle.token = oracle.fixture.login()
        try:
            status, response = oracle.afs(
                "write",
                {},
                encode_chunk(owner, "/file", 0, 4, b"late"),
                expected_status=(200, 400, 403, 500),
            )
            _, body = oracle.afs("read", {}, encode_chunk(owner, "/file", 0, 4, b""))
            final = decode_chunk(body)["data"]
            ensure(
                final == (b"late" if status == 200 else data), "Fresh-session denial changed bytes"
            )
            result[label]["fresh_session"] = {
                "write_status": status,
                "write_response": response.decode(),
                "bytes_hex": final.hex(),
            }
        finally:
            oracle.request("logout", [oracle.token])
            oracle.token = previous
    return result
