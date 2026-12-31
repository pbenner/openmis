"""Release-gate observations; declarations alone cannot fill absent measurement fields."""

import math


def require(value, message):
    if not value:
        raise ValueError(message)


def exact_checks(rows, expected):
    require(isinstance(rows, list), "An explicit case inventory is required")
    ids = [row.get("id") for row in rows]
    require(len(ids) == len(set(ids)) and set(ids) == expected, "Case inventory differs")
    require(all(row.get("state") == "passed" for row in rows), "A required case did not pass")


def seconds(value):
    require(type(value) in (int, float) and math.isfinite(value) and value >= 0, "Invalid timing")
    return value


def timed(row):
    start, end = row.get("started_monotonic_ns"), row.get("finished_monotonic_ns")
    require(type(start) is int and type(end) is int and 0 <= start <= end, "Missing observed times")
    value = seconds(row.get("elapsed_seconds"))
    observed = (end - start) / 1e9
    require(abs(value - observed) <= 0.05, "Observed timing differs")
    # Allow rounding in the displayed duration only. Score the measured interval.
    return observed


def sha(value):
    require(
        isinstance(value, str) and len(value) == 64 and all(c in "0123456789abcdef" for c in value),
        "Invalid digest",
    )
    return value


def usability(value):
    people, stewards = value.get("participants"), value.get("stewards")
    require(isinstance(people, list) and len(people) == 10, "Ten observed researchers are required")
    require(isinstance(stewards, list) and len(stewards) >= 1, "An observed steward is required")
    codes, builds, seeds = set(), set(), set()
    create = find = ease = newcomers = 0
    for row in people + stewards:
        require(
            row.get("format") == "openmis.usability-observation/1"
            and row.get("state") == "observed",
            "Unrun or synthetic observations cannot qualify people",
        )
        code = row.get("participant_code")
        require(
            isinstance(code, str) and bool(code) and code not in codes,
            "Distinct anonymized participant codes required",
        )
        codes.add(code)
        require(
            all(
                row.get(k) is True
                for k in (
                    "consent_recorded_separately",
                    "observer_verified",
                    "independent_scoring_reviewed",
                )
            ),
            "Missing human observation review",
        )
        builds.add(sha(row.get("build_manifest_sha256")))
        seeds.add(sha(row.get("seed_manifest_sha256")))
        require(
            row.get("evaluation_id") == value.get("evaluation_id")
            and bool(value.get("evaluation_id")),
            "Evaluation identities differ",
        )
    for row in people:
        require(
            row.get("role") == "researcher" and type(row.get("new_to_openmis")) is bool,
            "Researcher cohort not established",
        )
        require(row.get("introduction_seconds") == 600, "Common ten-minute introduction required")
        newcomers += row["new_to_openmis"]
        a, b = row["researcher_create_and_link"], row["researcher_find_and_open"]
        create += (
            timed(a) <= 300
            and a.get("facilitator_assistance") is False
            and a.get("state") == "passed"
            and a.get("valid_record_verified") is True
            and a.get("correct_relation_verified") is True
            and bool(a.get("terminal_receipt_ids"))
            and bool(a.get("record_id"))
            and bool(a.get("relation_id"))
        )
        find += (
            timed(b) <= 60
            and b.get("facilitator_assistance") is False
            and b.get("state") == "passed"
            and b.get("correct_dataset_visibly_open") is True
            and bool(b.get("dataset_id"))
            and bool(b.get("record_id"))
        )
        rating = row.get("ease_rating_1_to_5")
        require(type(rating) is int and 1 <= rating <= 5, "Missing researcher ease rating")
        ease += rating >= 4
    require(
        newcomers >= 8 and create >= 9 and find >= 9 and ease >= 8,
        "Researcher usability targets failed",
    )
    require(len(builds) == len(seeds) == 1, "Human sessions did not use one frozen build and seed")
    for row in stewards:
        s = row["steward"]
        require(
            row.get("role") == "steward" and s.get("state") == "passed",
            "Steward session did not pass",
        )
        require(
            seconds(s.get("publication_elapsed_seconds")) <= 900
            and s.get("code_written") is False
            and s.get("workflow_and_bam_bindings_verified") is True,
            "Steward composition target failed",
        )
        require(
            bool(s.get("process_revision")) and bool(s.get("proposal_revision")),
            "Steward durable identities missing",
        )
        seconds(s.get("proposal_elapsed_seconds"))
        sha(s.get("review_package_sha256"))
        require(
            sha(s.get("active_model_before_sha256")) == sha(s.get("active_model_after_sha256")),
            "Proposal changed active metadata",
        )
    return {
        "researchers": 10,
        "newcomers": newcomers,
        "create_and_link": create,
        "find_and_open": find,
        "ease_at_least_four": ease,
        "stewards": len(stewards),
    }


