"""Reload explicit retained fixture bindings without admitting another writer."""

from copy import deepcopy
from pathlib import Path

from compatibility_fixture import CycleFixture
from compatibility_scenarios import load
from files_cycles import FileCycles
from files_fixture import FilesFixture
from native_fixture import digest, load_config


def load_retained(settings_path, root, epoch, *, retired=False):
    if not settings_path.is_absolute() or not root.is_absolute() or epoch < 1:
        raise ValueError("Explicit absolute retained fixture bindings required")
    f = FilesFixture.__new__(FilesFixture)
    f.settings, f.root = load(settings_path), root
    f.bindings = load(Path(f.settings["native_bindings"]))
    f.reference = CycleFixture(load_config(Path(f.bindings["fixture_config"])))
    f.executable = Path(f.settings["executable"])
    f.writer = load(f.reference.root / "evidence" / f"generation-{epoch}-worker.json")
    if f.writer["epoch"] != epoch:
        raise ValueError("Retained writer epoch changed")
    f.worker_settings = load(Path(f.writer["settings"]))
    f.control_manifest = load(f.reference.root / "private" / f"generation-{epoch}-control.json")
    serve = sorted((root / "broker").glob("serve-*.json"), key=lambda p: int(p.stem.split("-")[-1]))
    if not serve:
        raise ValueError("Retained service configuration is missing")
    f.broker_core = load(serve[-1])["core"]
    f.core = deepcopy(f.broker_core)
    bindings = Path(f.writer["settings"]).parent
    f.core["control"]["url_file"] = str(bindings / "control-runtime-host.url")
    f.core["native_read"]["url_file"] = str(f.reference.root / "private/main-read.url")
    f.storage_settings = deepcopy(f.broker_core["files"])
    f.review_database = f.core["review_database"]
    f.writer["storage_workers"] = [load(root / f"storage-worker-{epoch}.json")]
    f.broker = f.writer["storage_workers"][0]["container_id"]
    f.server = f.process = f.ready = None
    f.service_number = 1 + max(
        int(p.stem.split("-")[-1]) for p in root.glob("broker*/serve-*.json")
    )
    c = FileCycles.__new__(FileCycles)
    c.reference, c.executable, c.evidence = f.reference, f.executable, root
    c.settings = f.bindings["cycles"]
    c.profile, c.observation = Path(f.settings["profile"]), Path(f.settings["inspection"])
    c.epoch, c.transitions = epoch, []
    c.shared_control_manifest = f.reference.root / "private" / f"generation-{epoch}-control.json"
    c.control_bindings, c.storage_roots = bindings, deepcopy(f.storage_settings)
    f.cycles = c
    if retired:
        fences = [load(p) for p in root.glob("crash-fence-*.json") if "settings" not in p.name]
        if not any(
            p.get("status") == "fenced" and p.get("recovery_epoch") == epoch + 1 for p in fences
        ):
            raise ValueError(
                "Verified physical retirement is required before changing recovery code"
            )
        installation = f.rows("SELECT epoch,active_family,mode FROM openmis_control.installation")
        if installation != [{"epoch": epoch + 1, "active_family": "openmis", "mode": "blocked"}]:
            raise ValueError("Retained recovery generation must still be blocked")
        active = f.reference.rows(
            "postgres",
            "SELECT rolname FROM pg_roles WHERE rolcanlogin AND rolname ~ '^fixture_(legacy|openmis)_[0-9]+$'",
        )
        if active:
            raise ValueError("No native writer may be admitted during retained recovery")
        c.epoch = epoch + 1
    elif digest(f.executable) != f.writer["executable_sha256"]:
        raise ValueError("Retained writer executable changed before physical retirement")
    return f
