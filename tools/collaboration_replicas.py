"""Four real API processes retain receipts across API loss and a fenced writer loss."""

import uuid
from contextlib import contextmanager
from copy import deepcopy

from collaboration_fencing import LiveOwner
from collaboration_fixture import CollaborationFixture
from collaboration_recovery import history, literal, multiset
from files_data import specimen
from files_http import FileClient
from forms_fixture import mutation
from forms_readback import expected, read
from governance_fixture import GovernanceFixture
from governance_http import segment
from native_fixture import write_json


class ReplicaFixture(CollaborationFixture):
    """API readers have independent lifetimes from the fenced native writer container."""

    def start(self):
        if self.broker is None:
            self.start_broker()
        GovernanceFixture.start(self)

    def stop(self):
        GovernanceFixture.stop(self)

    @contextmanager
    def four_replicas(self):
        original = self.server, self.ready
        replicas = [original]
        try:
            for _ in range(3):
                self.server, self.ready = None, None
                self.start()
                replicas.append((self.server, self.ready))
            self.server, self.ready = original
            assert len({ready["endpoint"] for _, ready in replicas}) == 4
            assert len({server.pid for server, _ in replicas}) == 4
            assert all(server.pid == ready["pid"] for server, ready in replicas)
            yield replicas
        finally:
            for server, ready in replicas:
                self.server, self.ready = server, ready
                self.stop()
            self.server, self.ready = original


