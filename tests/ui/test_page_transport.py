"""Exercise the shared selector contract in real engines on a synthetic DOM.

This verifies the test driver, not OpenMIS workflow acceptance.
"""

import sys
from pathlib import Path

import pytest
from playwright.sync_api import sync_playwright

sys.path.insert(0, str(Path(__file__).parents[2] / "tools"))
from ui_keyboard import Keyboard  # noqa: E402
from ui_page import BrowserTransport, Page  # noqa: E402

pytestmark = pytest.mark.integration


@pytest.mark.parametrize("engine", ["chromium", "firefox"])
def test_accessible_labels_and_native_disabled_semantics(engine):
    with sync_playwright() as playwright:
        browser = getattr(playwright, engine).launch(headless=True)
        try:
            document = browser.new_page()
            document.set_content("""
<label for="text">Notes · Größe 測定</label><input id="text">
<label for="required"><input id="required" type="checkbox" checked disabled
  aria-label="Require SCORE">Score · Required by source</label>
<span id="choice-name">Optional context</span>
<input id="choice" type="checkbox" aria-labelledby="choice-name">
<fieldset disabled><button>Inherited disabled</button></fieldset>
<label for="destination">Destination</label><select disabled id="destination"></select>
<button id="apply">Apply</button><output id="result"></output>
<script>
document.getElementById('apply').onclick = () => {
 document.getElementById('result').textContent = document.getElementById('text').value;
};
</script>
""")
            page = Page(BrowserTransport(document), "about:blank", timeout=2)
            assert page.checked({"label": "Require SCORE"})
            assert page.disabled({"label": "Require SCORE"})
            assert page.disabled({"role": "button", "name": "Inherited disabled"})
            page.click({"label": "Optional context"})
            assert page.checked({"label": "Optional context"})
            page.fill({"label": "Notes · Größe 測定"}, "Original value · 測定")
            page.click({"role": "button", "name": "Apply"})
            assert page.text({"css": "#result"}) == "Original value · 測定"
            page.evaluate("""
setTimeout(() => {
 const field=document.getElementById('destination');
 field.add(new Option('Research space', 'space-1')); field.disabled=false;
}, 100);
""")
            page.select({"label": "Destination"}, value="space-1")
            assert page.evaluate("return document.getElementById('destination').value") == "space-1"
            keyboard = Keyboard(page)
            keyboard.enter({"label": "Notes · Größe 測定"}, "Keyboard replacement · 測定")
            keyboard.activate({"role": "button", "name": "Apply"})
            assert page.text({"css": "#result"}) == "Keyboard replacement · 測定"
            page.evaluate(
                "document.getElementById('destination').add(new Option('Other space','space-2'))"
            )
            keyboard.select({"label": "Destination"}, "space-2")
            assert page.evaluate("return document.getElementById('destination').value") == "space-2"
            assert not page.errors
        finally:
            browser.close()
