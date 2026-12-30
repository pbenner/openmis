"""Public native SDK service and real isolated OIDC protocol cases."""

from urllib.error import HTTPError
from urllib.parse import parse_qs, urlsplit
from urllib.request import HTTPRedirectHandler

from fixture_transport import opener
from governance_http import segment


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *_args, **_kwargs):
        return None


def authentication(fixture, client, *, after_logout=None):
    assert client.get("/health")["status"] == "ok"
    capabilities = client.get("/capabilities")
    providers = client.get("/auth/providers")["items"]
    assert any(p["id"] == "controlled-access" for p in providers)
    peer = fixture.ready["identity_provider"]
    request = {
        "provider_id": "controlled-access",
        "mode": "browser_redirect",
        "session_mode": "bearer",
        "redirect_uri": fixture.settings["browser_origin"] + "/login/callback",
    }
    status, challenge = client.request("POST", "/auth/sessions", request)
    assert status == 200 and "challenge_id" in challenge
    url = challenge["authorization_url"]
    assert url.startswith(peer["endpoint"] + "/authorize?")
    try:
        opener(peer, NoRedirect()).open(url, timeout=30)
    except HTTPError as response:
        with response:
            assert response.code == 303
            callback = response.headers["Location"]
    else:
        raise AssertionError("Controlled identity peer did not return an authorization redirect")
    query = parse_qs(urlsplit(callback).query)
    completion = {
        "challenge_id": challenge["challenge_id"],
        "provider_response": {"state": query["state"][0], "code": query["code"][0]},
    }
    status, session = client.request("POST", "/auth/sessions/complete", completion)
    assert status == 200 and session["mode"] == "bearer"
    client.rebind(fixture.ready, None, token=session["access_token"])
    current = client.get("/auth/session")
    assert current["identity"]["user_name"] == "fixture_admin"
    status, refreshed = client.request("POST", "/auth/session/refresh")
    assert status == 200 and refreshed["access_token"] != session["access_token"]
    client.rebind(fixture.ready, None, token=refreshed["access_token"])
    assert client.get("/auth/session")["mode"] == "bearer"
    status, _ = client.request("DELETE", "/auth/session")
    assert status == 204
    if after_logout is not None:
        after_logout(client)
    client.rebind(fixture.ready)
    status, denied = client.request("POST", "/auth/sessions/complete", completion)
    assert status in (400, 401, 409) and denied["code"]
    return {
        "issuer": "isolated native SDK OIDC peer",
        "authorization_code_exchange": True,
        "native_identity": current["identity"]["id"],
        "rotation_changed_token": True,
        "logout_status": 204,
        "reused_challenge_status": status,
        "capabilities_version": capabilities["api_version"],
    }


def assessment(fixture, client):
    profile = fixture.settings["assessment_profile_id"]
    value = client.submit(
        "POST", "/compatibility/assessments", {"profile_id": profile, "include_storage": True}
    )
    assert value["state"] != "compatible" and not value["certified_capabilities"]
    observed = client.get("/compatibility")
    assert observed == value
    status, error = client.request(
        "POST", "/compatibility/assessments", {"profile_id": "unregistered-sdk-fixture"}
    )
    assert status in (400, 422) and error["code"]
    return observed


def handover(fixture, client, report):
    request = {
        "target_family": "openbis",
        "expected_epoch": str(fixture.writer["epoch"]),
        "compatibility_report_id": report["id"],
    }
    value = client.submit("POST", "/handovers", request)
    fixture.writer["public_handover"] = {"id": value["id"], "compatibility_report_id": report["id"]}
    path = "/handovers/" + segment(value["id"])
    current = client.get(path)
    # Public advancement records the outstanding local checks; it cannot retire
    # a process or grant host authority. Physical handback follows in leave().
    advanced = client.submit("PATCH", path, {"action": "advance"}, current["revision"])
    assert advanced["state"] == "draining_openmis" and advanced["blocking_reasons"]
    status, denied = client.request("PATCH", path, {"action": "advance"}, current["revision"])
    assert status == 412 and denied["code"]
    return {"id": value["id"], "state": advanced["state"], "stale_status": status}