def run(fixture, client, data):
    assert isinstance(fixture, ReplicaFixture)
    with fixture.four_replicas() as replicas:
        clients = [client, *(FileClient(ready) for _, ready in replicas[1:])]
        for caller in clients:
            caller.session = client.session
        observations = [
            {"index": i, "pid": server.pid, "endpoint": ready["endpoint"]}
            for i, (server, ready) in enumerate(replicas)
        ]
        targets = []
        for index in range(8):
            caller = clients[index % 4]
            record = mutation(fixture, caller, "POST", "/entities/objects", specimen(data))[
                "result"
            ]["value"]
            targets.append(
                {
                    "record": record,
                    "path": "/entities/objects/" + segment(record["id"]),
                    "body": {
                        "properties": {
                            "FORMS_SCORE": {
                                "kind": "integer",
                                "value": str(9007199254741001 + index),
                            }
                        }
                    },
                    "key": str(uuid.uuid4()),
                    "admitted_by": index % 4,
                    "history_before": history(fixture, record["id"]),
                }
            )
        receipts = []
        for target in targets:
            status, receipt = clients[target["admitted_by"]].request(
                "PATCH", target["path"], target["body"], target["record"]["revision"], target["key"]
            )
            assert status == 202 and receipt["state"] == "queued", (status, receipt)
            target["operation_id"] = receipt["id"]
            receipts.append(
                {"operation_id": receipt["id"], "status": status, "api": target["admitted_by"]}
            )
        assert len({target["operation_id"] for target in targets}) == len(targets)
        replays = []

        def replay(target, api, phase, state):
            caller = clients[api]
            polled = caller.get("/operations/" + segment(target["operation_id"]))
            assert polled["id"] == target["operation_id"] and polled["state"] == state
            status, receipt = caller.request(
                "PATCH", target["path"], target["body"], target["record"]["revision"], target["key"]
            )
            assert (
                status == 202
                and receipt["id"] == target["operation_id"]
                and receipt["state"] == state
            )
            replays.append(
                {
                    "phase": phase,
                    "api": api,
                    "operation_id": receipt["id"],
                    "state": state,
                    "status": status,
                }
            )
            return polled

        for target in targets:
            replay(target, (target["admitted_by"] + 1) % 4, "pending_other_api", "queued")
        owner = replicas[0][0]
        owner.kill()
        assert owner.wait(timeout=10) == -9
        api_loss = {"api": 0, "pid": owner.pid, "returncode": owner.returncode, "signal": "SIGKILL"}
        for index, target in enumerate(targets[:-1]):
            result = fixture.dispatch(target["operation_id"])
            assert result["dispatch_status"] == "completed", result
            replay(target, 1 + index % 3, "after_api_loss", "completed")
        interrupted = targets[-1]
        live = LiveOwner(fixture, interrupted["operation_id"])
        checkpoint = live.start()
        live_observation = live.expire_and_probe()
        before_recovery = []
        for api in range(1, 4):
            status, _ = clients[api].request("GET", interrupted["path"])
            assert status == 503
            before_recovery.append({"api": api, "affected_record_status": status})
        write_json(
            fixture.root / "replicas-before-recovery.json",
            {
                "replicas": observations,
                "acknowledgements": receipts,
                "api_loss": api_loss,
                "worker_checkpoint": checkpoint,
                **live_observation,
                "reads": before_recovery,
            },
        )
        try:
            recovery = fixture.recover_fenced(interrupted["operation_id"], replay=True)
        finally:
            live.finish()
        assert recovery["business_resubmissions"] == 0 and not recovery["pending_operations"]
        settled = []
        for index, target in enumerate(targets):
            receipt = replay(target, 1 + index % 3, "after_writer_recovery", "completed")
            current = clients[1 + (index + 1) % 3].get(target["path"])
            wanted = deepcopy(target["record"])
            wanted["properties"].update(target["body"]["properties"])
            assert expected(current) == expected(wanted)
            assert expected(receipt["result"]["value"]) == expected(wanted)
            after_history = history(fixture, current["id"])
            additions = multiset(after_history) - multiset(target["history_before"])
            assert not multiset(target["history_before"]) - multiset(after_history)
            assert sum(additions.values()) == 1
            jobs = fixture.rows(
                "SELECT id,state FROM openmis_control.job WHERE idempotency_key="
                + literal(target["key"])
            )
            assert (
                len(jobs) == 1
                and jobs[0]["id"] == target["operation_id"]
                and jobs[0]["state"] == "completed"
            )
            status, _ = clients[1 + index % 3].request(
                "PATCH",
                target["path"],
                {"description": "Changed replay intent"},
                target["record"]["revision"],
                target["key"],
            )
            assert status == 409
            settled.append(
                {
                    "operation_id": target["operation_id"],
                    "record": expected(current),
                    "native_effect_count": sum(additions.values()),
                    "jobs": jobs,
                    "changed_intent_status": status,
                    "history": {"before": target["history_before"], "after": after_history},
                }
            )
        native = read(fixture.reference, [target["record"]["id"] for target in targets])
        for result in settled:
            actual = native[result["record"]["id"]]
            assert {key: actual[key] for key in result["record"]} == result["record"]
        assert all(server.poll() is None for server, _ in replicas[1:])
        for index, caller in enumerate(clients):
            write_json(fixture.root / f"replica-{index}-http.json", caller.observations)
        return {
            "scope": "four-api-public-native-record-failover",
            "replicas": observations,
            "acknowledgements": receipts,
            "api_loss": api_loss,
            "worker_checkpoint": checkpoint,
            **live_observation,
            "affected_reads_before_recovery": before_recovery,
            "recovery": recovery,
            "cross_instance_replays": replays,
            "settled": settled,
            "acknowledged_effects": len(targets),
            "lost_acknowledged_effects": len(targets) - len(settled),
            "duplicate_effects": sum(r["native_effect_count"] - 1 for r in settled),
            "surviving_api_count": 3,
            "native_readback": native,
            "limitations": [
                "API processes share a host; this is process-loss recovery, not a network-partition or host-loss qualification.",
                "The fixture uses production HTTP/coordinator/adapter services with controlled issued sessions and explicit operator fencing.",
                "This scenario measures record mutations; the separate file crash matrix qualifies file boundaries.",
            ],
        }
