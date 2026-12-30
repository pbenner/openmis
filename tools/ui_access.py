"""Exercise the shared access editor against actual canonical services and workers."""

from files_http import FileClient
from forms_fixture import mutation
from governance_http import segment
from ui_actions import button, heading, label, search_ready, submit
from ui_keyboard import Keyboard
from ui_records import value

DONE = "Access change completed. The directory is being refreshed."


def run(fixture, client, connected):
    capabilities = client.get("/capabilities")
    page = connected.page
    if "create_identity" not in capabilities["operations"]:
        page.goto("/access")
        page.visible(heading("This page is unavailable"))
        page.screenshot(fixture.root / "access-unavailable.png")
        page.click({"role": "link", "name": "Back to overview"})
        page.visible(heading("Your account"))
        return {
            "implemented": False,
            "release_qualification": "deferred-to-US7",
            "administration_pass_claimed": False,
            "unavailable_message_visible": True,
            "recovery_navigation_operable": True,
            "public_readback": capabilities,
        }
    if fixture.settings.get("access_administration") is not True:
        raise ValueError("An explicit administration fixture binding is required")
    keyboard = Keyboard(page)
    observer = FileClient(fixture.ready, "fixture_observer")
    results = {}
    username = fixture.access_identity
    display = "Access UI researcher · Größe"
    code = "ACCESS_UI_" + str(fixture.writer["epoch"])

    def tab(name):
        keyboard.activate(button(name))
        page.visible(heading(name))

    def reload_selected(path):
        before = len(connected.requests)
        keyboard.activate(button("Discard edits and reload selected entry"))
        page.wait(
            lambda: any(
                r["method"] == "GET" and r["path"] == "/api/v1" + path and r["status"] == 200
                for r in connected.requests[before:]
            ),
            "The selected entry was not reloaded through the public API",
        )
        page.transport.pause(0.2)

    def saved(name):
        return submit(page, fixture, client, name, DONE, activate=keyboard.activate)["result"][
            "value"
        ]

    def denied(method, path, body=None, revision=None):
        status, problem = observer.request(method, path, body, revision)
        assert status in (401, 403, 404), (path, status)
        assert problem["status"] == status
        return {"status": status, "code": problem["code"]}

    def checked(name, readback, denial):
        results[name] = {
            "public_readback_matches": True,
            "unauthorized_action_denied": True,
            "public_readback": readback,
            "denial": denial,
        }

    page.goto("/access")
    page.visible(heading("Access administration"))
    keyboard.enter(label("Username"), username)
    keyboard.enter(label("Display name"), display)
    keyboard.enter(label("Sign-in provider identifier"), "controlled-access")
    keyboard.enter(label("External account subject"), username)
    keyboard.enter(label("Email address"), "invalid-email")
    keyboard.activate(button("Add identity"))
    assert page.evaluate(
        "return !document.getElementById('access-email').validity.valid && !!document.getElementById('access-email').validationMessage"
    )
    assert value(page, label("Display name")) == display
    assert value(page, label("Username")) == username
    keyboard.enter(label("Email address"), "access@example.invalid")
    page.evaluate("document.documentElement.style.zoom='2'")
    identity = saved("Add identity")
    assert client.get("/identities/" + segment(identity["id"])) == identity
    keyboard.activate(button(display + " · " + username))
    reload_selected("/identities/" + segment(identity["id"]))
    keyboard.enter(label("Display name"), display + " updated")
    identity = saved("Save identity")
    assert client.get("/identities/" + segment(identity["id"])) == identity
    checked(
        "identity",
        identity,
        denied(
            "PATCH",
            "/identities/" + segment(identity["id"]),
            {"active": False},
            identity["revision"],
        ),
    )
    geometry = page.evaluate(
        "return {scale:getComputedStyle(document.documentElement).zoom,horizontal_page_scroll:document.documentElement.scrollWidth>innerWidth+2}"
    )
    assert geometry == {"scale": "2", "horizontal_page_scroll": False}, geometry
    page.screenshot(fixture.root / "access-identity-zoom.png")
    page.evaluate("document.documentElement.style.zoom='1'")

    tab("Groups")
    keyboard.enter(label("Group code"), code)
    keyboard.enter(label("Group description"), "Graphical access team")
    group = saved("Add group")
    assert client.get("/groups/" + segment(group["id"])) == group
    keyboard.activate(button(code))
    reload_selected("/groups/" + segment(group["id"]))
    keyboard.enter(label("Group description"), "Updated graphical access team")
    group = saved("Save group")
    assert client.get("/groups/" + segment(group["id"])) == group
    checked("group", group, denied("POST", "/groups", {"code": code + "_DENIED"}))

    keyboard.activate(button("Memberships"))
    keyboard.select(label("Membership group"), group["id"])
    page.visible(heading("Add group member"))
    keyboard.select(label("Member identity"), identity["id"])
    membership = saved("Add member")
    members = client.get("/groups/" + segment(group["id"]) + "/memberships")
    assert members["items"] == [membership]
    checked(
        "membership",
        membership,
        denied(
            "POST",
            "/groups/" + segment(group["id"]) + "/memberships",
            {"identity_id": observer.session["identity_id"]},
        ),
    )

    tab("Roles")
    roles = client.get("/roles")
    for role in roles["items"]:
        page.visible(button(role["code"]))
    keyboard.activate(button("OBSERVER"))
    page.contains({"css": "body"}, "Supported scopes:")
    checked("role", roles, denied("GET", "/roles"))

    tab("Grants")
    keyboard.select(label("Grant recipient type"), "group")
    keyboard.select(label("Grant recipient"), group["id"])
    keyboard.select(label("Role"), "OBSERVER")
    keyboard.select(label("Grant scope"), "space")
    search_ready(page, client)
    keyboard.activate(button("Reload destinations"))
    keyboard.select(label("Accessible destination"), "OM_FIXTURE")
    grant = saved("Grant access")
    grants = client.get("/grants?subject_id=" + segment(group["id"]))
    assert grants["items"] == [grant]
    checked(
        "grant",
        grant,
        denied(
            "POST",
            "/grants",
            {
                "subject": {"kind": "identity", "id": observer.session["identity_id"]},
                "role": "ADMIN",
                "scope": {"kind": "instance"},
            },
        ),
    )

    scoped = mutation(
        fixture,
        client,
        "POST",
        "/grants",
        {
            "subject": {"kind": "identity", "id": observer.session["identity_id"]},
            "role": "ADMIN",
            "scope": {"kind": "space", "entity_id": "OM_FIXTURE"},
        },
    )["result"]["value"]
    connected.new_session("Access observer", "fixture_observer")
    page.goto("/access")
    tab("Groups")
    page.visible(button(code))
    assert observer.get("/groups")["items"]
    keyboard.activate(button("Memberships"))
    keyboard.select(label("Membership group"), group["id"])
    page.visible(heading("Add group member"))
    mutation(
        fixture, client, "DELETE", "/grants/" + segment(scoped["id"]), None, scoped["revision"]
    )
    keyboard.activate(button("Refresh access"))
    page.contains({"css": "body"}, "Cached administration information has been cleared.")
    assert code not in page.evaluate("return document.body.innerText")
    keyboard.activate(button("Refresh access"))
    assert code not in page.evaluate("return document.body.innerText")
    page.contains({"css": "body"}, "Cached administration information has been cleared.")
    assert code not in page.evaluate("return document.body.innerText")
    checked(
        "revocation",
        client.get("/grants?subject_id=" + segment(observer.session["identity_id"])),
        denied("GET", "/groups"),
    )
    connected.new_session("Access administrator", "fixture_admin")
    page.goto("/access")

    tab("Grants")
    keyboard.activate(button("OBSERVER · Space OM_FIXTURE · Group " + group["id"]))
    keyboard.activate(label("I confirm this access change"))
    saved("Delete access entry")
    assert client.get("/grants?subject_id=" + segment(group["id"]))["items"] == []
    keyboard.activate(button("Memberships"))
    keyboard.select(label("Membership group"), group["id"])
    keyboard.activate(button("Identity " + identity["id"] + " in " + group["id"]))
    keyboard.activate(label("I confirm this access change"))
    saved("Delete access entry")
    assert client.get("/groups/" + segment(group["id"]) + "/memberships")["items"] == []
    tab("Groups")
    keyboard.activate(button(code))
    keyboard.activate(label("I confirm this access change"))
    saved("Delete access entry")
    assert client.request("GET", "/groups/" + segment(group["id"]))[0] == 404
    tab("Identities")
    keyboard.activate(button(display + " updated · " + username))
    keyboard.activate(label("I confirm this access change"))
    saved("Delete access entry")
    assert client.request("GET", "/identities/" + segment(identity["id"]))[0] == 404
    client.observations.extend(observer.observations)
    results.update(
        implemented=True,
        administration_pass_claimed=True,
        keyboard_actions_operable=True,
        zoom_scale="2",
        validation_preserves_input=True,
        pending_never_reported_as_completed=True,
        revoked_sessions_clear_restricted_data=True,
    )
    return results
