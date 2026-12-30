"""Shared source-review interactions backed by controlled external review facts."""

from copy import deepcopy
from urllib.parse import unquote, urlsplit

from governance_cases import blocked_preview, catalog, draft, process_draft, publish, selector
from governance_http import segment
from governance_native import apply
from ui_actions import button, heading, label, search_ready, submit

SAVED = "Metadata proposal saved. Its definitions remain inactive."
STATES = {
    "draft": "Draft",
    "in_review": "In review",
    "changes_requested": "Changes requested",
    "rejected": "Rejected",
    "approved": "Source-approved",
    "superseded": "Superseded",
}


def path(proposal):
    return "/schema-proposals/" + segment(proposal["id"])


def summary(proposal):
    return {
        key: proposal[key]
        for key in (
            "id",
            "revision",
            "candidate_revision",
            "candidate_digest",
            "state",
            "base_schema_release_ids",
            "authority_ids",
            "review_evidence",
        )
    }


def add_property(page, code):
    page.fill(label("New definition code"), code)
    page.fill(label("New definition label"), "Additional specimen context · Größe 測定")
    page.fill(label("Search Declaring type"), "QUALITY_SPECIMEN")
    page.select(label("Declaring type"), index=1)
    page.click(button("Add to candidate"))
    page.contains({"css": ".proposal-editor"}, code + " added to this inactive candidate.")


def review(page, client, proposal, uris):
    page.goto(path(proposal))
    page.fill(label("Source review links (one per line)"), "\n".join(uris))
    page.click(button("Check source review"))
    page.wait(
        lambda: page.evaluate(
            "const a=document.querySelector('.proposal-review > .definition-fields dd a'); return !!a && a.textContent!==arguments[0]",
            [proposal["revision"]],
        ),
        "The graphical review check did not display its new audit revision",
    )

    def updated():
        status, value = client.request("GET", path(proposal))
        # A concurrent review commit invalidates an in-flight consistent read.
        # Observe the advertised retryable response without resubmitting the check.
        if status == 503 and value.get("retryable") is True:
            return None
        assert status == 200, (status, value.get("code"))
        return value if value["revision"] != proposal["revision"] else None

    value = page.wait(updated, "The graphical review check did not publish its receipt")
    page.contains({"css": ".proposal-review .status-pill"}, STATES[value["state"]])
    for authority in value["authority_ids"]:
        page.contains({"css": ".proposal-review"}, authority)
    return value


def source_option(page, proposal):
    page.goto("/model-previews/new")
    page.select(label("Source kind"), value="proposal")
    expected = proposal["title"] + " · " + STATES[proposal["state"]]
    choices = {"css": "#preview-source"}

    def options():
        control = page.visible(choices)
        return page.evaluate(
            "return [...arguments[0].options].map(o=>({text:o.textContent,value:o.value,disabled:o.disabled}))",
            [control],
        )

    page.wait(
        lambda: (
            len(current := options()) > 1
            and all(o["text"].endswith(tuple(STATES.values())) for o in current[1:])
        ),
        "Proposal choices did not load",
    )
    for _ in range(64):
        current = options()
        found = [o for o in current if o["text"] == expected]
        if found:
            assert len(found) == 1, "Scenario proposal title is not unique"
            return found[0]
        assert not page.disabled(button("Next source page")), "Proposal absent from source choices"
        page.click(button("Next source page"))
        page.wait(
            lambda prior=current: len(loaded := options()) > 1 and loaded != prior,
            "Source pagination did not finish loading the next page",
        )
    raise AssertionError("Source choices exceeded the bounded scenario inventory")


def blocked(page, client, proposal):
    assert proposal["state"] != "approved"
    option = source_option(page, proposal)
    assert option["disabled"] and page.disabled(button("Create preview"))
    return blocked_preview(client, proposal)


