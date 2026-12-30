"""Bounded millisecond histograms; errors remain in every latency denominator."""

import math
from collections import Counter

KINDS = {"browse_detail", "typed_search", "mutation", "operation_file_metadata"}


def milliseconds(nanoseconds):
    return (nanoseconds + 999_999) // 1_000_000


class Measurements:
    def __init__(self, targets, required_percent):
        if (
            not targets
            or set(targets) - KINDS
            or any(type(value) is not int or value <= 0 for value in targets.values())
            or type(required_percent) is not int
            or not 1 <= required_percent <= 100
        ):
            raise ValueError("Invalid load latency targets")
        self.targets = dict(targets)
        self.required_percent = required_percent
        self.rows = {}

    def observe(self, kind, elapsed_ns, succeeded, *, retries=0, scheduled_delay_ns=0):
        if (
            kind not in KINDS
            or type(elapsed_ns) is not int
            or not 0 <= elapsed_ns <= 86_400_000_000_000
            or type(succeeded) is not bool
            or type(retries) is not int
            or retries < 0
            or type(scheduled_delay_ns) is not int
            or not 0 <= scheduled_delay_ns <= elapsed_ns
        ):
            raise ValueError("Invalid load observation")
        row = self.rows.setdefault(
            kind,
            {
                "histogram": Counter(),
                "count": 0,
                "successes": 0,
                "within": 0,
                "retries": 0,
                "delay": 0,
            },
        )
        row["histogram"][milliseconds(elapsed_ns)] += 1
        row["count"] += 1
        row["successes"] += int(succeeded)
        row["retries"] += retries
        row["delay"] = max(row["delay"], milliseconds(scheduled_delay_ns))
        if kind in self.targets and succeeded and elapsed_ns <= self.targets[kind] * 1_000_000:
            row["within"] += 1

    def summary(self):
        result = {}
        for kind, row in self.rows.items():
            cumulative, percentiles = 0, {}
            for upper_ms, count in sorted(row["histogram"].items()):
                cumulative += count
                for percent in (50, 95, 99):
                    if cumulative >= math.ceil(row["count"] * percent / 100):
                        percentiles.setdefault(f"p{percent}_ms", upper_ms)
            result[kind] = {
                "count": row["count"],
                "successes": row["successes"],
                "errors": row["count"] - row["successes"],
                "retries": row["retries"],
                "max_ms": max(row["histogram"]),
                "scheduler_delay_max_ms": row["delay"],
                **percentiles,
            }
            if kind in self.targets:
                result[kind].update(
                    target_ms=self.targets[kind],
                    successful_within_target_percent=row["within"] * 100 / row["count"],
                    target_passed=row["within"] * 100 >= self.required_percent * row["count"],
                )
        return {
            "interactions": result,
            "latency_targets_passed": all(
                result.get(kind, {}).get("target_passed") is True for kind in self.targets
            ),
            "histogram_resolution_ms": 1,
            "percentiles_include_failed_interactions": True,
            "latency_includes_scheduling_delay": True,
        }
