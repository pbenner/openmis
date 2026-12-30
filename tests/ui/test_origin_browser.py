"""Actual shared WASM with controlled HTTP replies and production privacy policy."""

import sys
from pathlib import Path
from types import SimpleNamespace

import pytest
import test_browser
from playwright.sync_api import expect, sync_playwright
from test_browser import application

sys.path.insert(0, str(Path(__file__).parents[2] / "tools"))
from governance_browser import Browser  # noqa: E402

pytestmark = pytest.mark.integration
bundle = test_browser.bundle


@pytest.mark.parametrize("engine", ["chromium", "firefox"])
def test_cookie_mutation_preserves_origin_without_disclosing_a_referrer(bundle, engine):
    with application(bundle) as state, sync_playwright() as playwright:
        upstream = state.origin
        state.origin = "https://privacy.example.invalid"
        state.authenticated = True
        fixture = SimpleNamespace(
            ready={
                "browser_origin": state.origin,
                "endpoint": upstream,
                "sessions": {"fixture_admin:cookie": {"token": "fixture-session"}},
            }
        )
        instance = getattr(playwright, engine).launch(headless=True)
        try:
            context = instance.new_context(service_workers="block")
            connected = Browser(fixture, context, instance)
            observed = []

            def request(value):
                if value.method == "POST":
                    headers = value.all_headers()
                    observed.append(
                        {"origin": headers.get("origin"), "referrer": headers.get("referer")}
                    )

            connected.page.on("request", request)
            connected.goto("/operations/operation-one")
            expect(connected.page.get_by_text("Prepared", exact=True)).to_be_visible(timeout=15_000)
            connected.page.get_by_role("button", name="Cancel pending work").click()
            expect(connected.page.get_by_text("Cleaning up", exact=True)).to_be_visible(
                timeout=15_000
            )
            assert len(state.cancel_requests) == 1
            assert observed == [{"origin": state.origin, "referrer": None}]
            assert not connected.errors and not connected.external
        finally:
            instance.close()