def run(fixture, client, connected):
    page = connected.page
    entries, releases = catalog(client)
    baseline = next(
        e
        for e in entries
        if e["package_id"] == "org.openmis.fixtures.quality"
        and e["version"] == "1.0.0"
        and e["proposal_id"] is None
    )
    quality = dict(
        baseline, bundle=client.get("/schema-catalog/" + segment(baseline["id"]))["bundle"]
    )
    bam = releases["org.bamresearch.bam-masterdata"]
    epoch = str(fixture.writer["epoch"])
    results = {}
    prepared = client.preview(
        {"kind": "catalog_release", "schema_release_id": quality["id"]},
        client.get("/capabilities")["model_revision"],
    )
    assert prepared["can_apply"]
    operation, dispatched = apply(fixture, client, prepared)
    assert operation["state"] == "completed" and dispatched["dispatch_status"] == "completed"
    search_ready(page, client)
    native_type = client.get("/types/objects/QUALITY_SPECIMEN")

    def record(case, start, readback, **facts):
        actions = list(page.actions[start:])
        assert actions
        results[case] = dict(passed=True, public_readback=readback, actions=actions, **facts)

    def candidate(base, name, *, bundle=None, bases=None):
        return client.submit(
            "POST",
            "/schema-proposals",
            {
                "title": name + " " + epoch,
                "rationale": "Controlled graphical source-review fixture",
                "base_schema_release_ids": bases or [base["id"]],
                "candidate_bundle": bundle or base["bundle"],
            },
        )

    start = len(page.actions)
    page.goto("/schema-proposals/new")
    page.fill(label("Title"), "Graphical schema extension " + epoch)
    page.fill(label("Rationale"), "Capture additional specimen context")
    page.select(label("Base metadata model"), value=quality["id"])
    page.click(button("Use this baseline"))
    code = "GUI_CONTEXT_" + epoch
    add_property(page, code)
    page.click(button("Save metadata proposal"))
    page.visible({"text": SAVED})
    identity = unquote(urlsplit(page.url).path.rsplit("/", 1)[1])
    proposal = client.get("/schema-proposals/" + segment(identity))
    assert proposal["state"] == "draft"
    assert any(
        p["ref"]["code"] == code
        for p in proposal["candidate_bundle"]["definitions"]["propertyDefinitions"]
    )
    package, download = connected.export(
        button("Download review package"), "openmis-schema-review-package.json"
    )
    assert package["contribution_artifact"] == proposal["candidate_bundle"]
    assert package["proposal"]["candidate_digest"] == proposal["candidate_digest"]
    assert all(a["property_code"] != code for a in native_type["assignments"])
    assert client.get("/types/objects/QUALITY_SPECIMEN") == native_type
    record("G03", start, summary(proposal), download=download, definitions_active=False)

    start = len(page.actions)
    parent = candidate(bam, "BAM source obligation")
    page.goto(path(parent))
    page.contains({"css": ".proposal-review"}, parent["authority_ids"][0])
    local_controls = page.evaluate(
        "return [...document.querySelectorAll('button')].filter(e=>/approve locally|local approval|override approval/i.test(e.textContent)).length"
    )
    assert local_controls == 0
    status, rejected = client.request(
        "POST",
        "/model-previews",
        {
            "source": selector(parent),
            "expected_model_revision": client.get("/capabilities")["model_revision"],
            "approved": True,
            "authority_ids": ["local-administrator"],
        },
    )
    assert status in (400, 403, 422)
    blocked(page, client, parent)
    record(
        "G04",
        start,
        summary(client.get(path(parent))),
        local_override_status=status,
        problem_code=rejected["code"],
    )

    start = len(page.actions)
    decisions = {}
    for decision in ("pending", "rejected", "changes_requested"):
        proposal = review(
            page, client, proposal, fixture.source(proposal, entries, decision=decision)
        )
        decisions[decision] = blocked(page, client, proposal)
    record("G05", start, summary(proposal), denied_decisions=decisions)

    start = len(page.actions)
    invalid = {}
    for name, changes in {
        "wrong_repository": {"repository": "https://unrelated.example.invalid/wrong/source"},
        "untrusted_reviewer": {"reviewer": "not-a-maintainer"},
    }.items():
        proposal = review(page, client, proposal, fixture.source(proposal, entries, **changes))
        invalid[name] = blocked(page, client, proposal)
    record("G08", start, summary(proposal), rejected_evidence=invalid)

    start = len(page.actions)
    process = publish(client, process_draft(client, quality))
    historical = (
        "/processes/" + segment(process["id"]) + "/revisions/" + segment(process["revision"])
    )
    before = client.get(historical)
    proposal = review(page, client, proposal, fixture.source(proposal, entries, available=False))
    page.contains({"css": ".review-evidence"}, "Verification unavailable")
    blocked(page, client, proposal)
    page.goto("/processes/" + segment(process["id"]) + "/revisions/" + segment(process["revision"]))
    page.visible({"text": "Historical revision — read only"})
    assert client.get(historical) == before
    record("G09", start, summary(proposal), published_process_preserved=True)

    start = len(page.actions)
    proposal = review(page, client, proposal, fixture.source(proposal, entries))
    assert proposal["state"] == "approved"
    option = source_option(page, proposal)
    assert not option["disabled"]
    page.select(label("Exact source"), value=option["value"])
    page.click(button("Create preview"))
    page.click({"role": "link", "name": "Inspect this activation preview"})
    page.visible(heading("Activation preview"))
    preview_id = unquote(urlsplit(page.url).path.rsplit("/", 1)[1])
    preview = client.get("/model-previews/" + segment(preview_id))
    assert preview["can_apply"]
    operation = submit(
        page,
        fixture,
        client,
        "Activate this metadata model",
        "Metadata activation completed and its application history was recorded.",
    )
    application = operation["result"]["value"]
    assert application["review_evidence"] and all(
        e["candidate_digest"] == proposal["candidate_digest"]
        and e["verification_state"] == "verified"
        for e in application["review_evidence"]
    )
    page.goto("/models/" + segment(application["model_id"]))
    bundle, download = connected.export(
        button("Export activated source bundle"), "openmis-activated-model.json"
    )
    assert bundle == proposal["candidate_bundle"]
    record("G06", start, application, operation_id=operation["id"], download=download)

    start = len(page.actions)
    approved = deepcopy(proposal)
    page.goto(path(proposal))
    add_property(page, "GUI_REVISED_" + epoch)
    page.click(button("Save metadata proposal"))
    page.visible({"text": SAVED})
    proposal = client.get(path(proposal))
    assert proposal["candidate_digest"] != approved["candidate_digest"]
    blocked(page, client, proposal)
    changed = draft(proposal)
    changed["base_schema_release_ids"].append(bam["id"])
    proposal = client.submit("PATCH", path(proposal), changed, proposal["revision"])
    blocked(page, client, proposal)
    assert client.get(path(approved) + "?revision=" + segment(approved["revision"])) == approved
    record("G07", start, summary(proposal), historical_approval_unchanged=True)

    start = len(page.actions)
    cross = candidate(quality, "Cross-provider review", bases=[quality["id"], bam["id"]])
    assert len(cross["authority_ids"]) == 2
    uris = fixture.source(cross, entries)
    cross = review(page, client, cross, uris[:1])
    blocked(page, client, cross)
    cross = review(page, client, cross, uris)
    assert cross["state"] == "approved"
    assert set(cross["authority_ids"]) == {
        e["authority_id"]
        for e in cross["review_evidence"]
        if e["verification_state"] == "verified" and e["decision"] == "approved"
    }
    record("G10", start, summary(cross), all_authorities_required=True)

    start = len(page.actions)
    changed = draft(parent)
    changed["candidate_bundle"]["package"]["id"] = "org.openmis.fixtures.renamed-bam"
    renamed = client.submit("PATCH", path(parent), changed, parent["revision"])
    assert renamed["authority_ids"] == parent["authority_ids"]
    page.goto(path(renamed))
    page.contains({"css": ".proposal-review"}, parent["authority_ids"][0])
    blocked(page, client, renamed)
    record("G11", start, summary(renamed), source_obligations_preserved=True)

    start = len(page.actions)
    bundle = deepcopy(quality["bundle"])
    score = next(
        p
        for p in bundle["definitions"]["propertyDefinitions"]
        if p["ref"]["code"] == "QUALITY_SCORE"
    )
    score["dataType"] = "VARCHAR"
    incompatible = candidate(quality, "Incompatible approved change", bundle=bundle)
    incompatible = review(page, client, incompatible, fixture.source(incompatible, entries))
    assert incompatible["state"] == "approved"
    preview = client.preview(selector(incompatible), client.get("/capabilities")["model_revision"])
    assert not preview["can_apply"] and preview["blockers"]
    page.goto("/model-previews/" + segment(preview["id"]))
    page.visible({"text": "The server does not permit activation of this preview."})
    assert page.disabled(button("Activate this metadata model"))
    record("G14", start, preview, approval_does_not_override_native_integrity=True)
    page.screenshot(fixture.root / "schema-review.png")
    results.update(
        external_submission_sent=False,
        local_approval_control=False,
        all_source_review_paths_verified=True,
        review_source="Controlled external fixture facts; no real maintainer approval is claimed",
    )
    return results
