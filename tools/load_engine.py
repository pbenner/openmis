"""Bounded asynchronous load execution; offered work is never hidden by backpressure."""

import asyncio
import time
from dataclasses import dataclass, field

from load_schedule import Arrival, Schedule


@dataclass
class Progress:
    retries: int = 0
    http_requests: int = 0
    operation_id: str | None = None
    http_errors: dict[str, int] = field(default_factory=dict)
    problem_codes: dict[str, int] = field(default_factory=dict)


async def run_window(
    schedule, perform, record, *, timeout_seconds=30, loss_at=None, terminate=None
):
    if not isinstance(schedule, Schedule) or not 0 < timeout_seconds <= 600:
        raise ValueError("An explicit bounded load schedule and request deadline are required")
    if loss_at is not None and (not 0 <= loss_at < schedule.duration_seconds or terminate is None):
        raise ValueError("Replica loss must be an explicit action inside the measurement window")
    started = time.monotonic_ns()
    deadline = started + schedule.duration_seconds * 1_000_000_000
    active = [None] * schedule.sessions
    pending, fatal, users = set(), [], set()
    offered = completed_within_window = 0
    loss = None

    def emit(arrival, began, progress, result):
        nonlocal completed_within_window
        finished = time.monotonic_ns()
        if result["succeeded"] and finished <= deadline:
            completed_within_window += 1
        record(
            {
                "index": arrival.index,
                "session": arrival.session,
                "kind": arrival.kind,
                "scheduled_offset_ns": arrival.scheduled_ns - started,
                "scheduled_delay_ns": max(0, began - arrival.scheduled_ns),
                "elapsed_ns": max(0, finished - arrival.scheduled_ns),
                "completion_offset_ns": finished - started,
                "retries": progress.retries,
                "http_requests": progress.http_requests,
                "http_errors": dict(progress.http_errors),
                "problem_codes": dict(progress.problem_codes),
                "operation_id": progress.operation_id,
                **result,
            }
        )

    async def execute(arrival):
        began, progress = time.monotonic_ns(), Progress()
        users.add(arrival.session)
        try:
            reply = await asyncio.wait_for(
                perform(arrival.session, arrival.index, arrival.kind, progress), timeout_seconds
            )
            if not isinstance(reply, dict) or type(reply.get("succeeded")) is not bool:
                raise ValueError("Invalid load interaction outcome")
            # Never serialize SDK error text, request headers, tokens or bodies.
            result = {"succeeded": reply["succeeded"]}
            if "error" in reply:
                result["error"] = reply["error"]
        except Exception as error:
            result = {"succeeded": False, "error": type(error).__name__}
        emit(arrival, began, progress, result)

    def finished(task, session):
        pending.discard(task)
        if active[session] is task:
            active[session] = None
        if not task.cancelled() and (error := task.exception()) is not None:
            fatal.append(error)

    async def maybe_terminate():
        nonlocal loss
        if (
            loss_at is not None
            and loss is None
            and time.monotonic_ns() >= started + loss_at * 1_000_000_000
        ):
            receipt = await terminate()
            loss = dict(
                receipt, measurement_offset_seconds=(time.monotonic_ns() - started) / 1_000_000_000
            )

    async def closed_loop(session):
        nonlocal offered
        while time.monotonic_ns() < deadline:
            if fatal:
                raise fatal[0]
            index = offered
            offered += 1
            await execute(Arrival(index, session, schedule.kind(index), time.monotonic_ns()))
            await asyncio.sleep(0)

    try:
        if schedule.rate is None:
            async with asyncio.TaskGroup() as group:
                for session in range(schedule.sessions):
                    group.create_task(closed_loop(session))
        else:
            for arrival in schedule.arrivals(start_ns=started):
                if fatal:
                    raise fatal[0]
                await asyncio.sleep(
                    max(0, (arrival.scheduled_ns - time.monotonic_ns()) / 1_000_000_000)
                )
                await maybe_terminate()
                offered += 1
                task = active[arrival.session]
                if task is not None and not task.done():
                    emit(
                        arrival,
                        time.monotonic_ns(),
                        Progress(),
                        {"succeeded": False, "error": "session_busy"},
                    )
                    continue
                task = asyncio.create_task(execute(arrival))
                active[arrival.session] = task
                pending.add(task)
                task.add_done_callback(
                    lambda completed, session=arrival.session: finished(completed, session)
                )
            await asyncio.sleep(max(0, (deadline - time.monotonic_ns()) / 1_000_000_000))
            await maybe_terminate()
    finally:
        if pending:
            await asyncio.gather(*pending, return_exceptions=True)
    if fatal:
        raise fatal[0]
    return {
        "started_monotonic_ns": started,
        "deadline_monotonic_ns": deadline,
        "offered": offered,
        "offered_per_second": offered / schedule.duration_seconds,
        "successful_completions_within_window": completed_within_window,
        "successful_completions_per_second": completed_within_window / schedule.duration_seconds,
        "active_sessions": len(users),
        "measurement_window_seconds": schedule.duration_seconds,
        "completion_tail_seconds": max(0, (time.monotonic_ns() - deadline) / 1_000_000_000),
        "replica_loss": loss,
    }
