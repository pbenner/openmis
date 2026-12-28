"""Native authorization, live revocation, project settings and rejected effects."""

import json
import secrets
import uuid
from copy import deepcopy

from compatibility_cycles import Cycles, active_legacy
from compatibility_fixture import private, properties
from compatibility_generation import command, read_snapshot
from compatibility_reference import authorization_policy
from native_fixture import write_json
from native_oracle import NativeOracle, dto, type_id


def ident(kind, value):
    return dto(f"{kind}.id.{kind.capitalize()}PermId", permId=value)


def services(reference):
    # Native DSS registers fresh session credentials and service row IDs after
    # each start. Compare its durable configuration without returning secrets.
    stores = reference.rows(
        "openbis_prod",
        r"SELECT to_jsonb(d)-'session_token'-'data_source_definitions'-'modification_timestamp' AS registration, regexp_replace(data_source_definitions,'(username|password)=[^\t\n]*','\1=[REDACTED]','g') AS sources FROM data_stores d ORDER BY code",
    )
    registered = reference.rows(
        "openbis_prod",
        "SELECT s.key,s.kind,s.label,s.reporting_plugin_type,d.code AS store FROM data_store_services s JOIN data_stores d ON d.id=s.data_store_id ORDER BY d.code,s.key",
    )
    types = reference.rows(
        "openbis_prod",
        "SELECT d.code AS store,s.key,t.code AS type FROM data_store_service_data_set_types a JOIN data_store_services s ON s.id=a.data_store_service_id JOIN data_stores d ON d.id=s.data_store_id JOIN data_set_types t ON t.id=a.data_set_type_id ORDER BY d.code,s.key,t.code",
    )
    return {"stores": stores, "services": registered, "types": types}


