"""Public reads after resolution, before admitting the next native writer."""

from contextlib import contextmanager
from copy import copy, deepcopy

from files_http import FileClient
from native_fixture import digest, write_json


@contextmanager
def service(fixture, epoch, retired_writer):
    installation = fixture.rows(
        "SELECT epoch,active_family,mode,admission_open FROM openmis_control.installation"
    )
    assert len(installation) == 1
    assert {k: installation[0][k] for k in ("epoch", "active_family", "mode")} == {
        "epoch": epoch,
        "active_family": "openmis",
        "mode": "blocked",
    }, installation
    active = fixture.reference.rows(
        "postgres",
        "SELECT rolname FROM pg_roles WHERE rolcanlogin "
        "AND rolname ~ '^fixture_(legacy|openmis)_[0-9]+$'",
    )
    assert not active, "Recovery readback must precede admission of any native writer"
    # This process runs only the public HTTP service, with native reader pools.
    # The retained generation's mutation credentials are already physically revoked.
    # Blocked admission prevents HTTP from admitting new business mutations.
    reader = copy(fixture)
    reader.writer = deepcopy(retired_writer)
    reader.writer["epoch"] = epoch
    # Recovery may use a newer verified executable after physical retirement.
    # The old generation's private inputs still bind the read-only databases.
    reader.writer["worker"] = str(fixture.executable)
    reader.writer["executable_sha256"] = digest(fixture.executable)
    reader.writer["readonly_files"] = sorted(
        {*reader.writer["readonly_files"], str(fixture.executable)}
    )
    reader.core = dict(fixture.core, epoch=epoch)
    reader.broker = None
    reader.process = None
    reader.service_number = fixture.service_number
    try:
        reader.start()
        client = FileClient(reader.ready)
        # A physical fence sets blocked mode independently of the graceful
        # handover admission flag. Exercise effective HTTP admission directly.
        before = fixture.rows("SELECT count(*) AS n FROM openmis_control.job")
        status, denied = client.request(
            "POST", "/entities/spaces", {"code": f"RECOVERY_DENIED_{epoch}"}
        )
        assert status == 503 and denied["status"] == 503, (status, denied)
        assert fixture.rows("SELECT count(*) AS n FROM openmis_control.job") == before
        write_json(
            fixture.root / "recovered-read-admission.json",
            {"installation": installation, "write_status": status, "queued_jobs_added": 0},
        )
        yield client
    finally:
        if "client" in locals():
            write_json(fixture.root / "recovered-read-http.json", client.observations)
        reader.stop()
        if reader.broker is not None:
            fixture.reference.engine(["stop", "--time", "5", reader.broker])
            fixture.reference.engine(["rm", reader.broker])
            assert (
                fixture.reference.engine(
                    ["container", "exists", reader.broker], check=False
                ).returncode
                != 0
            ), "Recovered-read service must retire before native admission"
        fixture.service_number = reader.service_number
