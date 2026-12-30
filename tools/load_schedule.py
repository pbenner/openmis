"""Deterministic weighted arrivals, independent of service completion speed."""

import math
import random
from dataclasses import dataclass

from load_measurements import KINDS


@dataclass(frozen=True)
class Arrival:
    index: int
    session: int
    kind: str
    scheduled_ns: int


class Schedule:
    def __init__(self, *, sessions, rate, duration_seconds, mix, seed):
        if (
            type(sessions) is not int
            or not 1 <= sessions <= 4096
            or (rate is not None and (type(rate) is not int or not 1 <= rate <= 100_000))
            or type(duration_seconds) is not int
            or not 1 <= duration_seconds <= 86_400
            or set(mix) != KINDS
            or any(type(value) is not int or value <= 0 for value in mix.values())
            or sum(mix.values()) != 100
            or type(seed) is not int
        ):
            raise ValueError("Invalid explicit load schedule")
        divisor = math.gcd(*mix.values())
        self.cycle = [
            kind for kind, weight in sorted(mix.items()) for _ in range(weight // divisor)
        ]
        random.Random(seed).shuffle(self.cycle)
        self.sessions, self.rate, self.duration_seconds = sessions, rate, duration_seconds

    def kind(self, index):
        # A 500-session round is a whole number of traffic cycles. Rotate each
        # round so individual users exercise all operations rather than being
        # permanently assigned a single kind by index modulo the session count.
        offset = index // self.sessions if self.sessions % len(self.cycle) == 0 else 0
        return self.cycle[(index + offset) % len(self.cycle)]

    def arrivals(self, *, start_ns):
        if self.rate is None:
            raise ValueError("Closed-loop baseline schedules have no fixed arrival rate")
        for index in range(self.rate * self.duration_seconds):
            yield Arrival(
                index,
                index % self.sessions,
                self.kind(index),
                start_ns + index * 1_000_000_000 // self.rate,
            )
