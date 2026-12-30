"""Validate complete load profiles and explicit private fixture inputs before execution."""

import hashlib
import json
from pathlib import Path
from urllib.parse import urlsplit

from native_fixture import digest


def read_json(path, *, private=False, max_bytes=1_048_576):
    path = Path(path)
    if not path.is_absolute() or path.is_symlink() or not path.is_file():
        raise ValueError("An absolute regular load input file is required")
    metadata = path.stat()
    if private and metadata.st_mode & 0o077:
        raise ValueError("Load credentials and settings require a private file")
    if not 0 < metadata.st_size <= max_bytes:
        raise ValueError("Load input exceeds its byte budget")

    def unique(pairs):
        result = {}
        for name, value in pairs:
            if name in result:
                raise ValueError("Duplicate load configuration field")
            result[name] = value
        return result

    def invalid(_value):
        raise ValueError("Non-finite load configuration number")

    return json.loads(path.read_text(), object_pairs_hook=unique, parse_constant=invalid)


def validate_plan(plan, profiles):
    if (
        profiles.get("format") != "openmis.load-profiles/1"
        or plan.get("profile") not in profiles["profiles"]
    ):
        raise ValueError("Unknown load profile")
    expected = dict(profiles["profiles"][plan["profile"]])
    expected.update(
        {key: value for key, value in profiles.items() if key not in {"format", "profiles"}}
    )
    cache = plan.get("cache_state")
    loss = plan.get("terminate_replica_at_measurement_second")
    if cache not in {"warm", "cold"} or (
        loss is not None
        and (plan["profile"] != "scaled" or loss != profiles["measurement_seconds"] // 2)
    ):
        raise ValueError("Invalid load profile cache or replica-loss selection")
    expected.update(
        format="openmis.load-plan/1",
        profile=plan["profile"],
        state="planned",
        measurement_performed=False,
        cache_state=cache,
        terminate_replica_at_measurement_second=loss,
        warmup_seconds=0 if cache == "cold" else profiles["warmup_seconds"],
    )
    # Equality alone treats booleans as integers; serialized comparison retains
    # JSON scalar types as well as all normative fields and their exact values.
    if json.dumps(plan, sort_keys=True) != json.dumps(expected, sort_keys=True):
        raise ValueError("Load execution must use the exact declared profile")


def inputs(settings_path, plan):
    settings = read_json(settings_path, private=True)
    required = {
        "format",
        "fixture_only",
        "python",
        "inventory",
        "sessions",
        "apis",
        "metrics",
        "seed",
        "report",
    }
    if (
        set(settings) != required
        or settings["format"] != "openmis.load-fixture/1"
        or settings["fixture_only"] is not True
    ):
        raise ValueError("Explicit complete isolated load-fixture settings are required")
    if type(settings["seed"]) is not int:
        raise ValueError("An explicit integer workload seed is required")
    paths = [Path(settings_path)]
    inventory_path = Path(settings["inventory"])
    inventory = read_json(inventory_path, max_bytes=256 * 1024 * 1024)
    paths.append(inventory_path)
    required_inventory = {
        "format",
        "kind",
        "type_code",
        "mutation_property",
        "mutation_kind",
        "ids",
        "search_queries",
        "file_owners",
        "seed_receipt",
        "seed_receipt_sha256",
    }
    if (
        set(inventory) - {"cold_cache_receipt", "cold_cache_receipt_sha256"} != required_inventory
        or inventory["format"] != "openmis.load-inventory/1"
        or inventory["kind"] != "objects"
    ):
        raise ValueError("A measured native object inventory is required")
    identifiers = inventory["ids"]
    if (
        not isinstance(identifiers, list)
        or len(identifiers) != plan["record_count"]
        or any(not isinstance(i, str) or not 1 <= len(i) <= 512 for i in identifiers)
        or len(set(identifiers)) != len(identifiers)
    ):
        raise ValueError("Load inventory must contain the profile's exact unique record population")
    identifier_set = set(identifiers)
    for key in ("type_code", "mutation_property"):
        if not isinstance(inventory[key], str) or not 1 <= len(inventory[key]) <= 128:
            raise ValueError("Explicit native load type and property codes are required")
    if inventory["mutation_kind"] not in {"text", "multiline_text"}:
        raise ValueError("Load mutation requires an explicit textual property kind")
    if (
        not isinstance(inventory["search_queries"], list)
        or not 1 <= len(inventory["search_queries"]) <= 64
        or any(not isinstance(q, dict) or not q.get("filter") for q in inventory["search_queries"])
    ):
        raise ValueError("Load searches must include explicit typed filters")
    if (
        not isinstance(inventory["file_owners"], list)
        or not 1 <= len(inventory["file_owners"]) <= 4096
        or any(
            not isinstance(owner, dict)
            or set(owner) != {"kind", "id"}
            or owner["kind"] != "objects"
            or owner["id"] not in identifier_set
            for owner in inventory["file_owners"]
        )
    ):
        raise ValueError("Explicit native file-metadata targets are required")
    receipt_path = Path(inventory["seed_receipt"])
    receipt = read_json(receipt_path, max_bytes=16 * 1024 * 1024)
    paths.append(receipt_path)
    if (
        digest(receipt_path) != inventory["seed_receipt_sha256"]
        or receipt.get("state") != "passed"
        or receipt.get("fixture_only") is not True
        or receipt.get("record_count") != plan["record_count"]
        or receipt.get("type_code") != inventory["type_code"]
        or receipt.get("mutation_property") != inventory["mutation_property"]
        or receipt.get("mutation_kind") != inventory["mutation_kind"]
        or receipt.get("nonempty_mutation_property_count") != plan["record_count"]
        or receipt.get("ids_sha256")
        != hashlib.sha256("\n".join(sorted(identifiers)).encode()).hexdigest()
        or type(receipt.get("history_high_watermark")) is not int
        or receipt["history_high_watermark"] < 0
    ):
        raise ValueError("Measured native seed evidence differs from the workload inventory")
    if plan["cache_state"] == "cold":
        cold_path = Path(inventory.get("cold_cache_receipt", ""))
        cold = read_json(cold_path)
        paths.append(cold_path)
        if (
            digest(cold_path) != inventory.get("cold_cache_receipt_sha256")
            or cold.get("state") != "prepared"
            or cold.get("scope") != "owned-fixture-only"
            or cold.get("seed_receipt_sha256") != inventory["seed_receipt_sha256"]
        ):
            raise ValueError("A separate explicit cold-cache preparation receipt is required")
    sessions_path = Path(settings["sessions"])
    sessions = read_json(sessions_path, private=True, max_bytes=16 * 1024 * 1024)
    paths.append(sessions_path)
    if (
        not isinstance(sessions, list)
        or len(sessions) != plan["sessions"]
        or any(
            not isinstance(s, dict)
            or set(s) != {"token", "id", "identity_id"}
            or any(not isinstance(v, str) or not 1 <= len(v) <= 8192 for v in s.values())
            for s in sessions
        )
    ):
        raise ValueError("Explicit issued sessions must match the workload population")
    if len({s["token"] for s in sessions}) != len(sessions) or len(
        {s["id"] for s in sessions}
    ) != len(sessions):
        raise ValueError("Load sessions must be independently issued")
    apis = []
    if not isinstance(settings["apis"], list) or len(settings["apis"]) != plan["api_replicas"]:
        raise ValueError("Load API bindings must match the profile")
    for api in settings["apis"]:
        if set(api) != {"ready", "process"} or api["process"].get("role") != "api":
            raise ValueError("Each load API requires an explicit process identity")
        path = Path(api["ready"])
        ready = read_json(path, private=True, max_bytes=16 * 1024 * 1024)
        paths.append(path)
        endpoint = urlsplit(ready["endpoint"])
        if (
            ready.get("fixture_only") is not True
            or ready["pid"] != api["process"]["pid"]
            or endpoint.scheme not in {"http", "https"}
            or endpoint.username
            or endpoint.password
            or endpoint.query
            or endpoint.fragment
            or endpoint.path not in {"", "/"}
        ):
            raise ValueError("Load API readiness and owned process identities do not match")
        apis.append(dict(api, ready=ready))
    if len({a["ready"]["endpoint"] for a in apis}) != len(apis) or len(
        {a["process"]["pid"] for a in apis}
    ) != len(apis):
        raise ValueError("Load replicas require distinct endpoints and processes")
    metrics_path = Path(settings["metrics"])
    metrics = read_json(metrics_path, private=True)
    validate_metrics(metrics, apis)
    paths.append(metrics_path)
    return {
        "settings": settings,
        "inventory": inventory,
        "sessions": sessions,
        "apis": apis,
        "metrics": metrics,
        "seed_receipt": receipt,
        "evidence": {str(path): digest(path) for path in paths},
    }


def validate_metrics(metrics, apis):
    fields = {
        "format",
        "fixture_only",
        "fixture_config",
        "control_manifest",
        "processes",
        "pools",
        "storage_paths",
        "sample_interval_seconds",
    }
    if (
        not isinstance(metrics, dict)
        or set(metrics) != fields
        or metrics["format"] != "openmis.load-metrics/1"
        or metrics["fixture_only"] is not True
    ):
        raise ValueError("Explicit complete native load measurement bindings are required")
    if (
        type(metrics["sample_interval_seconds"]) is not int
        or not 1 <= metrics["sample_interval_seconds"] <= 5
    ):
        raise ValueError("Load metric sampling must occur at least every five seconds")
    processes = metrics["processes"]
    if (
        not isinstance(processes, list)
        or not 3 <= len(processes) <= 16
        or any(
            not isinstance(p, dict) or p.get("role") not in {"database", "worker"}
            for p in processes
        )
        or sum(p["role"] == "worker" for p in processes) != 2
        or not any(p["role"] == "database" for p in processes)
    ):
        raise ValueError(
            "The two workers and database processes require explicit measurement identities"
        )
    all_processes = [*(a["process"] for a in apis), *processes]
    pids = [p["pid"] for p in all_processes]
    if any(type(pid) is not int or pid <= 1 for pid in pids) or len(set(pids)) != len(pids):
        raise ValueError("Each measured service requires a distinct process identity")
    pools = metrics["pools"]
    expected = {p["pid"] for p in all_processes if p["role"] != "database"}
    if (
        not isinstance(pools, list)
        or any(not isinstance(p, dict) or set(p) != {"pid", "reported_pid", "path"} for p in pools)
        or {p["pid"] for p in pools} != expected
        or len(pools) != len(expected)
    ):
        raise ValueError("Actual private pool measurements are required for every API and worker")
    if (
        not isinstance(metrics["storage_paths"], list)
        or not 1 <= len(metrics["storage_paths"]) <= 16
        or any(not Path(p).is_absolute() for p in metrics["storage_paths"])
    ):
        raise ValueError("Explicit absolute native storage roots are required")
    for key in ("fixture_config", "control_manifest"):
        read_json(metrics[key], private=True, max_bytes=16 * 1024 * 1024)
