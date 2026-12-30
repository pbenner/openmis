"""Actual live-worker and reversible failed-fence tests on public record edits."""

import json
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from copy import deepcopy
from pathlib import Path

from compatibility_handover import start_storage_probe
from native_fixture import write_json


class LiveOwner:
    def __init__(self, fixture, operation):
        self.fixture, self.operation = fixture, operation
        self.executor = ThreadPoolExecutor(max_workers=1)

    def start(self):
        f = self.fixture
        count = len(list(f.ipc.glob("dispatch-*.json")))
        self.checkpoint = f.ipc / f"crash-{count}.json"
        self.worker = self.executor.submit(
            f.dispatch, self.operation, "collaboration:live_after_decision"
        )
        deadline = time.monotonic() + 180
        while not self.checkpoint.is_file():
            if self.worker.done():
                self.worker.result()
                raise AssertionError("Live owner ended before the checkpoint")
            if time.monotonic() > deadline:
                raise AssertionError("Live owner checkpoint deadline exceeded")
            time.sleep(0.1)
        self.observed = json.loads(self.checkpoint.read_text())
        assert self.observed["operation_id"] == self.operation
        assert self.observed["termination"] == "awaiting_physical_fence"
        self.broker, self.epoch = f.broker, f.writer["epoch"]
        f.reference.engine(["exec", self.broker, "/bin/kill", "-STOP", str(self.observed["pid"])])
        return self.observed

    def expire_and_probe(self):
        f = self.fixture
        identity = "'" + self.operation.replace("'", "''") + "'"
        before = f.rows(
            "SELECT id,epoch,owner,attempt,state FROM openmis_control.job WHERE id=" + identity
        )
        assert len(before) == 1 and before[0]["owner"] is not None
        f.control(
            "UPDATE openmis_control.job SET lease_until=clock_timestamp()-interval '1 second' WHERE id="
            + identity
            + ";"
        )
        expired = f.rows(
            "SELECT lease_until<clock_timestamp() AS expired FROM openmis_control.job WHERE id="
            + identity
        )
        assert expired == [{"expired": True}]
        alive = f.reference.engine(
            ["exec", self.broker, "/bin/kill", "-0", str(self.observed["pid"])], check=False
        )
        assert alive.returncode == 0 and not self.worker.done()
        prepared = f.reference.rows(
            "postgres", "SELECT gid,owner,database FROM pg_prepared_xacts ORDER BY gid"
        )
        assert prepared and all(p["owner"] == f"fixture_openmis_{self.epoch}" for p in prepared)
        probe = f.probe("unfenced_recovery")
        after = f.rows(
            "SELECT id,epoch,owner,attempt,state FROM openmis_control.job WHERE id=" + identity
        )
        assert before == after
        assert f.rows("SELECT epoch FROM openmis_control.installation") == [{"epoch": self.epoch}]
        result = {
            "live_owner": {
                "pid": self.observed["pid"],
                "alive_after_lease_expiry": True,
                "lease_expiry_method": "SIGSTOP freezes heartbeat; fixture operator advances only this job's lease deadline",
                "prepared_before_fence": prepared,
                "job_before_unfenced_claim": before,
                "job_after_unfenced_claim": after,
                "unfenced_recovery": probe,
            }
        }
        write_json(f.root / "live-owner-before-fence.json", result)
        return result

    def finish(self):
        try:
            result = self.worker.result(timeout=30)
            assert result["worker_terminated"]
            assert (
                self.fixture.reference.engine(
                    ["container", "exists", self.broker], check=False
                ).returncode
                != 0
            )
        finally:
            self.executor.shutdown(wait=False)


def obstruct(f, client, operation, path, kind):
    assert kind in {"storage-fence-denied", "participant-inaccessible"}
    identity = "'" + operation.replace("'", "''") + "'"
    query = (
        "SELECT id,state,decision,owner_epoch FROM openmis_control.operation WHERE id=" + identity
    )
    retained = f.rows(query)[0]
    assert retained["decision"] == "commit" and retained["state"] != "completed"
    read_status, _ = client.request("GET", path)
    assert read_status == 503
    epoch = f.writer["epoch"]
    storage, _ = start_storage_probe(
        f.reference, epoch, Path(f.bindings["cycles"]["fencing_probe"])
    )
    before = f.preserve()
    original = deepcopy(f.writer["readonly_files"])
    state = Path(f.storage_settings["state_root"])
    mode = state.stat().st_mode & 0o777
    try:
        if kind == "storage-fence-denied":
            f.writer["readonly_files"].append(str(Path(f.settings["ui"]) / "index.html"))
        else:
            state.chmod(0)
        try:
            f.recover_fenced(operation, storage=storage)
        except subprocess.CalledProcessError as error:
            refusal = {"returncode": error.returncode}
        else:
            raise AssertionError("Obstructed fence unexpectedly transferred ownership")
    finally:
        f.writer["readonly_files"] = original
        state.chmod(mode)
    after = f.preserve()
    assert before == after
    installation = f.rows("SELECT epoch,active_family,mode FROM openmis_control.installation")[0]
    assert installation["epoch"] == epoch and installation["active_family"] == "openmis"
    current = f.rows(query)[0]
    assert all(current[k] == retained[k] for k in ("id", "decision", "owner_epoch"))
    assert current["state"] != "completed"
    proofs = f.rows(
        "SELECT new_epoch,verified_at FROM openmis_control.writer_fence WHERE old_epoch="
        + str(epoch)
    )
    assert all(p["new_epoch"] is None and p["verified_at"] is None for p in proofs)
    result = {
        "failed_fence": {
            "case": kind,
            "refusal": refusal,
            "installation": installation,
            "retained_operation": current,
            "proofs": proofs,
            "ownership_transferred": False,
            "native_before": before,
            "native_after": after,
            "affected_read_status": read_status,
        }
    }
    write_json(f.root / "failed-fence.json", result)
    return result, storage