def performance(value):
    require(
        value.get("format") == "openmis.performance-acceptance/1"
        and value.get("state") == "passed",
        "A full measured performance gate is required",
    )
    environment = value.get("reference_environment", {})
    require(environment.get("verified") is True, "Reference deployment is not verified")
    expected = {
        "api_vcpu_each": 4,
        "api_memory_gib_each": 8,
        "postgres_vcpu": 16,
        "postgres_memory_gib": 64,
        "postgres_storage": "nvme",
        "workers": 2,
        "worker_total_vcpu": 8,
        "worker_total_memory_gib": 16,
        "lan_bits_per_second": 1_000_000_000,
    }
    require(
        all(environment.get(k) == v for k, v in expected.items()),
        "Reference hardware/network differs",
    )
    require(
        bool(environment.get("observations")) and bool(environment.get("storage_latency")),
        "Measured environment observations missing",
    )
    require(
        bool(value.get("coordinator_costs")) and bool(value.get("authorization_costs")),
        "Coordinator/authorization costs missing",
    )
    cases = value.get("cases", {})
    require(
        set(cases)
        == {"baseline-warm", "baseline-cold", "scaled-warm", "scaled-cold", "scaled-loss"},
        "Full separate cold/warm/loss cases required",
    )
    transfer = value.get("transfer", {})
    require(
        transfer.get("state") == "passed" and transfer.get("bytes") == 10 * 1024**3,
        "A measured 10 GiB transfer is required",
    )
    for field in (
        "interrupted",
        "resumed",
        "cancelled",
        "concurrent_other_user_interactions",
        "java_readback_verified",
    ):
        require(transfer.get(field) is True, "Transfer scenario evidence missing")
    for field in ("upload_payload_upper_bound_bytes", "download_payload_upper_bound_bytes"):
        require(
            type(transfer.get(field)) is int and 0 < transfer[field] <= 16 * 1024**2,
            "Measured per-stream payload target failed",
        )
    require(
        transfer.get("upload_observations", 0) > 0 and transfer.get("download_observations", 0) > 0,
        "No measured payload allocations",
    )
    return {"cases": sorted(cases), "transfer_bytes": transfer["bytes"]}


def configuration(value):
    exact_checks(value.get("checks"), {f"Q{i:02}" for i in range(1, 9)})
    deployments = value.get("deployments")
    require(
        isinstance(deployments, list) and len(deployments) == 2,
        "Two actual isolated deployments are required",
    )
    first, second = deployments
    require(
        first.get("id") and first.get("id") != second.get("id"), "Deployment identities must differ"
    )
    require(
        first.get("endpoint") and first.get("endpoint") != second.get("endpoint"),
        "Deployment endpoints must differ",
    )
    require(
        first.get("roots") and first.get("roots") != second.get("roots"),
        "Deployment roots must differ",
    )
    require(
        first.get("artifacts") and first.get("artifacts") == second.get("artifacts"),
        "Deployments must use identical built artifacts",
    )
    for deployment in deployments:
        for field in (
            "read_only_application",
            "unrelated_working_directory",
            "spaces_and_non_ascii_paths",
            "native_stored_references_unchanged",
            "isolated",
        ):
            require(deployment.get(field) is True, "Required relocation observation missing")
    return {"cases": 8, "deployments": 2}