def run(
    reference,
    settings,
    executable,
    profile,
    observation,
    evidence,
    read_settings,
    execute,
    preserve,
):
    oracle = NativeOracle(reference, {"namespace": "OM_FIXTURE"}, client_directory="client")
    admin = reference.login()
    people = {}
    prefix = uuid.uuid4().hex[:12]
    records = {
        row["code"]: row["perm_id"]
        for row in reference.rows(
            "openbis_prod",
            "SELECT code,perm_id FROM samples_all WHERE code IN ('OM1','OUTSIDE','RESTORABLE','SHARED')",
        )
    }
    if not {"OM1", "OUTSIDE", "RESTORABLE", "SHARED"} <= records.keys():
        raise ValueError("The native authorization seed is incomplete")
    project = reference.rows(
        "openbis_prod",
        "SELECT p.perm_id FROM projects p JOIN spaces s ON s.id=p.space_id WHERE s.code='OM_FIXTURE' AND p.code='PROJECT'",
    )[0]["perm_id"]

    def create_actor(label, *, project_only=False):
        user = f"fixture_auth_{label}_{prefix}"
        password = secrets.token_urlsafe(32)
        reference.secret_values.append(password)
        path = reference.root / "client" / (user + "-password")
        private(path, password + "\n")
        reference.execute(
            "as",
            [
                "/bin/bash",
                "-c",
                'exec "$1/installed/servers/openBIS-server/jetty/bin/passwd.sh" add "$2" -p "$(cat "$1/client/$2-password")" -e fixture@example.invalid',
                "authorization-fixture",
                reference.mount,
                user,
            ],
        )
        oracle.request("createPersons", [admin, [dto("person.create.PersonCreation", userId=user)]])
        group = oracle.request(
            "createAuthorizationGroups",
            [
                admin,
                [
                    dto(
                        "authorizationgroup.create.AuthorizationGroupCreation",
                        code=f"OM_AUTH_{label}_{prefix}".upper(),
                        userIds=[ident("person", user)],
                    )
                ],
            ],
        )[0]
        scope = (
            {"projectId": ident("project", project)}
            if project_only
            else {"spaceId": ident("space", "OM_FIXTURE")}
        )
        oracle.request(
            "createRoleAssignments",
            [
                admin,
                [
                    dto(
                        "roleassignment.create.RoleAssignmentCreation",
                        authorizationGroupId=group,
                        role="OBSERVER",
                        **scope,
                    )
                ],
            ],
        )
        token = oracle.request("login", [user, password])
        reference.secret_values.append(token)
        people[label] = {"user": user, "password": password, "token": token, "group": group}

    for label in ("observer", "project", "revoked", "disabled"):
        create_actor(label, project_only=label == "project")
    before = preserve()
    service_before = services(reference)
    write_json(evidence / "preservation-before.json", before)
    write_json(evidence / "service-registration-before.json", service_before)
    results = {}

    def rust(label, user, identity, *, definition=False, definition_read=False):
        config = deepcopy(read_settings)
        config.update(
            actor=user,
            access={
                "kind": "Datasets" if definition or definition_read else "Objects",
                "id": identity,
                "definition_write": definition,
                "definition_read": definition_read,
            },
            project_level_authorization=authorization_policy(reference)[
                "project_level_authorization"
            ],
        )
        return execute(config, evidence, label, "access")

    def read_case(label, user, token, identity):
        reply = oracle.request(
            "getSamples",
            [
                token,
                [ident("sample", identity)],
                dto(
                    "sample.fetchoptions.SampleFetchOptions",
                    properties=dto("property.fetchoptions.PropertyFetchOptions"),
                ),
            ],
            observe=True,
        )
        # A session invalidated by an explicit identity change is an expected
        # authorization rejection. Transport or unrelated API errors are not.
        if reply.get("error"):
            message = json.dumps(reply["error"]).lower()
            if not any(
                term in message
                for term in ("session", "authorization", "active", "permission", "access")
            ):
                raise ValueError("Native authorization probe failed for an unrelated reason")
        allowed = bool(reply.get("result"))
        actual = rust(label, user, identity)
        row = {
            "native_allowed": allowed,
            "openmis_allowed": actual["allowed"],
            "successful_history_entries_added": 0,
            "native_response": reply,
            "rust_response": actual,
            "operation": "read object",
            "actor": user,
            "record": identity,
        }
        write_json(evidence / (label + "-comparison.json"), row)
        if allowed != actual["allowed"]:
            raise ValueError(f"Native authorization differs: {label}")
        if label == "project-enabled" and allowed:
            native_properties = reply["result"][identity]["properties"]
            rust_properties = actual["record"]["properties"]
            if native_properties.keys() != rust_properties.keys() or any(
                code in rust_properties for code in ("OM_FIXTURE_SAMPLE", "OM_FIXTURE_MULTI_SAMPLE")
            ):
                raise ValueError("Project-scoped read leaked inaccessible reference properties")
        results[label] = row
        return allowed

    read_case("instance-admin", "fixture_admin", admin, records["OM1"])
    for label, record in (
        ("space-observer", "OM1"),
        ("outside-space", "OUTSIDE"),
        ("shared-record", "SHARED"),
    ):
        user = people["observer"]
        read_case(label, user["user"], user["token"], records[record])
    user = people["project"]
    read_case("project-enabled", user["user"], user["token"], records["OM1"])
    for label in ("revoked", "disabled"):
        user = people[label]
        if not read_case(label + "-before", user["user"], user["token"], records["OM1"]):
            raise ValueError("A revocation subject lacked initial access")
        if label == "revoked":
            oracle.request(
                "updateAuthorizationGroups",
                [
                    admin,
                    [
                        dto(
                            "authorizationgroup.update.AuthorizationGroupUpdate",
                            groupId=user["group"],
                            userIds=dto(
                                "common.update.IdListUpdateValue",
                                actions=[
                                    dto(
                                        "common.update.ListUpdateActionRemove",
                                        items=[ident("person", user["user"])],
                                    )
                                ],
                            ),
                        )
                    ],
                ],
            )
        else:
            oracle.request(
                "updatePersons",
                [
                    admin,
                    [
                        dto(
                            "person.update.PersonUpdate",
                            userId=ident("person", user["user"]),
                            active=dto(
                                "common.update.FieldUpdateValue", isModified=True, value=False
                            ),
                        )
                    ],
                ],
            )
        # Native V3 sessions cache their initial roles. Database compatibility is
        # checked against a fresh native login, matching OpenMIS's fresh lookup;
        # retain the old-session observation without adopting its stale grants.
        cached = oracle.request(
            "getSamples",
            [
                user["token"],
                [ident("sample", records["OM1"])],
                dto("sample.fetchoptions.SampleFetchOptions"),
            ],
            observe=True,
        )
        write_json(evidence / (label + "-old-session.json"), cached)
        oracle.request("logout", [user["token"]])
        fresh = oracle.request("login", [user["user"], user["password"]], observe=True)
        case = "group-revoked" if label == "revoked" else "identity-disabled"
        if fresh.get("accepted") and fresh.get("result"):
            user["token"] = fresh["result"]
            reference.secret_values.append(user["token"])
            read_case(case, user["user"], user["token"], records["OM1"])
        else:
            actual = rust(case, user["user"], records["OM1"])
            if actual["allowed"]:
                raise ValueError("An identity rejected by native login retained Rust access")
            results[case] = {
                "native_allowed": False,
                "openmis_allowed": False,
                "successful_history_entries_added": 0,
                "native_response": fresh,
                "rust_response": actual,
                "operation": "fresh principal authorization",
            }

    user = people["observer"]
    native_type = oracle.request(
        "getDataSetTypes",
        [
            user["token"],
            [type_id("FILES", "DATA_SET")],
            dto("dataset.fetchoptions.DataSetTypeFetchOptions"),
        ],
    )
    actual_type = rust("internal-type-read", user["user"], "FILES", definition_read=True)
    if not native_type or not actual_type["allowed"]:
        raise ValueError("Managed native type is not visible to an observer")
    results["internal-type-read"] = {
        "native_allowed": bool(native_type),
        "openmis_allowed": actual_type["allowed"],
        "successful_history_entries_added": 0,
        "native_response": native_type,
        "rust_response": actual_type,
        "operation": "read managed dataset type",
    }
    internal = oracle.request(
        "deleteDataSetTypes",
        [
            admin,
            [type_id("FILES", "DATA_SET")],
            dto(
                "dataset.delete.DataSetTypeDeletionOptions",
                reason="Native protected definition acceptance",
            ),
        ],
        expected_error=("internal", "managed"),
    )
    actual = rust("internal-type", "fixture_admin", "FILES", definition=True)
    if actual["allowed"] or not actual["internal"]:
        raise ValueError("Rust did not protect the native internal type")
    results["internal-type"] = {
        "native_allowed": False,
        "openmis_allowed": actual["allowed"],
        "successful_history_entries_added": 0,
        "native_response": internal,
        "rust_response": actual,
        "operation": "protected definition write policy",
        "scope": "Metadata command execution belongs to the later model implementation tasks.",
    }
    for label, actor, record in (
        ("frozen-record", None, "RESTORABLE"),
        ("denied-write", people["observer"], "OM1"),
    ):
        token = admin if actor is None else actor["token"]
        reply = oracle.request(
            "updateSamples",
            [
                token,
                [
                    dto(
                        "sample.update.SampleUpdate",
                        sampleId=ident("sample", records[record]),
                        properties={"OM_FIXTURE_VARCHAR": "denied acceptance change"},
                    )
                ],
            ],
            expected_error=("frozen", "freeze", "authorization", "permission", "role", "access"),
        )
        results[label] = {
            "native_allowed": False,
            "successful_history_entries_added": 0,
            "native_response": reply,
            "operation": "update object property",
        }

    config_path = reference.root / "installed/servers/openBIS-server/jetty/etc/service.properties"
    original_config = config_path.read_bytes()
    epoch = active_legacy(reference)

    def restart_as():
        reference.engine(["stop", "--time", "30", reference.prefix + "-as"])
        reference.engine(["rm", reference.prefix + "-as"])
        reference.launch_java("as", reference.prefix, epoch)
        reference.wait_ready("as")

    try:
        properties(config_path, {"authorization.project-level.enabled": "false"})
        restart_as()
        user = people["project"]
        token = oracle.request("login", [user["user"], user["password"]])
        reference.secret_values.append(token)
        read_case("project-disabled", user["user"], token, records["OM1"])
        oracle.request("logout", [token])
    finally:
        config_path.write_bytes(original_config)
        restart_as()

    cycles = Cycles(reference, settings, executable, profile, observation, evidence)
    writer = cycles.enter_rust()
    baseline = read_snapshot(reference, writer, evidence / "denied-before.json")
    for label, actor, record in (
        ("frozen-record", "fixture_admin", "RESTORABLE"),
        ("denied-write", people["observer"]["user"], "OM1"),
    ):
        identity = records[record]
        row = next(v for v in baseline["records"]["objects"] if v["id"] == identity)
        receipt = command(
            reference,
            writer,
            {
                "actor": actor,
                "idempotency_key": f"authorization-{prefix}-{label}",
                "operation": "update_entity",
                "target": f"record:objects:{len(identity.encode())}:{identity}",
                "payload": {
                    "properties": {
                        "OM_FIXTURE_VARCHAR": {"kind": "text", "value": "denied acceptance change"}
                    }
                },
                "if_match": row["revision"],
            },
            evidence / (label + "-receipt.json"),
        )
        if receipt["state"] != "rejected":
            raise ValueError(f"Expected a durable authorization rejection: {label}")
        results[label].update(openmis_allowed=False, rust_response=receipt)
    denied_after = read_snapshot(reference, writer, evidence / "denied-after.json")
    if baseline != denied_after:
        raise ValueError("A denied authorization command changed native research state")
    cycles.enter_legacy(writer)
    after = preserve()
    service_after = services(reference)
    write_json(evidence / "preservation-after.json", after)
    write_json(evidence / "service-registration-after.json", service_after)
    if service_before != service_after:
        raise ValueError("Native restart changed the durable datastore service configuration")
    # Explicit native authorization changes are retained separately; they are
    # not research edits. All other tables, audit intervals and files must match.
    authorization_tables = {
        "persons",
        "authorization_groups",
        "authorization_group_persons",
        "role_assignments",
    }
    auth_changes = {}
    service_changes = {}
    for label, state in (("before", before), ("after", after)):
        tables = state["research_content"]["openbis_prod"]
        auth_changes[label] = {
            name: tables.pop(name) for name in sorted(authorization_tables) if name in tables
        }
        service_changes[label] = {
            name: tables.pop(name)
            for name in ("data_stores", "data_store_services", "data_store_service_data_set_types")
        }
    if any(
        before[field] != after[field]
        for field in ("schema", "research_content", "history", "files")
    ):
        raise ValueError("Authorization checks changed research content, schema, files or history")
    write_json(evidence / "authorization.json", results)
    return {
        "authorization": results,
        "authorization_state_changes": auth_changes,
        "native_service_reregistration": service_changes,
        "service_configuration": {"before": service_before, "after": service_after},
        "before": before,
        "after": after,
        "adapter_revision": baseline["adapter_revision"],
        "generations": cycles.transitions,
        "controller_activation": False,
    }
