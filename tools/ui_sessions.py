"""Actual session lifecycle with a separately declared negative contract fault."""

import json
import time
from datetime import datetime
from urllib.error import HTTPError
from urllib.request import Request

from collaboration_native import path
from forms_fixture import mutation, prepare
from ui_actions import button, heading
from ui_records import record_route


def cleared(page):
    assert page.evaluate(
        "return !document.querySelector('.record-editor,.definition-fields,.file-history,.record-lifecycle')"
    ), "Restricted record fields survived session rejection"


def protected_writes(requests):
    return [
        r
        for r in requests
        if r["method"] in {"POST", "PATCH", "PUT", "DELETE"}
        and not r["path"].startswith("/api/v1/auth/")
    ]


def session(client, connected):
    """Observe the exact cookie/bearer session used by this graphical client."""
    mode = "bearer" if connected.engine == "WebKitGTK" else "cookie"
    token = client.ready["sessions"]["fixture_admin:" + mode]["token"]
    headers = (
        {"Authorization": "Bearer " + token}
        if mode == "bearer"
        else {"Cookie": "__Host-openmis=" + token}
    )
    request = Request(client.ready["endpoint"] + "/api/v1/auth/session", headers=headers)
    try:
        response = client.opener.open(request, timeout=30)
    except HTTPError as error:
        response = error
    with response:
        body = response.read(65_537)
        assert len(body) <= 65_536
        status, value = response.status, json.loads(body)
    client.observations.append(
        {"method": "GET", "path": "/auth/session", "status": status, "session_mode": mode}
    )
    return status, value


def run(fixture, client, connected):
    page, relay = connected.page, connected.relay
    data = prepare(fixture, client)
    record = mutation(
        fixture,
        client,
        "POST",
        "/entities/objects",
        {
            "type_code": "FORMS_SPECIMEN",
            "placement": {"kind": "space", "parent_id": data["space"]["id"]},
            "properties": {
                "FORMS_SCORE": {"kind": "integer", "value": "9007199254740993"},
                "FORMS_NOTES": {
                    "kind": "multiline_text",
                    "value": "Restricted session fixture · Größe 測定",
                },
            },
        },
    )["result"]["value"]
    results = {}
    all_tokens = set()
    leaks = []

    def remember_tokens():
        all_tokens.update(s["token"] for s in fixture.ready["sessions"].values())

    def storage():
        stored = page.evaluate("""
return [localStorage,sessionStorage].flatMap((s,kind)=>Object.keys(s).map(key=>({kind,key,value:s.getItem(key)})));
""")
        leaks.extend(
            {"store": item["kind"], "key": item["key"]}
            for item in stored
            if any(token in (item["value"] or "") for token in all_tokens)
        )
        assert not leaks, "A fixture credential appeared in web storage"

    def restart(seconds, name):
        fixture.settings = dict(fixture.settings, session_lifetime_seconds=seconds)
        fixture.stop()
        fixture.start()
        client.rebind(fixture.ready)
        remember_tokens()
        connected.new_session(name)
        page.visible(heading("Your account"))
        storage()

    def recovery():
        if connected.engine == "WebKitGTK":
            page.click({"role": "link", "name": "Switch workspace"})
            page.visible(heading("Choose your workspace"))
            return "change_workspace"
        page.click({"role": "link", "name": "Overview"})
        page.visible(heading("Sign in to your workspace"))
        assert not page.disabled(button("Continue with Controlled acceptance sessions →"))
        return "return_to_sign_in"

    remember_tokens()
    assert client.get("/capabilities")["api_version"] == "1"
    relay.protocol_version_fault = True
    try:
        connected.new_session("Unsupported contract check")
        page.visible(heading("Your workspace is unavailable"))
        page.visible({"text": "This server needs a different version of the OpenMIS client."})
        cleared(page)
        storage()
        before = len(connected.requests)
        previous = len(connected.protocol_faults)
        page.click(button("Try again"))
        page.wait(
            lambda: len(connected.protocol_faults) > previous,
            "The incompatible-server retry did not negotiate again",
        )
        page.visible(heading("Your workspace is unavailable"))
        cleared(page)
        assert not protected_writes(connected.requests[before:])
        results["wrong_contract"] = {
            "restricted_fields_visible": False,
            "late_response_restored_state": False,
            "mutation_sent_after_rejection": False,
            "recovery_action_operable": True,
            "negative_fixture": "Explicitly injected unsupported api_version; original capabilities remain version 1",
            "protected_reads_started": False,
            "late_response_applicable": False,
            "recovery_action": "retry_contract_negotiation",
        }
        assert not any(r["path"].startswith("/api/v1/entities/") for r in connected.requests)
    finally:
        relay.protocol_version_fault = False

    for mode in ("expired", "revoked"):
        restart(60 if mode == "expired" else 1800, "Session check " + mode)
        status, current = session(client, connected)
        assert status == 200
        expiry = datetime.fromisoformat(current["expires_at"].replace("Z", "+00:00")).timestamp()
        page.goto(record_route(record))
        page.visible(heading("Metadata"))
        page.visible(button("Refresh record history"))
        storage()
        if mode == "expired":
            assert expiry - time.time() > 5, "The session must still be valid before holding a read"
            while time.time() < expiry - 3:
                page.transport.pause(max(0.001, min(0.25, expiry - 3 - time.time())))
        relay.hold_read_prefix = "/api/v1" + path(record) + "/history"
        if hasattr(relay, "release"):
            relay.release.clear()
        try:
            page.click(button("Refresh record history"))
            page.wait(lambda: relay.held_reads, "No original authorized history response was held")
            if mode == "expired":
                page.wait(
                    lambda: session(client, connected)[0] == 401,
                    "The actual issued session did not expire",
                )
                page.click(button("Refresh record"))
            else:
                page.click(button("Sign out"))
            page.visible(heading("Sign in to your workspace"))
            cleared(page)
            storage()
            before = len(connected.requests)
            relay.release_reads()
            page.transport.pause(0.5)
            cleared(page)
            page.visible(heading("Sign in to your workspace"))
            assert not protected_writes(connected.requests[before:])
            action = recovery()
            results[mode] = {
                "restricted_fields_visible": False,
                "late_response_restored_state": False,
                "mutation_sent_after_rejection": False,
                "recovery_action_operable": True,
                "original_authorized_response_delayed": True,
                "recovery_action": action,
                "server_issued_lifetime_seconds": 60 if mode == "expired" else 1800,
            }
            page.screenshot(fixture.root / ("session-" + mode + ".png"))
        finally:
            relay.release_reads()

    storage()
    results["web_storage_credentials"] = leaks
    results["all_session_checks_verified"] = True
    return results
