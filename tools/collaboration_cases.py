"""Native record collaboration through the real public service and dispatcher."""

from functools import partial

from collaboration_browser_edits import reconciliation, retry
from collaboration_browser_history import run as browser_history
from collaboration_browser_lifecycle import run as browser_lifecycle
from collaboration_browser_revocation import run as browser_revocation
from collaboration_edits import revoked, stale
from collaboration_lifecycle import lifecycle
from collaboration_recovery import CASES as RECOVERY_CASES
from collaboration_recovery import record_crash
from collaboration_replay import run as replay
from collaboration_replicas import run as replicas
from files_crash import run as file_crash
from files_data import specimen
from forms_fixture import mutation
from governance_http import segment


def smoke(fixture, client, data):
    record = mutation(fixture, client, "POST", "/entities/objects", specimen(data))["result"][
        "value"
    ]
    receipt = mutation(
        fixture,
        client,
        "PATCH",
        "/entities/objects/" + segment(record["id"]),
        {"properties": {"FORMS_SCORE": {"kind": "integer", "value": "9007199254740995"}}},
        record["revision"],
    )
    current = client.get("/entities/objects/" + segment(record["id"]))
    assert current == receipt["result"]["value"]
    assert current["properties"]["FORMS_SCORE"]["value"] == "9007199254740995"
    history = client.get("/entities/objects/" + segment(record["id"]) + "/history?limit=25")
    assert history["items"]
    return {
        "scope": "public-native-service-smoke",
        "record": current,
        "history": history,
        "operation_id": receipt["id"],
        "operation_state": receipt["state"],
    }


FILE_POINTS = (
    "after_staging_fsync",
    "before_prepare",
    "after_first_prepare",
    "after_all_prepares",
    "after_decision",
    "after_main_commit",
    "after_pathinfo_commit",
    "after_storage_before_image",
    "after_storage_after_image",
    "after_publication",
    "response_lost",
)


def file_case(fixture, client, data, *, point=None, readers=False):
    data = dict(
        data,
        owner=mutation(fixture, client, "POST", "/entities/objects", specimen(data))["result"][
            "value"
        ],
    )
    return file_crash(fixture, client, 65_543, data=data, point=point, partial=readers)


CASES = {
    "collaboration-stale-edits": stale,
    "collaboration-lock-revocation": revoked,
    "collaboration-lifecycle": lifecycle,
    "ui-collaboration-reconciliation": reconciliation,
    "ui-collaboration-retry": retry,
    "ui-collaboration-history": browser_history,
    "ui-collaboration-lifecycle": browser_lifecycle,
    "ui-collaboration-revocation": browser_revocation,
    "collaboration-service-smoke": smoke,
    **RECOVERY_CASES,
    "recovery-idempotency-replicas-and-pruning": replay,
    "recovery-four-replicas": replicas,
    "collaboration-lost-response": replay,
    "recovery-stale-live-owner": partial(record_crash, point="after_decision", live=True),
    **{
        "recovery-" + p: partial(record_crash, point="after_decision", obstruction=p)
        for p in ("storage-fence-denied", "participant-inaccessible")
    },
    **{"recovery-file-" + p.replace("_", "-"): partial(file_case, point=p) for p in FILE_POINTS},
    "recovery-partial-publication-readers": partial(file_case, readers=True),
}
